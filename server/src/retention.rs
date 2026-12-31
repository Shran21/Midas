//! Deletes what happened on the devices once the customer's retention time is over. The audit log
//! and what describes the present state are not touched.

use midas_protocol::policy::{RETENTION_HISTORY_DAYS, RETENTION_OUTPUT_DAYS, Setting};
use uuid::Uuid;

use crate::{database::driver as sqlx, enrollment::Enrollment};

/// No more rows of one kind in a round, so that a long backlog never holds the database up.
const BATCH: i64 = 5_000;

/// Whatever refers to something comes before it.
const HISTORY: [&str; 18] = [
    // Kept for a while in any case: these rows are what stops a period from being sent twice.
    "DELETE FROM midas.report_deliveries WHERE id IN (SELECT id FROM midas.report_deliveries WHERE status <> 'pending' AND created_at < clock_timestamp() - make_interval(days => greatest($1, 92)) LIMIT $2)",
    // While an alert is open, the runs it caused still count towards the limit of its rule.
    "DELETE FROM midas.script_runs WHERE id IN (SELECT r.id FROM midas.script_runs r WHERE r.finished_at < clock_timestamp() - make_interval(days => $1) AND NOT EXISTS (SELECT 1 FROM midas.alerts a WHERE a.id = r.alert_id AND a.resolved_at IS NULL) LIMIT $2)",
    "DELETE FROM midas.script_job_devices WHERE job_id IN (SELECT j.id FROM midas.script_jobs j WHERE j.next_at IS NULL AND j.created_at < clock_timestamp() - make_interval(days => $1) AND NOT EXISTS (SELECT 1 FROM midas.script_runs r WHERE r.job_id = j.id) LIMIT $2)",
    "DELETE FROM midas.script_jobs WHERE id IN (SELECT j.id FROM midas.script_jobs j WHERE j.next_at IS NULL AND j.created_at < clock_timestamp() - make_interval(days => $1) AND NOT EXISTS (SELECT 1 FROM midas.script_runs r WHERE r.job_id = j.id) AND NOT EXISTS (SELECT 1 FROM midas.script_job_devices d WHERE d.job_id = j.id) LIMIT $2)",
    "DELETE FROM midas.device_restarts WHERE id IN (SELECT id FROM midas.device_restarts WHERE finished_at < clock_timestamp() - make_interval(days => $1) LIMIT $2)",
    "DELETE FROM midas.patch_runs WHERE id IN (SELECT id FROM midas.patch_runs WHERE finished_at < clock_timestamp() - make_interval(days => $1) LIMIT $2)",
    "DELETE FROM midas.domain_joins WHERE id IN (SELECT id FROM midas.domain_joins WHERE finished_at < clock_timestamp() - make_interval(days => $1) LIMIT $2)",
    "DELETE FROM midas.domain_checks WHERE id IN (SELECT c.id FROM midas.domain_checks c WHERE c.created_at < clock_timestamp() - make_interval(days => $1) AND NOT EXISTS (SELECT 1 FROM midas.domain_joins j WHERE j.check_id = c.id) LIMIT $2)",
    "DELETE FROM midas.terminals WHERE id IN (SELECT id FROM midas.terminals WHERE ended_at < clock_timestamp() - make_interval(days => $1) LIMIT $2)",
    "DELETE FROM midas.alert_notifications WHERE alert_id IN (SELECT a.id FROM midas.alerts a WHERE a.resolved_at < clock_timestamp() - make_interval(days => $1) ORDER BY a.resolved_at LIMIT $2)",
    "DELETE FROM midas.alert_deliveries WHERE alert_id IN (SELECT a.id FROM midas.alerts a WHERE a.resolved_at < clock_timestamp() - make_interval(days => $1) ORDER BY a.resolved_at LIMIT $2)",
    "DELETE FROM midas.alerts WHERE id IN (SELECT a.id FROM midas.alerts a WHERE a.resolved_at < clock_timestamp() - make_interval(days => $1) AND NOT EXISTS (SELECT 1 FROM midas.script_runs r WHERE r.alert_id = a.id) AND NOT EXISTS (SELECT 1 FROM midas.alert_notifications n WHERE n.alert_id = a.id) AND NOT EXISTS (SELECT 1 FROM midas.alert_deliveries n WHERE n.alert_id = a.id) ORDER BY a.resolved_at LIMIT $2)",
    // What was known about a device that is no longer managed, and computers gone from the directory.
    "DELETE FROM midas.device_inventory WHERE ctid = ANY (ARRAY(SELECT i.ctid FROM midas.device_inventory i JOIN midas.devices d ON d.id = i.device_id WHERE d.enrollment IN ('revoked', 'rejected') AND d.decided_at < clock_timestamp() - make_interval(days => $1) LIMIT $2))",
    "DELETE FROM midas.device_health WHERE ctid = ANY (ARRAY(SELECT i.ctid FROM midas.device_health i JOIN midas.devices d ON d.id = i.device_id WHERE d.enrollment IN ('revoked', 'rejected') AND d.decided_at < clock_timestamp() - make_interval(days => $1) LIMIT $2))",
    "DELETE FROM midas.device_patches WHERE ctid = ANY (ARRAY(SELECT i.ctid FROM midas.device_patches i JOIN midas.devices d ON d.id = i.device_id WHERE d.enrollment IN ('revoked', 'rejected') AND d.decided_at < clock_timestamp() - make_interval(days => $1) LIMIT $2))",
    "DELETE FROM midas.device_patch_sources WHERE ctid = ANY (ARRAY(SELECT i.ctid FROM midas.device_patch_sources i JOIN midas.devices d ON d.id = i.device_id WHERE d.enrollment IN ('revoked', 'rejected') AND d.decided_at < clock_timestamp() - make_interval(days => $1) LIMIT $2))",
    "DELETE FROM midas.directory_computers WHERE ctid = ANY (ARRAY(SELECT ctid FROM midas.directory_computers WHERE removed_at < clock_timestamp() - make_interval(days => $1) LIMIT $2))",
    // The last change of each device says how it is now.
    "DELETE FROM midas.device_connectivity c WHERE c.ctid = ANY (ARRAY(SELECT o.ctid FROM midas.device_connectivity o WHERE o.at < clock_timestamp() - make_interval(days => $1) AND EXISTS (SELECT 1 FROM midas.device_connectivity l WHERE l.device_id = o.device_id AND l.at > o.at) LIMIT $2))",
];

