//! Scheduled scripts. An occurrence gives each device one run that waits until the device is
//! free, or expires. The right of whoever scheduled it is checked again when the grant is signed.
//! A run whose end was not heard is settled with the agent's own record: it waits again only when
//! the agent says that it never started.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};

use midas_protocol::{
    Body,
    script::{Ending, Phase, State, parameters_fit},
};
use midas_remote_auth::script::Language;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    maintenance,
    script_runs::{ANSWER, By, GivenParameter, Order, Reserved, Run, refusal_reason, values, wire},
    scripts::Parameter,
};

type Result<T> = std::result::Result<T, AccessError>;
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

pub const TICK: Duration = Duration::from_secs(10);
const MAX_DEVICES: usize = 200;
/// Active jobs of one customer.
const MAX_JOBS: i64 = 200;
const LISTED: i64 = 100;
/// Waiting runs one round looks at; the oldest come first.
const ROUND: i64 = 1000;
/// Why a run still waits, as its `reason`.
const WAITS: [&str; 7] = [
    "halted",
    "offline",
    "busy",
    "support",
    "window",
    "window_short",
    "no_window",
];
/// A job starts within a year.
const HORIZON: i64 = 366 * 86_400;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Once,
    Day,
    Week,
}

impl Every {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Day => "day",
            Self::Week => "week",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewJob {
    pub script: Uuid,
    pub version: i32,
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    pub devices: Vec<Uuid>,
    /// Seconds since 1970; without it the job is due at once.
    #[serde(default)]
    pub starts_at: Option<i64>,
    pub every: Every,
    /// An IANA time zone: repetition keeps the local time.
    pub zone: String,
    /// How long a run waits for its device.
    pub window_seconds: i32,
}

#[derive(Debug, Serialize)]
pub struct JobDevice {
    pub id: Uuid,
    pub name: String,
    /// The state of the device's latest run of this job.
    pub status: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JobView {
    pub id: Uuid,
    pub script_id: Uuid,
    pub name: String,
    pub version: i32,
    pub operator: String,
    pub parameters: Vec<GivenParameter>,
    pub every: String,
    pub zone: String,
    pub window_seconds: i32,
    pub starts_at: i64,
    pub next_at: Option<i64>,
    pub cancelled: bool,
    pub devices: Vec<JobDevice>,
}

struct JobRow {
    id: Uuid,
    script_id: Uuid,
    name: String,
    version: i32,
    operator: String,
    parameters: String,
    every: String,
    zone: String,
    window_seconds: i32,
    starts_at: i64,
    next_at: Option<i64>,
    cancelled: bool,
}
crate::database::postgres_row!(JobRow {
    id,
    script_id,
    name,
    version,
    operator,
    parameters,
    every,
    zone,
    window_seconds,
    starts_at,
    next_at,
    cancelled
});

struct WaitingRow {
    id: Uuid,
    device: Uuid,
    script: Uuid,
    version: i32,
    operator: Uuid,
    outside_window: bool,
    name: String,
    archived: bool,
    language: String,
    body: String,
    timeout: i32,
    parameters: String,
}
crate::database::postgres_row!(WaitingRow {
    id,
    device,
    script,
    version,
    operator,
    outside_window,
    name,
    archived,
    language,
    body,
    timeout,
    parameters
});

/// The columns that name a run in the audit.
pub(crate) struct RunName {
    id: Uuid,
    device: Uuid,
    script: Uuid,
    version: i32,
    operator: Option<Uuid>,
    reason: Option<String>,
}

impl RunName {
    /// What kept an expired run from starting.
    fn waited_for(&self) -> Option<&'static str> {
        WAITS
            .into_iter()
            .find(|reason| Some(*reason) == self.reason.as_deref())
    }
}
crate::database::postgres_row!(RunName {
    id,
    device,
    script,
    version,
    operator,
    reason
});

macro_rules! returning {
    ($update:literal) => {
        concat!(
            $update,
            " RETURNING id, device_id AS device, script_id AS script, version, operator_id AS operator, reason"
        )
    };
}

pub(crate) async fn record_end(
    tx: &mut Tx<'_>,
    tenant: Uuid,
    run: &RunName,
    ending: &Settled,
) -> Result<()> {
    let outcome = match (ending.status, ending.code) {
        ("exited", Some(0)) | ("cancelled", _) => Outcome::Success,
        ("refused" | "expired", _) => Outcome::Denied,
        _ => Outcome::Failure,
    };
    let mut event = Event::new(Action::ScriptRunEnd, outcome, Actor::SYSTEM)
        .detail("run_id", run.id.to_string())
        .detail("script_id", run.script.to_string())
        .detail("version", run.version)
        .detail("result", ending.status);
    if let Some(operator) = run.operator {
        event = event.detail("requested_by", operator.to_string());
    }
    if let Some(reason) = ending.reason {
        event = event.detail("reason", reason);
    }
    if let Some(code) = ending.code {
        event = event.detail("exit_code", code);
    }
    event.tenant = Some(tenant);
    event.device = Some(run.device);
    audit::append_tenant(tx, &event).await?;
    Ok(())
}

/// What the agent's record makes of a run whose end was not heard.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    status: &'static str,
    reason: Option<&'static str>,
    code: Option<i32>,
    truncated: bool,
}

