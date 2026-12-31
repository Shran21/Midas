//! Reports that go out by themselves. A period of a schedule is written down once for each
//! recipient, before anything is sent, so neither a restart nor a second server doubles it.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Format, Result, language};
use crate::{
    alerts::{Mailer, backoff, valid_email},
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::Enrollment,
};

const SCHEDULES: i64 = 20;
const RECIPIENTS: usize = 10;
const ATTEMPTS: i32 = 6;
/// Periods missed for longer than this, by a server that was off, are not made up for.
const MISSED: &str = "62 days";
const BATCH: i64 = 20;
const LISTED: i64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Week,
    Month,
}

impl Every {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSchedule {
    pub every: Every,
    pub zone: String,
    pub language: String,
    pub recipients: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ScheduleView {
    pub id: Uuid,
    pub every: String,
    pub zone: String,
    pub language: String,
    pub recipients: Vec<String>,
    pub next_at: i64,
}
crate::database::postgres_row!(ScheduleView {
    id,
    every,
    zone,
    language,
    recipients,
    next_at
});

#[derive(Debug, Serialize)]
pub struct ReportDelivery {
    pub period_from: String,
    pub days: i32,
    pub recipient: String,
    /// `pending`, `sent` or `failed`.
    pub status: String,
    pub created_at: i64,
}
crate::database::postgres_row!(ReportDelivery {
    period_from,
    days,
    recipient,
    status,
    created_at
});

#[derive(Debug, Serialize)]
pub struct Schedules {
    pub schedules: Vec<ScheduleView>,
    pub deliveries: Vec<ReportDelivery>,
}

/// Six in the morning after the period, at the customer's own time.
macro_rules! first_sql {
    () => {
        "(date_trunc($1, clock_timestamp() AT TIME ZONE $2) + CASE $1 WHEN 'week' THEN interval '1 week' ELSE interval '1 month' END + interval '6 hours') AT TIME ZONE $2"
    };
}

struct Due {
    id: Uuid,
    recipient: String,
    attempts: i32,
    from: String,
    days: i32,
    zone: String,
    language: String,
}
crate::database::postgres_row!(Due {
    id,
    recipient,
    attempts,
    from,
    days,
    zone,
    language
});

/// First day, length, zone and language of a report.
type Which = (String, i32, String, String);
/// The report, with its file and the name of that.
type Made = (Which, Vec<u8>, String);

impl Enrollment {
    pub async fn report_schedules(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Schedules> {
        self.policy_operator(sessions, token, tenant, Permission::ReportManage, false)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let schedules = sqlx::query_as("SELECT id, every, zone, language, recipients, extract(epoch FROM next_at)::bigint AS next_at FROM midas.report_schedules ORDER BY created_at, id")
            .fetch_all(&mut *tx).await?;
        let deliveries = sqlx::query_as("SELECT period_from::text AS period_from, days, recipient, status, extract(epoch FROM created_at)::bigint AS created_at FROM midas.report_deliveries ORDER BY created_at DESC, recipient LIMIT $1")
            .bind(LISTED).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(Schedules {
            schedules,
            deliveries,
        })
    }

    pub async fn add_report_schedule(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewSchedule,
    ) -> Result<Uuid> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ReportManage, true)
            .await?;
        language(&new.language)?;
        let mut recipients: Vec<String> = new
            .recipients
            .iter()
            .map(|one| one.trim().to_owned())
            .collect();
        recipients.sort_by_key(|one| one.to_lowercase());
        recipients.dedup_by_key(|one| one.to_lowercase());
        if recipients.is_empty()
            || recipients.len() > RECIPIENTS
            || !recipients.iter().all(|one| valid_email(one))
        {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        if !crate::maintenance::zone_known(&mut tx, &new.zone).await? {
            return Err(AccessError::InvalidInput);
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.report_schedules")
            .fetch_one(&mut *tx)
            .await?;
        if count >= SCHEDULES {
            return Err(AccessError::Conflict);
        }
        let id = Uuid::new_v4();
        sqlx::query(concat!(
            "INSERT INTO midas.report_schedules (every, zone, tenant_id, id, language, recipients, next_at) VALUES ($1, $2, $3, $4, $5, $6, ",
            first_sql!(),
            ")"
        ))
        .bind(new.every.as_str())
        .bind(&new.zone)
        .bind(tenant)
        .bind(id)
        .bind(&new.language)
        .bind(&recipients)
        .execute(&mut *tx)
        .await?;
        let mut event = Event::new(
            Action::ReportScheduleAdd,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("schedule_id", id.to_string())
        .detail("every", new.every.as_str())
        .detail("recipients", recipients);
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Nothing more goes out, not even what was waiting.
    pub async fn remove_report_schedule(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        schedule: Uuid,
    ) -> Result<()> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ReportManage, true)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let gone = sqlx::query("DELETE FROM midas.report_schedules WHERE id = $1")
            .bind(schedule)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if gone == 0 {
            return Err(AccessError::Denied);
        }
        let mut event = Event::new(
            Action::ReportScheduleRemove,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("schedule_id", schedule.to_string());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Writes down the periods that are over and moves each schedule on by one.
    async fn note_reports(&self, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query(sqlx_core::sql_str::AssertSqlSafe(format!("INSERT INTO midas.report_deliveries (tenant_id, id, schedule_id, period_from, days, recipient) SELECT p.tenant_id, gen_random_uuid(), p.id, p.first, p.last - p.first, r FROM (SELECT s.tenant_id, s.id, s.recipients, date_trunc(s.every, s.next_at AT TIME ZONE s.zone)::date AS last, (date_trunc(s.every, s.next_at AT TIME ZONE s.zone) - CASE s.every WHEN 'week' THEN interval '1 week' ELSE interval '1 month' END)::date AS first FROM midas.report_schedules s WHERE s.next_at <= clock_timestamp() AND s.next_at > clock_timestamp() - interval '{MISSED}') p, unnest(p.recipients) AS r ON CONFLICT DO NOTHING")))
            .execute(&mut *tx).await?;
        sqlx::query("UPDATE midas.report_schedules SET next_at = (date_trunc(every, next_at AT TIME ZONE zone) + CASE every WHEN 'week' THEN interval '1 week' ELSE interval '1 month' END + interval '6 hours') AT TIME ZONE zone WHERE next_at <= clock_timestamp()")
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Makes and sends what is due; how many messages went out.
    pub async fn deliver_reports(&self, mailer: &Mailer) -> Result<usize> {
        let tenants: Vec<Uuid> =
            sqlx::query_scalar("SELECT tenant_id FROM midas.audit_tenants ORDER BY tenant_id")
                .fetch_all(&self.pool)
                .await?;
        let mut sent = 0;
        for tenant in tenants {
            self.note_reports(tenant).await?;
            if matches!(mailer, Mailer::Disabled) {
                continue;
            }
            let mut tx = self.tenant_tx(tenant).await?;
            // Leased, so that a crash while sending does not lose the message.
            let due: Vec<Due> = sqlx::query_as("UPDATE midas.report_deliveries d SET next_attempt_at = clock_timestamp() + interval '10 minutes', attempts = d.attempts + 1 FROM (SELECT id FROM midas.report_deliveries WHERE status = 'pending' AND next_attempt_at <= clock_timestamp() ORDER BY next_attempt_at, period_from, schedule_id LIMIT $1 FOR UPDATE SKIP LOCKED) due, midas.report_schedules s WHERE d.id = due.id AND s.id = d.schedule_id RETURNING d.id, d.recipient, d.attempts, d.period_from::text AS from, d.days, s.zone, s.language")
                .bind(BATCH).fetch_all(&mut *tx).await?;
            let customer: Option<String> =
                sqlx::query_scalar("SELECT name FROM midas.tenants WHERE id = $1")
                    .bind(tenant)
                    .fetch_optional(&mut *tx)
                    .await?;
            tx.commit().await?;
            let customer = customer.unwrap_or_default();
            // Everybody gets the very same file.
            let mut made: Option<Made> = None;
            for one in due {
                let which = (
                    one.from.clone(),
                    one.days,
                    one.zone.clone(),
                    one.language.clone(),
                );
                if made.as_ref().is_none_or(|(known, _, _)| *known != which) {
                    made = self
                        .period(tenant, &one)
                        .await
                        .map(|(bytes, name)| (which, bytes, name));
                }
                let result = match &made {
                    Some((_, bytes, name)) => {
                        let (subject, text) = letter(&customer, &one);
                        mailer
                            .send_file(
                                &one.recipient,
                                &subject,
                                &text,
                                name,
                                "application/pdf",
                                bytes.clone(),
                            )
                            .await
                    }
                    None => Err("the report could not be made".into()),
                };
                sent += usize::from(result.is_ok());
                self.note_sent(tenant, &one, result).await?;
            }
        }
        Ok(sent)
    }

    async fn period(&self, tenant: Uuid, one: &Due) -> Option<(Vec<u8>, String)> {
        let from = crate::install::report::day(&one.from).ok()?;
        let days = u16::try_from(one.days).ok()?;
        let report = self
            .compose(
                tenant,
                (from, days, &one.zone),
                language(&one.language).ok()?,
                Format::Pdf,
            )
            .await
            .inspect_err(|error| tracing::error!(%tenant, ?error, "a report was not made"))
            .ok()?;
        Some((report.bytes, report.name))
    }

    async fn note_sent(
        &self,
        tenant: Uuid,
        one: &Due,
        result: std::result::Result<(), String>,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let over = result.is_ok() || one.attempts >= ATTEMPTS;
        if let Err(error) = &result {
            tracing::warn!(%error, attempt = one.attempts, "a report was not sent");
        }
        let status = match (&result, over) {
            (Ok(()), _) => "sent",
            (Err(_), true) => "failed",
            (Err(_), false) => "pending",
        };
        sqlx::query("UPDATE midas.report_deliveries SET status = $2, next_attempt_at = clock_timestamp() + make_interval(secs => $3) WHERE id = $1")
            .bind(one.id).bind(status).bind(backoff(one.attempts))
            .execute(&mut *tx).await?;
        if over {
            let outcome = match result {
                Ok(()) => Outcome::Success,
                Err(_) => Outcome::Failure,
            };
            let mut event = Event::new(Action::ReportSend, outcome, Actor::SYSTEM)
                .detail("from", one.from.as_str())
                .detail("days", one.days)
                .detail("recipient", one.recipient.as_str());
            event.tenant = Some(tenant);
            audit::append_tenant(&mut tx, &event).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

fn letter(customer: &str, one: &Due) -> (String, String) {
    let customer: String = customer
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let (from, days) = (&one.from, one.days);
    if one.language == "hu" {
        (
            format!("MIDAS-riport: {customer}, {from}, {days} nap"),
            format!(
                "A mellékelt PDF {customer} kezelt gépeinek riportja {from} napjától, {days} napra.\n\n\
                 Ezt a levelet a MIDAS magától küldte. A küldést a MIDAS kezelőfelületén lehet leállítani.\n"
            ),
        )
    } else {
        (
            format!("MIDAS report: {customer}, {days} days from {from}"),
            format!(
                "The attached PDF is the report on the managed devices of {customer} for {days} days from {from}.\n\n\
                 MIDAS sent this message by itself. It can be stopped in the MIDAS panel.\n"
            ),
        )
    }
}
