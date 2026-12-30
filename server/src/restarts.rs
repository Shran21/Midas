//! Confirmed restarts of a device. A restart waits for the device and its maintenance window, the
//! agent warns signed-in users, who may ask for later a limited number of times, and it counts as
//! done only when the device comes back with an uptime that began after the restart was handed
//! over. A restart that was handed over is never repeated by itself.

use std::{sync::Arc, time::Duration};

use midas_protocol::{
    Body,
    restart::{Cancel, Deliver, Step},
};
use midas_remote_auth::{
    Connection,
    restart::{Claims, MAX_LIFETIME_SECONDS},
};
use prost::Message;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    maintenance,
    script_runs::{ANSWER, Order, Reserved, asked},
};

type Result<T> = std::result::Result<T, AccessError>;
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

/// How long the device may take to come back after the notice.
const RETURN_SECONDS: i32 = 15 * 60;
/// A postponed restart asks again this much later.
const POSTPONE_SECONDS: i32 = 60 * 60;
const LISTED: i64 = 20;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRestart {
    /// The device's name, typed by the operator as the confirmation.
    pub confirm: String,
    pub warning_seconds: i32,
    pub postponements: i32,
    /// Confirms a restart at any time, also outside the maintenance window.
    pub outside_window: bool,
    /// How long the restart may wait for the device and its window.
    pub wait_seconds: i32,
}

#[derive(Debug, Serialize)]
pub struct RestartView {
    pub id: Uuid,
    pub operator: String,
    pub warning_seconds: i32,
    pub postponements: i32,
    pub postponed: i32,
    pub outside_window: bool,
    pub status: String,
    pub reason: Option<String>,
    pub not_before: i64,
    pub expires_at: i64,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}
crate::database::postgres_row!(RestartView {
    id,
    operator,
    warning_seconds,
    postponements,
    postponed,
    outside_window,
    status,
    reason,
    not_before,
    expires_at,
    created_at,
    finished_at
});

struct Row {
    id: Uuid,
    device: Uuid,
    operator: Uuid,
    warning_seconds: i32,
    may_postpone: bool,
    outside_window: bool,
    reason: Option<String>,
}
crate::database::postgres_row!(Row {
    id,
    device,
    operator,
    warning_seconds,
    may_postpone,
    outside_window,
    reason
});

macro_rules! returning {
    ($update:literal) => {
        concat!(
            $update,
            " RETURNING id, device_id AS device, operator_id AS operator, warning_seconds, postponed < postponements AS may_postpone, outside_window, reason"
        )
    };
}

/// Records a change of a restart; the acting operator is known only for their own requests.
async fn record(
    tx: &mut Tx<'_>,
    tenant: Uuid,
    row: &Row,
    (action, outcome, actor): (Action, Outcome, Actor),
    result: &str,
) -> Result<()> {
    let mut event = Event::new(action, outcome, actor)
        .detail("restart_id", row.id.to_string())
        .detail("requested_by", row.operator.to_string())
        .detail("result", result);
    if let Some(reason) = &row.reason {
        event = event.detail("reason", reason.as_str());
    }
    event.tenant = Some(tenant);
    event.device = Some(row.device);
    audit::append_tenant(tx, &event).await?;
    Ok(())
}

async fn list(tx: &mut Tx<'_>, device: Uuid) -> Result<Vec<RestartView>> {
    Ok(sqlx::query_as("SELECT r.id, o.display_name AS operator, r.warning_seconds, r.postponements, r.postponed, r.outside_window, r.status, r.reason, extract(epoch FROM r.not_before)::bigint AS not_before, extract(epoch FROM r.expires_at)::bigint AS expires_at, extract(epoch FROM r.created_at)::bigint AS created_at, extract(epoch FROM r.finished_at)::bigint AS finished_at FROM midas.device_restarts r JOIN midas.operators o ON o.id = r.operator_id WHERE r.device_id = $1 ORDER BY r.created_at DESC, r.id LIMIT $2")
        .bind(device).bind(LISTED).fetch_all(&mut **tx).await?)
}