impl Settled {
    pub(crate) const fn new(status: &'static str, reason: Option<&'static str>) -> Self {
        Self {
            status,
            reason,
            code: None,
            truncated: false,
        }
    }

    /// `None` while the script still runs. `started` is what this server itself heard: such a run
    /// never waits again, whatever the agent has forgotten.
    fn from(state: &State, started: bool, may_wait: bool) -> Option<Self> {
        Some(match state.phase() {
            Phase::Running => return None,
            Phase::Unknown if started => Self::new("lost", Some("interrupted")),
            Phase::Unknown if may_wait => Self::new("waiting", None),
            Phase::Unknown => Self::new("refused", Some("connection")),
            Phase::Interrupted => Self::new("lost", Some("interrupted")),
            Phase::Refused => Self::new("refused", Some(refusal_reason(state.refusal()))),
            Phase::Ended => Self {
                code: state.exit_code,
                truncated: state.truncated,
                ..match state.ending() {
                    Ending::Exited => Self::new("exited", None),
                    Ending::TimedOut => Self::new("timed_out", None),
                    Ending::Cancelled => Self::new("cancelled", Some("connection")),
                    Ending::Lost | Ending::Unspecified => Self::new("lost", Some("interrupted")),
                }
            },
        })
    }
}

impl Enrollment {
    /// Schedules a script; needs the right to run it on every chosen device.
    pub async fn create_script_job(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewJob,
    ) -> Result<JobView> {
        let identity = sessions.validate(token, false).await?;
        let mut devices = new.devices.clone();
        devices.sort_unstable();
        devices.dedup();
        if devices.is_empty() || devices.len() > MAX_DEVICES {
            return Err(AccessError::InvalidInput);
        }
        for device in &devices {
            let target = Target {
                tenant,
                device: Some(*device),
            };
            self.authorizer
                .authorize_identity(&identity, target, Permission::ScriptExecute)
                .await?;
        }
        self.halt.check(tenant)?;
        let longest = match new.every {
            Every::Day => 86_400,
            Every::Once | Every::Week => 604_800,
        };
        if !(300..=longest).contains(&new.window_seconds) {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        let row: Option<String> = sqlx::query_scalar("SELECT v.parameters::text FROM midas.scripts s JOIN midas.script_versions v ON v.tenant_id = s.tenant_id AND v.script_id = s.id WHERE s.id = $1 AND v.version = $2 AND NOT s.archived")
            .bind(new.script).bind(new.version).fetch_optional(&mut *tx).await?;
        let declared: Vec<Parameter> = serde_json::from_str(&row.ok_or(AccessError::Denied)?)
            .map_err(|_| AccessError::Unavailable)?;
        let values = values(&declared, &new.parameters)?;
        // A secret is never stored, so it cannot wait for its run.
        if values.iter().any(|(_, _, secret)| *secret) || !parameters_fit(&wire(&values)) {
            return Err(AccessError::InvalidInput);
        }
        let kept: Vec<GivenParameter> = values.iter().map(GivenParameter::from).collect();
        let kept = serde_json::to_string(&kept).map_err(|_| AccessError::InvalidInput)?;
        let zone = maintenance::zone_known(&mut tx, &new.zone).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let starts = new.starts_at.unwrap_or(now);
        if !zone || !(now - 300..=now + HORIZON).contains(&starts) {
            return Err(AccessError::InvalidInput);
        }
        let active: i64 =
            sqlx::query_scalar("SELECT count(*) FROM midas.script_jobs WHERE next_at IS NOT NULL")
                .fetch_one(&mut *tx)
                .await?;
        if active >= MAX_JOBS {
            return Err(AccessError::Conflict);
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO midas.script_jobs (tenant_id, id, script_id, version, parameters, operator_id, starts_at, every, zone, window_seconds, next_at) VALUES ($1, $2, $3, $4, $5::jsonb, $6, to_timestamp($7::bigint), $8, $9, $10, to_timestamp($7::bigint))")
            .bind(tenant).bind(id).bind(new.script).bind(new.version).bind(kept)
            .bind(identity.operator_id).bind(starts).bind(new.every.as_str()).bind(&new.zone)
            .bind(new.window_seconds).execute(&mut *tx).await?;
        for device in &devices {
            sqlx::query("INSERT INTO midas.script_job_devices (tenant_id, job_id, device_id) VALUES ($1, $2, $3)")
                .bind(tenant).bind(id).bind(*device).execute(&mut *tx).await?;
        }
        let shown: serde_json::Map<String, serde_json::Value> = values
            .iter()
            .map(|(name, value, _)| (name.clone(), value.as_str().into()))
            .collect();
        let mut event = Event::new(
            Action::ScriptJobCreate,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("job_id", id.to_string())
        .detail("script_id", new.script.to_string())
        .detail("version", new.version)
        .detail("parameters", shown)
        .detail("starts_at", starts)
        .detail("every", new.every.as_str())
        .detail("zone", new.zone.as_str())
        .detail("window_seconds", new.window_seconds)
        .detail(
            "devices",
            devices.iter().map(Uuid::to_string).collect::<Vec<_>>(),
        );
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        let view = job_views(&mut tx, Some(id)).await?.pop();
        tx.commit().await?;
        view.ok_or(AccessError::Unavailable)
    }

    pub async fn script_jobs(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<JobView>> {
        self.script_reader(sessions, token, tenant).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let jobs = job_views(&mut tx, None).await?;
        tx.commit().await?;
        Ok(jobs)
    }

    /// No further occurrence, and no waiting run starts; a running script is stopped on its own.
    pub async fn cancel_script_job(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        job: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let devices: Vec<Uuid> = sqlx::query_scalar(
            "SELECT device_id FROM midas.script_job_devices WHERE job_id = $1 ORDER BY device_id",
        )
        .bind(job)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        if devices.is_empty() {
            return Err(AccessError::Denied);
        }
        for device in devices {
            let target = Target {
                tenant,
                device: Some(device),
            };
            self.authorizer
                .authorize_view(&identity, target, Permission::ScriptExecute)
                .await?;
        }
        let mut tx = self.tenant_tx(tenant).await?;
        let changed = sqlx::query("UPDATE midas.script_jobs SET next_at = NULL, cancelled_at = clock_timestamp() WHERE id = $1 AND cancelled_at IS NULL")
            .bind(job).execute(&mut *tx).await?.rows_affected();
        if changed == 0 {
            return Err(AccessError::Conflict);
        }
        let waiting: Vec<RunName> = sqlx::query_as(returning!("UPDATE midas.script_runs SET status = 'cancelled', reason = NULL, finished_at = clock_timestamp() WHERE job_id = $1 AND status = 'waiting'"))
            .bind(job).fetch_all(&mut *tx).await?;
        for run in &waiting {
            record_end(&mut tx, tenant, run, &Settled::new("cancelled", None)).await?;
        }
        let mut event = Event::new(
            Action::ScriptJobCancel,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("job_id", job.to_string())
        .detail("waiting_runs", waiting.len());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// One round of the scheduler: due occurrences become waiting runs, old ones expire, and what
    /// connected devices can settle or start is handed to them.
    pub async fn script_tick(self: &Arc<Self>) -> Result<()> {
        for tenant in self.tenants().await? {
            // One customer's trouble does not stop the others' jobs.
            if let Err(error) = self.remediation_round(tenant).await {
                tracing::error!(%tenant, ?error, "alerts could not be answered");
            }
            if let Err(error) = self.domain_round(tenant).await {
                tracing::error!(%tenant, ?error, "domain joins could not be followed");
            }
            if let Err(error) = self.script_round(tenant).await {
                tracing::error!(%tenant, ?error, "script scheduling failed");
            }
            if let Err(error) = self.patch_round(tenant).await {
                tracing::error!(%tenant, ?error, "update scheduling failed");
            }
            if let Err(error) = self.restart_round(tenant).await {
                tracing::error!(%tenant, ?error, "restart scheduling failed");
            }
        }
        Ok(())
    }

    async fn script_round(self: &Arc<Self>, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let due: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.script_jobs WHERE next_at <= clock_timestamp() ORDER BY next_at FOR UPDATE SKIP LOCKED")
            .fetch_all(&mut *tx).await?;
        for job in due {
            sqlx::query("INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, operator_id, parameters, status, job_id, due_at, expires_at) SELECT j.tenant_id, gen_random_uuid(), d.device_id, j.script_id, j.version, j.operator_id, j.parameters, 'waiting', j.id, j.next_at, j.next_at + make_interval(secs => j.window_seconds) FROM midas.script_jobs j JOIN midas.script_job_devices d ON d.tenant_id = j.tenant_id AND d.job_id = j.id WHERE j.id = $1 ON CONFLICT DO NOTHING")
                .bind(job).execute(&mut *tx).await?;
            // Counted from the first occurrence, so a clock change never shifts the local time.
            sqlx::query("UPDATE midas.script_jobs j SET next_at = CASE WHEN j.every = 'once' THEN NULL ELSE (SELECT min(o.at) FROM (SELECT ((j.starts_at AT TIME ZONE j.zone) + make_interval(days => n * p.days)) AT TIME ZONE j.zone AS at FROM (SELECT CASE j.every WHEN 'day' THEN 1 ELSE 7 END AS days) p, LATERAL generate_series(greatest(1, floor(extract(epoch FROM clock_timestamp() - j.starts_at) / 86400 / p.days)::integer - 1), greatest(1, floor(extract(epoch FROM clock_timestamp() - j.starts_at) / 86400 / p.days)::integer - 1) + 3) n) o WHERE o.at > clock_timestamp()) END WHERE j.id = $1")
                .bind(job).execute(&mut *tx).await?;
        }
        let expired: Vec<RunName> = sqlx::query_as(returning!("UPDATE midas.script_runs SET status = 'expired', finished_at = clock_timestamp() WHERE status = 'waiting' AND expires_at <= clock_timestamp()"))
            .fetch_all(&mut *tx).await?;
        for run in &expired {
            record_end(
                &mut tx,
                tenant,
                run,
                &Settled::new("expired", run.waited_for()),
            )
            .await?;
        }
        let open: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT device_id FROM midas.script_runs WHERE status IN ('pending', 'running')")
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        for device in open {
            self.settle_runs(tenant, device).await?;
        }
        let mut tx = self.tenant_tx(tenant).await?;
        // The agent's record is asked only while it surely still has it.
        let lost: Vec<(Uuid, Uuid)> = sqlx::query_as("SELECT DISTINCT ON (device_id) device_id, id FROM midas.script_runs WHERE status = 'lost' AND NOT settled AND created_at > clock_timestamp() - interval '30 days' ORDER BY device_id, created_at")
            .fetch_all(&mut *tx).await?;
        let waiting: Vec<WaitingRow> = sqlx::query_as("SELECT r.id, r.device_id AS device, r.script_id AS script, r.version, r.operator_id AS operator, r.outside_window, s.name, s.archived, v.language, v.body, v.timeout_seconds AS timeout, r.parameters::text AS parameters FROM midas.script_runs r JOIN midas.scripts s ON s.tenant_id = r.tenant_id AND s.id = r.script_id JOIN midas.script_versions v ON v.tenant_id = r.tenant_id AND v.script_id = r.script_id AND v.version = r.version WHERE r.status = 'waiting' AND r.operator_id IS NOT NULL ORDER BY r.due_at, r.created_at, r.id LIMIT $1")
            .bind(ROUND).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        for (device, run) in &lost {
            let identity = AgentIdentity {
                tenant,
                device: *device,
            };
            if let Some(reserved) = self.reserve_tracking(identity) {
                let (enrollment, run) = (self.clone(), *run);
                tokio::spawn(async move {
                    if let Err(error) = enrollment.settle_with_agent(identity, run, reserved).await
                    {
                        tracing::error!(%run, ?error, "script run not settled");
                    }
                });
            }
        }
        let mut started = HashSet::new();
        for row in waiting {
            if started.contains(&row.device) {
                continue;
            }
            let (run, device) = (row.id, row.device);
            match self.may_launch(tenant, &row).await? {
                Ok(reserved) => {
                    started.insert(device);
                    self.launch(tenant, row, reserved).await?;
                }
                // The operator sees what the run waits for.
                Err(reason) => {
                    let mut tx = self.tenant_tx(tenant).await?;
                    sqlx::query("UPDATE midas.script_runs SET reason = $2 WHERE id = $1 AND status = 'waiting' AND reason IS DISTINCT FROM $2")
                        .bind(run).bind(reason).execute(&mut *tx).await?;
                    tx.commit().await?;
                }
            }
        }
        Ok(())
    }

    /// The device's connection when the run may start on it now, else what it waits for.
    async fn may_launch(
        &self,
        tenant: Uuid,
        row: &WaitingRow,
    ) -> Result<std::result::Result<Reserved, &'static str>> {
        if self.halt.covers(tenant) {
            return Ok(Err("halted"));
        }
        if !row.outside_window {
            let mut tx = self.tenant_tx(tenant).await?;
            let blocked = maintenance::blocked(&mut tx, row.device, row.timeout.into()).await?;
            tx.commit().await?;
            if let Some(reason) = blocked {
                return Ok(Err(reason));
            }
        }
        let identity = AgentIdentity {
            tenant,
            device: row.device,
        };
        // Background work leaves the device alone during remote support.
        if self.remote_grants.busy(identity) {
            return Ok(Err("support"));
        }
        Ok(match self.script_agents.reserve(identity) {
            Ok(reserved) if reserved.offers.tracks => Ok(reserved),
            Err(AccessError::Conflict) => Err("busy"),
            _ => Err("offline"),
        })
    }

    /// The device's connection when it is free and its agent keeps a record of its runs.
    fn reserve_tracking(&self, identity: AgentIdentity) -> Option<Reserved> {
        self.script_agents
            .reserve(identity)
            .ok()
            .filter(|reserved| reserved.offers.tracks)
    }

    async fn launch(
        self: &Arc<Self>,
        tenant: Uuid,
        row: WaitingRow,
        reserved: Reserved,
    ) -> Result<()> {
        let given: Vec<GivenParameter> =
            serde_json::from_str(&row.parameters).map_err(|_| AccessError::Unavailable)?;
        let run = Run {
            id: row.id,
            target: Target {
                tenant,
                device: Some(row.device),
            },
            device: row.device,
            by: By::Job(row.operator),
            language: Language::parse(&row.language).ok_or(AccessError::Unavailable)?,
            body: row.body,
            values: given
                .into_iter()
                .map(|given| (given.name, given.value.unwrap_or_default(), given.secret))
                .collect(),
            timeout_seconds: row
                .timeout
                .try_into()
                .map_err(|_| AccessError::Unavailable)?,
            script: row.script,
            name: row.name,
            version: row.version,
        };
        let mut tx = self.tenant_tx(tenant).await?;
        if row.archived {
            let refused: Vec<RunName> = sqlx::query_as(returning!("UPDATE midas.script_runs SET status = 'refused', reason = 'archived', finished_at = clock_timestamp() WHERE id = $1 AND status = 'waiting'"))
                .bind(run.id).fetch_all(&mut *tx).await?;
            for run in &refused {
                record_end(
                    &mut tx,
                    tenant,
                    run,
                    &Settled::new("refused", Some("archived")),
                )
                .await?;
            }
            tx.commit().await?;
            return Ok(());
        }
        // Only one claim succeeds, and none after a cancellation or the expiry.
        let claimed = sqlx::query("UPDATE midas.script_runs SET status = 'pending', reason = NULL WHERE id = $1 AND status = 'waiting' AND expires_at > clock_timestamp()")
            .bind(run.id).execute(&mut *tx).await?.rows_affected();
        if claimed == 0 {
            return Ok(());
        }
        audit::append_tenant(
            &mut tx,
            &run.event(Action::ScriptRunRequest, Outcome::Success, "scheduled"),
        )
        .await?;
        let live = self.script_live.add(run.id);
        if let Err(error) = tx.commit().await {
            self.script_live.remove(run.id);
            return Err(error.into());
        }
        self.follow_script(run, reserved, live);
        Ok(())
    }

    /// Asks the agent what became of a run and stores the answer once.
    async fn settle_with_agent(
        &self,
        identity: AgentIdentity,
        run: Uuid,
        reserved: Reserved,
    ) -> Result<()> {
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let ask = Order::Ask { run, inbound };
        if reserved.orders.send(ask).await.is_err() {
            return Ok(());
        }
        let Ok(Some(Body::ScriptState(state))) =
            tokio::time::timeout(ANSWER, messages.recv()).await
        else {
            return Ok(());
        };
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let known: Option<(bool, bool)> = sqlx::query_as("SELECT r.started_at IS NOT NULL, coalesce(j.cancelled_at IS NULL AND r.expires_at > clock_timestamp(), false) FROM midas.script_runs r LEFT JOIN midas.script_jobs j ON j.tenant_id = r.tenant_id AND j.id = r.job_id WHERE r.id = $1 AND r.status = 'lost' AND NOT r.settled FOR UPDATE OF r")
            .bind(run).fetch_optional(&mut *tx).await?;
        let Some((started, may_wait)) = known else {
            return Ok(());
        };
        let Some(settled) = Settled::from(&state, started, may_wait) else {
            return Ok(());
        };
        let stored: Vec<RunName> = sqlx::query_as(returning!("UPDATE midas.script_runs SET status = $2, reason = $3, exit_code = $4, truncated = truncated OR $5, settled = true, finished_at = CASE WHEN $2 = 'waiting' THEN NULL ELSE finished_at END WHERE id = $1"))
            .bind(run).bind(settled.status).bind(settled.reason).bind(settled.code)
            .bind(settled.truncated).fetch_all(&mut *tx).await?;
        for run in &stored {
            record_end(&mut tx, identity.tenant, run, &settled).await?;
        }
        tx.commit().await?;
        tracing::info!(%run, status = settled.status, "script run settled with its agent");
        Ok(())
    }

    /// Takes back a run that still waits for its device.
    pub(crate) async fn cancel_waiting(&self, tenant: Uuid, run: Uuid) -> Result<bool> {
        let mut tx = self.tenant_tx(tenant).await?;
        let cancelled: Vec<RunName> = sqlx::query_as(returning!("UPDATE midas.script_runs SET status = 'cancelled', reason = NULL, finished_at = clock_timestamp() WHERE id = $1 AND status = 'waiting'"))
            .bind(run).fetch_all(&mut *tx).await?;
        for run in &cancelled {
            record_end(&mut tx, tenant, run, &Settled::new("cancelled", None)).await?;
        }
        tx.commit().await?;
        Ok(!cancelled.is_empty())
    }
}

async fn job_views(tx: &mut Tx<'_>, only: Option<Uuid>) -> Result<Vec<JobView>> {
    let rows: Vec<JobRow> = sqlx::query_as("SELECT j.id, j.script_id, s.name, j.version, o.display_name AS operator, j.parameters::text AS parameters, j.every, j.zone, j.window_seconds, extract(epoch FROM j.starts_at)::bigint AS starts_at, extract(epoch FROM j.next_at)::bigint AS next_at, j.cancelled_at IS NOT NULL AS cancelled FROM midas.script_jobs j JOIN midas.scripts s ON s.tenant_id = j.tenant_id AND s.id = j.script_id JOIN midas.operators o ON o.id = j.operator_id WHERE $1::uuid IS NULL OR j.id = $1 ORDER BY (j.next_at IS NULL), j.created_at DESC, j.id LIMIT $2")
        .bind(only).bind(LISTED).fetch_all(&mut **tx).await?;
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        let devices: Vec<(Uuid, String, Option<String>)> = sqlx::query_as("SELECT d.id, d.name, (SELECT r.status FROM midas.script_runs r WHERE r.tenant_id = m.tenant_id AND r.job_id = m.job_id AND r.device_id = m.device_id ORDER BY r.due_at DESC LIMIT 1) FROM midas.script_job_devices m JOIN midas.devices d ON d.tenant_id = m.tenant_id AND d.id = m.device_id WHERE m.job_id = $1 ORDER BY lower(d.name), d.id")
            .bind(row.id).fetch_all(&mut **tx).await?;
        views.push(JobView {
            id: row.id,
            script_id: row.script_id,
            name: row.name,
            version: row.version,
            operator: row.operator,
            parameters: serde_json::from_str(&row.parameters)
                .map_err(|_| AccessError::Unavailable)?,
            every: row.every,
            zone: row.zone,
            window_seconds: row.window_seconds,
            starts_at: row.starts_at,
            next_at: row.next_at,
            cancelled: row.cancelled,
            devices: devices
                .into_iter()
                .map(|(id, name, status)| JobDevice { id, name, status })
                .collect(),
        });
    }
    Ok(views)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(phase: Phase, ending: Ending) -> State {
        State {
            phase: phase as i32,
            ending: ending as i32,
            exit_code: (phase == Phase::Ended).then_some(3),
            ..State::default()
        }
    }

    #[test]
    fn only_a_run_that_never_started_may_wait_again() {
        let settle = |phase, started, may_wait| {
            Settled::from(&state(phase, Ending::Unspecified), started, may_wait)
                .map(|settled| (settled.status, settled.reason))
        };
        assert_eq!(settle(Phase::Unknown, false, true), Some(("waiting", None)));
        assert_eq!(
            settle(Phase::Unknown, false, false),
            Some(("refused", Some("connection")))
        );
        for (phase, started) in [(Phase::Unknown, true), (Phase::Interrupted, false)] {
            assert_eq!(
                settle(phase, started, true),
                Some(("lost", Some("interrupted")))
            );
        }
        assert_eq!(settle(Phase::Running, true, true), None);
        let ended = Settled::from(&state(Phase::Ended, Ending::Exited), true, true).unwrap();
        assert_eq!((ended.status, ended.code), ("exited", Some(3)));
    }
}