impl Enrollment {
    /// One round over every customer; how many outputs and entries went.
    pub async fn retain(&self) -> Result<(u64, u64), sqlx::Error> {
        let tenants: Vec<Uuid> =
            sqlx::query_scalar("SELECT tenant_id FROM midas.audit_tenants ORDER BY tenant_id")
                .fetch_all(&self.pool)
                .await?;
        let (mut outputs, mut entries) = (0, 0);
        let mut failed = None;
        for tenant in tenants {
            if let Err(error) = self.expire_recordings(tenant).await {
                tracing::error!(%tenant, ?error, "expired recordings could not be deleted");
            }
            // Trouble with one customer must not keep the data of the others.
            match self.retain_for(tenant).await {
                Ok((emptied, deleted)) => {
                    outputs += emptied;
                    entries += deleted;
                }
                Err(error) => {
                    tracing::error!(%tenant, %error, "expired history could not be deleted");
                    failed = Some(error);
                }
            }
        }
        if outputs + entries > 0 {
            tracing::info!(outputs, entries, "expired history deleted");
        }
        failed.map_or(Ok((outputs, entries)), Err)
    }

    async fn retain_for(&self, tenant: Uuid) -> Result<(u64, u64), sqlx::Error> {
        let mut tx = self.tenant_tx(tenant).await?;
        let output_days = days(&mut tx, &RETENTION_OUTPUT_DAYS).await?;
        let history_days = days(&mut tx, &RETENTION_HISTORY_DAYS).await?;
        // An agent may still tell the end of a lost run for 30 days.
        let outputs = sqlx::query("UPDATE midas.script_runs SET output = '', errors = '', output_removed = true WHERE id IN (SELECT id FROM midas.script_runs WHERE NOT output_removed AND (output <> '' OR errors <> '') AND finished_at < clock_timestamp() - make_interval(days => $1) AND (settled OR finished_at < clock_timestamp() - interval '30 days') LIMIT $2)")
            .bind(output_days)
            .bind(BATCH)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        let mut entries = 0;
        for statement in HISTORY {
            entries += sqlx::query(statement)
                .bind(history_days)
                .bind(BATCH)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
        tx.commit().await?;
        Ok((outputs, entries))
    }
}

pub(crate) async fn days(
    tx: &mut sqlx::PgConnection,
    setting: &Setting,
) -> Result<i32, sqlx::Error> {
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM midas.policy_values WHERE level = 'tenant' AND key = $1",
    )
    .bind(setting.key)
    .fetch_optional(tx)
    .await?;
    let value = setting.clamp(value.unwrap_or(setting.default));
    Ok(i32::try_from(value).unwrap_or(i32::MAX))
}