impl Enrollment {
    pub async fn device_restarts(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<Vec<RestartView>> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::UpdatesManage)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let restarts = list(&mut tx, device).await?;
        tx.commit().await?;
        Ok(restarts)
    }

    pub async fn request_restart(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        new: &NewRestart,
    ) -> Result<RestartView> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_identity(&identity, target, Permission::UpdatesManage)
            .await?;
        self.halt.check(tenant)?;
        if !(60..=3600).contains(&new.warning_seconds)
            || !(0..=5).contains(&new.postponements)
            || !(300..=604_800).contains(&new.wait_seconds)
        {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        // Locked, so two requests cannot both find the device without an open restart.
        let name: Option<String> = sqlx::query_scalar(
            "SELECT name FROM midas.devices WHERE id = $1 AND enrollment = 'active' FOR UPDATE",
        )
        .bind(device)
        .fetch_optional(&mut *tx)
        .await?;
        if name.ok_or(AccessError::Denied)? != new.confirm {
            return Err(AccessError::InvalidInput);
        }
        let open: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.device_restarts WHERE device_id = $1 AND status IN ('waiting', 'warning', 'restarting'))")
            .bind(device).fetch_one(&mut *tx).await?;
        if open {
            return Err(AccessError::Conflict);
        }
        let row: Row = sqlx::query_as(returning!("INSERT INTO midas.device_restarts (tenant_id, id, device_id, operator_id, warning_seconds, postponements, outside_window, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, clock_timestamp() + make_interval(secs => $8))"))
            .bind(tenant).bind(Uuid::new_v4()).bind(device).bind(identity.operator_id)
            .bind(new.warning_seconds).bind(new.postponements).bind(new.outside_window)
            .bind(new.wait_seconds).fetch_one(&mut *tx).await?;
        let mut event = Event::new(
            Action::RestartRequest,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("restart_id", row.id.to_string())
        .detail("warning_seconds", new.warning_seconds)
        .detail("postponements", new.postponements)
        .detail("outside_window", new.outside_window);
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        let view = list(&mut tx, device)
            .await?
            .into_iter()
            .find(|view| view.id == row.id)
            .ok_or(AccessError::Unavailable)?;
        tx.commit().await?;
        Ok(view)
    }

    /// Withdraws a restart that waits, or one whose notice period runs.
    pub async fn cancel_restart(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        restart: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::UpdatesManage)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM midas.device_restarts WHERE id = $1 AND device_id = $2)",
        )
        .bind(restart)
        .bind(device)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Err(AccessError::Denied);
        }
        let cancelled: Option<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = 'cancelled', reason = NULL, finished_at = clock_timestamp() WHERE id = $1 AND status = 'waiting'"))
            .bind(restart).fetch_optional(&mut *tx).await?;
        if let Some(row) = &cancelled {
            let who = (
                Action::RestartEnd,
                Outcome::Success,
                Actor::session(&identity),
            );
            record(&mut tx, tenant, row, who, "cancelled").await?;
        }
        tx.commit().await?;
        // During the notice the agent has to confirm that it stopped.
        if cancelled.is_none() && !self.script_live.cancel(restart) {
            return Err(AccessError::Conflict);
        }
        Ok(())
    }

    /// Withdraws every restart that has not happened yet, also during its notice period.
    pub(crate) async fn end_restarts(&self, tenant: Uuid, actor: Actor) -> Result<usize> {
        let mut tx = self.tenant_tx(tenant).await?;
        let cancelled: Vec<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = 'cancelled', reason = 'halted', finished_at = clock_timestamp() WHERE status = 'waiting'"))
            .fetch_all(&mut *tx).await?;
        for row in &cancelled {
            let who = (Action::RestartEnd, Outcome::Success, actor);
            record(&mut tx, tenant, row, who, "cancelled").await?;
        }
        let noticed: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM midas.device_restarts WHERE finished_at IS NULL")
                .fetch_all(&mut *tx)
                .await?;
        tx.commit().await?;
        let stopped = noticed
            .into_iter()
            .filter(|id| self.script_live.cancel(*id));
        Ok(cancelled.len() + stopped.count())
    }

    /// The restart part of one scheduler round.
    pub(crate) async fn restart_round(self: &Arc<Self>, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let expired: Vec<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = 'expired', finished_at = clock_timestamp() WHERE status = 'waiting' AND expires_at <= clock_timestamp()"))
            .fetch_all(&mut *tx).await?;
        for row in &expired {
            let who = (Action::RestartEnd, Outcome::Denied, Actor::SYSTEM);
            record(&mut tx, tenant, row, who, "expired").await?;
        }
        let overdue: Vec<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts r SET status = 'failed', reason = CASE WHEN (SELECT d.online FROM midas.devices d WHERE d.tenant_id = r.tenant_id AND d.id = r.device_id) THEN 'not_restarted' ELSE 'not_returned' END, finished_at = clock_timestamp() WHERE status IN ('warning', 'restarting') AND deadline_at <= clock_timestamp()"))
            .fetch_all(&mut *tx).await?;
        for row in &overdue {
            let who = (Action::RestartEnd, Outcome::Failure, Actor::SYSTEM);
            record(&mut tx, tenant, row, who, "failed").await?;
        }
        let waiting: Vec<Row> = sqlx::query_as("SELECT id, device_id AS device, operator_id AS operator, warning_seconds, postponed < postponements AS may_postpone, outside_window, reason FROM midas.device_restarts WHERE status = 'waiting' AND not_before <= clock_timestamp() ORDER BY created_at")
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        for row in waiting {
            match self.may_restart(tenant, &row).await? {
                Ok(reserved) => self.launch_restart(tenant, row, reserved).await?,
                Err(reason) => {
                    let mut tx = self.tenant_tx(tenant).await?;
                    sqlx::query("UPDATE midas.device_restarts SET reason = $2 WHERE id = $1 AND status = 'waiting' AND reason IS DISTINCT FROM $2")
                        .bind(row.id).bind(reason).execute(&mut *tx).await?;
                    tx.commit().await?;
                }
            }
        }
        Ok(())
    }

    async fn may_restart(
        &self,
        tenant: Uuid,
        row: &Row,
    ) -> Result<std::result::Result<Reserved, &'static str>> {
        if self.halt.covers(tenant) {
            return Ok(Err("halted"));
        }
        let identity = AgentIdentity {
            tenant,
            device: row.device,
        };
        if !row.outside_window {
            let mut tx = self.tenant_tx(tenant).await?;
            let blocked =
                maintenance::blocked(&mut tx, row.device, row.warning_seconds.into()).await?;
            tx.commit().await?;
            if let Some(reason) = blocked {
                return Ok(Err(reason));
            }
        }
        if self.remote_grants.busy(identity) {
            return Ok(Err("support"));
        }
        Ok(match self.script_agents.reserve(identity) {
            Ok(reserved) if reserved.offers.restarts => Ok(reserved),
            Ok(_) => Err("not_offered"),
            Err(AccessError::Conflict) => Err("busy"),
            Err(_) => Err("offline"),
        })
    }

    async fn launch_restart(
        self: &Arc<Self>,
        tenant: Uuid,
        row: Row,
        reserved: Reserved,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        // From here on the device may restart; only its own word or its uptime settles it.
        let claimed = sqlx::query("UPDATE midas.device_restarts SET status = 'warning', reason = NULL, delivered_at = clock_timestamp(), deadline_at = clock_timestamp() + make_interval(secs => warning_seconds + $2) WHERE id = $1 AND status = 'waiting' AND expires_at > clock_timestamp()")
            .bind(row.id).bind(RETURN_SECONDS).execute(&mut *tx).await?.rows_affected();
        if claimed == 0 {
            return Ok(());
        }
        let mut cancelled = self.script_live.add(row.id);
        if let Err(error) = tx.commit().await {
            self.script_live.remove(row.id);
            return Err(error.into());
        }
        let enrollment = self.clone();
        tokio::spawn(async move {
            let followed = enrollment
                .follow_restart(tenant, &row, &reserved, &mut cancelled)
                .await;
            if let Err(error) = followed {
                tracing::error!(restart = %row.id, ?error, "restart not followed");
            }
            enrollment.script_live.remove(row.id);
        });
        Ok(())
    }

    async fn follow_restart(
        &self,
        tenant: Uuid,
        row: &Row,
        reserved: &Reserved,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Result<()> {
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let start = Order::Restart {
            run: row.id,
            inbound,
        };
        let sent = reserved.orders.send(start).await.is_ok();
        let answer = tokio::time::timeout(ANSWER, messages.recv()).await;
        let challenge = match answer {
            Ok(Some(Body::RestartChallenge(answer))) if sent => {
                Uuid::from_slice(&answer.challenge).ok()
            }
            _ => None,
        };
        // Nothing was handed over yet, so it may simply wait again.
        let Some(challenge) = challenge else {
            return self.settle_restart(tenant, row, "waiting", None).await;
        };
        let grant = match self.grant_restart(tenant, row, reserved, challenge).await {
            Ok(grant) => grant,
            Err(AccessError::Denied) => {
                return self
                    .settle_restart(tenant, row, "refused", Some("denied"))
                    .await;
            }
            Err(error) => {
                self.settle_restart(tenant, row, "waiting", None).await?;
                return Err(error);
            }
        };
        let run = row.id.as_bytes().to_vec();
        let deliver = Body::RestartDeliver(Deliver {
            run: run.clone(),
            grant,
        });
        if reserved
            .orders
            .send(Order::Send(Box::new(deliver)))
            .await
            .is_err()
        {
            return Ok(());
        }
        let notice = Duration::from_secs(row.warning_seconds.max(0) as u64);
        let end = tokio::time::Instant::now() + notice + 2 * ANSWER;
        let mut told = false;
        loop {
            let step = tokio::select! {
                message = messages.recv() => match message {
                    Some(Body::RestartProgress(progress)) => progress.step(),
                    Some(_) => continue,
                    // The connection is gone, perhaps because the device restarts.
                    None => return Ok(()),
                },
                () = asked(cancelled), if !told => {
                    told = true;
                    let cancel = Body::RestartCancel(Cancel { run: run.clone() });
                    let _ = reserved.orders.send(Order::Send(Box::new(cancel))).await;
                    continue;
                }
                () = tokio::time::sleep_until(end) => return Ok(()),
            };
            return match step {
                Step::Warning | Step::Unspecified => continue,
                Step::Restarting => {
                    self.settle_restart(tenant, row, "restarting", None).await?;
                    // The operating system may still refuse.
                    continue;
                }
                Step::Postponed => self.postpone_restart(tenant, row).await,
                Step::Refused => {
                    self.settle_restart(tenant, row, "refused", Some("grant"))
                        .await
                }
                Step::Failed => {
                    self.settle_restart(tenant, row, "failed", Some("not_accepted"))
                        .await
                }
                Step::Cancelled => self.settle_restart(tenant, row, "cancelled", None).await,
            };
        }
    }

    async fn grant_restart(
        &self,
        tenant: Uuid,
        row: &Row,
        reserved: &Reserved,
        challenge: Uuid,
    ) -> Result<Vec<u8>> {
        let target = Target {
            tenant,
            device: Some(row.device),
        };
        self.authorizer
            .authorize_operator(row.operator, target, Permission::UpdatesManage)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge,
            run: row.id,
            operator: row.operator,
            connection: Connection {
                tenant,
                device: row.device,
                id: reserved.connection,
            },
            warning_seconds: row
                .warning_seconds
                .try_into()
                .map_err(|_| AccessError::Unavailable)?,
            may_postpone: row.may_postpone,
            issued_at: now,
            expires_at: now + MAX_LIFETIME_SECONDS,
        };
        let grant = reserved.authority.sign_restart(&claims)?;
        let who = (
            Action::RestartGranted,
            Outcome::Success,
            Actor {
                operator: Some(row.operator),
                session: None,
            },
        );
        record(&mut tx, tenant, row, who, "issued").await?;
        tx.commit().await?;
        Ok(grant.encode_to_vec())
    }

    async fn settle_restart(
        &self,
        tenant: Uuid,
        row: &Row,
        status: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let changed: Option<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = $2, reason = $3, finished_at = CASE WHEN $2 IN ('waiting', 'restarting') THEN NULL ELSE clock_timestamp() END WHERE id = $1 AND status IN ('warning', 'restarting')"))
            .bind(row.id).bind(status).bind(reason).fetch_optional(&mut *tx).await?;
        if let Some(changed) = &changed
            && !["waiting", "restarting"].contains(&status)
        {
            let outcome = match status {
                "cancelled" => Outcome::Success,
                "refused" => Outcome::Denied,
                _ => Outcome::Failure,
            };
            let who = (Action::RestartEnd, outcome, Actor::SYSTEM);
            record(&mut tx, tenant, changed, who, status).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn postpone_restart(&self, tenant: Uuid, row: &Row) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let postponed: Option<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = 'waiting', reason = 'postponed', postponed = postponed + 1, not_before = clock_timestamp() + make_interval(secs => $2) WHERE id = $1 AND status = 'warning' AND postponed < postponements"))
            .bind(row.id).bind(POSTPONE_SECONDS).fetch_optional(&mut *tx).await?;
        if let Some(postponed) = &postponed {
            let who = (Action::RestartPostpone, Outcome::Success, Actor::SYSTEM);
            record(&mut tx, tenant, postponed, who, "postponed").await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The device said hello with this uptime: a restart handed over before it started is done,
    /// also one that was already given up as not returned.
    pub(crate) async fn restart_returned(
        &self,
        identity: AgentIdentity,
        uptime: u64,
    ) -> Result<()> {
        let uptime = i64::try_from(uptime).unwrap_or(i64::MAX).min(1 << 40);
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let returned: Vec<Row> = sqlx::query_as(returning!("UPDATE midas.device_restarts SET status = 'returned', reason = NULL, finished_at = clock_timestamp() WHERE device_id = $1 AND (status IN ('warning', 'restarting') OR (status = 'failed' AND reason = 'not_returned')) AND extract(epoch FROM clock_timestamp() - delivered_at) > $2::bigint"))
            .bind(identity.device).bind(uptime).fetch_all(&mut *tx).await?;
        for row in &returned {
            let who = (Action::RestartEnd, Outcome::Success, Actor::SYSTEM);
            record(&mut tx, identity.tenant, row, who, "returned").await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
