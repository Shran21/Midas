//! Scripts that answer an alert. A rule names one exact script version for the customer or a
//! group. The scheduler turns an open alert into a waiting run, which then takes the same route
//! as a scheduled one: window, the author's current right, signed grant and single start. How
//! often is bounded for each alert, each device and each hour. The script does not close the
//! alert; the next check result does.

use std::collections::BTreeMap;

use midas_protocol::script::parameters_fit;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::Enrollment,
    policy::Level,
    script_jobs::{RunName, Settled, record_end},
    script_runs::{GivenParameter, values, wire},
    scripts::Parameter,
};

type Result<T> = std::result::Result<T, AccessError>;

const MAX_RULES: i64 = 100;
/// How long a started answer may wait for the device; a later alert makes a new one.
const WAIT_SECONDS: i32 = 3600;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRule {
    /// A health check, such as `health.services`. An offline device cannot run anything.
    pub alert_kind: String,
    pub severity: String,
    pub level: Level,
    pub scope: Uuid,
    pub script: Uuid,
    pub version: i32,
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    pub delay_seconds: i32,
    pub max_runs: i32,
    pub pause_seconds: i32,
    pub hourly: i32,
    pub outside_window: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleChange {
    pub enabled: bool,
}

#[derive(Debug, Serialize)]
pub struct Rule {
    pub id: Uuid,
    pub alert_kind: String,
    pub severity: String,
    pub level: String,
    pub scope: Option<String>,
    pub script: String,
    pub version: i32,
    pub archived: bool,
    pub operator: String,
    pub delay_seconds: i32,
    pub max_runs: i32,
    pub pause_seconds: i32,
    pub hourly: i32,
    pub outside_window: bool,
    pub enabled: bool,
    /// Runs in the last 30 days, and those that did not end well.
    pub runs: i64,
    pub failed: i64,
}
crate::database::postgres_row!(Rule {
    id,
    alert_kind,
    severity,
    level,
    scope,
    script,
    version,
    archived,
    operator,
    delay_seconds,
    max_runs,
    pause_seconds,
    hourly,
    outside_window,
    enabled,
    runs,
    failed
});

impl NewRule {
    fn valid(&self) -> bool {
        self.alert_kind
            .strip_prefix("health.")
            .is_some_and(|check| {
                (1..=32).contains(&check.len())
                    && check.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
            && ["warning", "critical"].contains(&self.severity.as_str())
            && !matches!(self.level, Level::Site)
            && (0..=86_400).contains(&self.delay_seconds)
            && (1..=5).contains(&self.max_runs)
            && (600..=604_800).contains(&self.pause_seconds)
            && (1..=1000).contains(&self.hourly)
    }
}

impl Enrollment {
    pub async fn remediations(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<Rule>> {
        self.policy_operator(sessions, token, tenant, Permission::ScriptExecute, false)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let rules = sqlx::query_as("SELECT m.id, m.alert_kind, m.severity, m.level, g.name AS scope, s.name AS script, m.version, s.archived, o.display_name AS operator, m.delay_seconds, m.max_runs, m.pause_seconds, m.hourly, m.outside_window, m.enabled, c.runs, c.failed FROM midas.remediations m JOIN midas.scripts s ON s.tenant_id = m.tenant_id AND s.id = m.script_id JOIN midas.operators o ON o.id = m.operator_id LEFT JOIN midas.device_groups g ON m.level = 'group' AND g.tenant_id = m.tenant_id AND g.id = m.scope_id CROSS JOIN LATERAL (SELECT count(*) AS runs, count(*) FILTER (WHERE r.status IN ('timed_out', 'refused', 'lost', 'expired') OR (r.status = 'exited' AND r.exit_code <> 0)) AS failed FROM midas.script_runs r WHERE r.tenant_id = m.tenant_id AND r.remediation_id = m.id AND r.created_at > clock_timestamp() - interval '30 days') c WHERE m.removed_at IS NULL ORDER BY m.alert_kind, m.created_at, m.id")
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(rules)
    }

    pub async fn create_remediation(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewRule,
    ) -> Result<Uuid> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ScriptExecute, true)
            .await?;
        if !new.valid() {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        Self::scope_exists(&mut tx, tenant, new.level, new.scope).await?;
        let row: Option<String> = sqlx::query_scalar("SELECT v.parameters::text FROM midas.scripts s JOIN midas.script_versions v ON v.tenant_id = s.tenant_id AND v.script_id = s.id WHERE s.id = $1 AND v.version = $2 AND NOT s.archived")
            .bind(new.script).bind(new.version).fetch_optional(&mut *tx).await?;
        let declared: Vec<Parameter> = serde_json::from_str(&row.ok_or(AccessError::Denied)?)
            .map_err(|_| AccessError::Unavailable)?;
        let values = values(&declared, &new.parameters)?;
        // A secret is never stored, so it cannot wait for an alert.
        if values.iter().any(|(_, _, secret)| *secret) || !parameters_fit(&wire(&values)) {
            return Err(AccessError::InvalidInput);
        }
        let kept: Vec<GivenParameter> = values.iter().map(GivenParameter::from).collect();
        let kept = serde_json::to_string(&kept).map_err(|_| AccessError::InvalidInput)?;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM midas.remediations WHERE removed_at IS NULL")
                .fetch_one(&mut *tx)
                .await?;
        if count >= MAX_RULES {
            return Err(AccessError::Conflict);
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO midas.remediations (tenant_id, id, alert_kind, severity, level, scope_id, script_id, version, parameters, operator_id, delay_seconds, max_runs, pause_seconds, hourly, outside_window) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::jsonb, $10, $11, $12, $13, $14, $15)")
            .bind(tenant).bind(id).bind(&new.alert_kind).bind(&new.severity)
            .bind(new.level.as_str()).bind(new.scope).bind(new.script).bind(new.version).bind(kept)
            .bind(identity.operator_id).bind(new.delay_seconds).bind(new.max_runs)
            .bind(new.pause_seconds).bind(new.hourly).bind(new.outside_window)
            .execute(&mut *tx).await?;
        let shown: serde_json::Map<String, serde_json::Value> = values
            .iter()
            .map(|(name, value, _)| (name.clone(), value.as_str().into()))
            .collect();
        let mut event = Event::new(
            Action::RemediationCreate,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("remediation_id", id.to_string())
        .detail("alert_kind", new.alert_kind.as_str())
        .detail("severity", new.severity.as_str())
        .detail("level", new.level.as_str())
        .detail("scope_id", new.scope.to_string())
        .detail("script_id", new.script.to_string())
        .detail("version", new.version)
        .detail("parameters", shown)
        .detail("delay_seconds", new.delay_seconds)
        .detail("max_runs", new.max_runs)
        .detail("pause_seconds", new.pause_seconds)
        .detail("hourly", new.hourly)
        .detail("outside_window", new.outside_window);
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Turns a rule on or off, or removes it for good. What still waits is withdrawn by the next
    /// round; a running script goes on.
    pub async fn change_remediation(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        rule: Uuid,
        change: Option<&RuleChange>,
    ) -> Result<()> {
        // Turning off has to work at once; only turning on asks for a fresh passkey.
        let turns_on = change.is_some_and(|change| change.enabled);
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ScriptExecute, turns_on)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let changed = match change {
            Some(change) => sqlx::query("UPDATE midas.remediations SET enabled = $2 WHERE id = $1 AND removed_at IS NULL AND enabled <> $2")
                .bind(rule).bind(change.enabled).execute(&mut *tx).await?,
            None => sqlx::query("UPDATE midas.remediations SET enabled = false, removed_at = clock_timestamp() WHERE id = $1 AND removed_at IS NULL")
                .bind(rule).execute(&mut *tx).await?,
        }
        .rows_affected();
        if changed == 0 {
            return Err(AccessError::Denied);
        }
        let mut event = Event::new(
            Action::RemediationChange,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("remediation_id", rule.to_string())
        .detail(
            "change",
            match change {
                Some(change) if change.enabled => "enabled",
                Some(_) => "disabled",
                None => "removed",
            },
        );
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Withdraws answers nobody needs any more and makes runs for alerts that wait for one.
    pub(crate) async fn remediation_round(&self, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let over: Vec<RunName> = sqlx::query_as("UPDATE midas.script_runs r SET status = 'cancelled', reason = 'resolved', finished_at = clock_timestamp() FROM midas.alerts a, midas.remediations m WHERE a.tenant_id = r.tenant_id AND a.id = r.alert_id AND m.tenant_id = r.tenant_id AND m.id = r.remediation_id AND r.status = 'waiting' AND (a.resolved_at IS NOT NULL OR a.acknowledged_at IS NOT NULL OR NOT m.enabled) RETURNING r.id, r.device_id AS device, r.script_id AS script, r.version, r.operator_id AS operator, r.reason")
            .fetch_all(&mut *tx).await?;
        for run in &over {
            record_end(
                &mut tx,
                tenant,
                run,
                &Settled::new("cancelled", Some("resolved")),
            )
            .await?;
        }
        let rules: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.remediations WHERE enabled ORDER BY created_at, id FOR UPDATE SKIP LOCKED")
            .fetch_all(&mut *tx).await?;
        for rule in rules {
            let made = sqlx::query("WITH chosen AS (SELECT DISTINCT ON (a.device_id) a.id AS alert, a.device_id AS device, a.opened_at FROM midas.remediations m JOIN midas.alerts a ON a.tenant_id = m.tenant_id AND a.kind = m.alert_kind AND a.resolved_at IS NULL AND a.acknowledged_at IS NULL AND (m.severity = 'warning' OR a.severity = 'critical') AND a.opened_at <= clock_timestamp() - make_interval(secs => m.delay_seconds) JOIN midas.devices d ON d.tenant_id = a.tenant_id AND d.id = a.device_id AND d.enrollment = 'active' AND $3 = ANY(d.capabilities) JOIN midas.scripts s ON s.tenant_id = m.tenant_id AND s.id = m.script_id AND NOT s.archived JOIN midas.script_versions v ON v.tenant_id = m.tenant_id AND v.script_id = m.script_id AND v.version = m.version WHERE m.id = $1 AND (m.level = 'tenant' OR EXISTS (SELECT 1 FROM midas.device_group_members g WHERE g.tenant_id = m.tenant_id AND g.device_id = d.id AND g.group_id = m.scope_id)) AND (v.language = 'powershell7' OR (v.language = 'bash') = (d.platform = 'linux')) AND NOT EXISTS (SELECT 1 FROM midas.script_runs r WHERE r.tenant_id = m.tenant_id AND r.remediation_id = m.id AND r.device_id = d.id AND (r.status IN ('waiting', 'pending', 'running') OR NOT r.settled OR r.created_at > clock_timestamp() - make_interval(secs => m.pause_seconds))) AND (SELECT count(*) FROM midas.script_runs r WHERE r.tenant_id = m.tenant_id AND r.remediation_id = m.id AND r.alert_id = a.id) < m.max_runs ORDER BY a.device_id, a.opened_at) INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, operator_id, parameters, status, remediation_id, alert_id, outside_window, due_at, expires_at) SELECT m.tenant_id, gen_random_uuid(), c.device, m.script_id, m.version, m.operator_id, m.parameters, 'waiting', m.id, c.alert, m.outside_window, clock_timestamp(), clock_timestamp() + make_interval(secs => $2) FROM midas.remediations m, chosen c WHERE m.id = $1 ORDER BY c.opened_at, c.device LIMIT greatest(0, (SELECT m.hourly - count(r.id) FROM midas.remediations m LEFT JOIN midas.script_runs r ON r.tenant_id = m.tenant_id AND r.remediation_id = m.id AND r.created_at > clock_timestamp() - interval '1 hour' WHERE m.id = $1 GROUP BY m.hourly))")
                .bind(rule).bind(WAIT_SECONDS).bind(midas_protocol::script::STATE_CAPABILITY).execute(&mut *tx).await?.rows_affected();
            if made > 0 {
                tracing::info!(%tenant, %rule, runs = made, "alerts are being answered");
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_answer_health_alerts_within_bounds() {
        let rule = || NewRule {
            alert_kind: "health.services".into(),
            severity: "warning".into(),
            level: Level::Tenant,
            scope: Uuid::new_v4(),
            script: Uuid::new_v4(),
            version: 1,
            parameters: BTreeMap::new(),
            delay_seconds: 300,
            max_runs: 1,
            pause_seconds: 21_600,
            hourly: 20,
            outside_window: false,
        };
        assert!(rule().valid());
        let changes: [fn(&mut NewRule); 7] = [
            |rule| rule.alert_kind = "device.offline".into(),
            |rule| rule.alert_kind = "health.".into(),
            |rule| rule.severity = "info".into(),
            |rule| rule.level = Level::Site,
            |rule| rule.max_runs = 6,
            |rule| rule.pause_seconds = 60,
            |rule| rule.hourly = 0,
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut rule = rule();
            change(&mut rule);
            assert!(!rule.valid(), "{index}");
        }
    }
}
