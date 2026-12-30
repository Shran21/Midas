//! The emergency stop: nothing new is signed for the devices it covers, and what runs is ended.

use std::{
    collections::HashSet,
    sync::{Arc, RwLock},
    time::Duration,
};

use serde::Serialize;
use uuid::Uuid;

use crate::{
    administration::platform_admin,
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::Enrollment,
};

type Result<T> = std::result::Result<T, AccessError>;

/// How long the agents get to carry out the orders to end before their connections are replaced.
const GRACE: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Covered {
    platform: bool,
    tenants: HashSet<Uuid>,
}

/// What every connection's signing authority asks first. The database keeps the same state.
#[derive(Default)]
pub struct Halt {
    covered: RwLock<Covered>,
    /// Starting and lifting take turns.
    turn: tokio::sync::Mutex<()>,
}

impl Halt {
    pub fn covers(&self, tenant: Uuid) -> bool {
        let covered = self.covered.read().unwrap_or_else(|e| e.into_inner());
        covered.platform || covered.tenants.contains(&tenant)
    }

    pub fn check(&self, tenant: Uuid) -> Result<()> {
        match self.covers(tenant) {
            true => Err(AccessError::Halted),
            false => Ok(()),
        }
    }

    fn set(&self, scope: Option<Uuid>, on: bool) {
        let mut covered = self.covered.write().unwrap_or_else(|e| e.into_inner());
        match (scope, on) {
            (None, on) => covered.platform = on,
            (Some(tenant), true) => {
                covered.tenants.insert(tenant);
            }
            (Some(tenant), false) => {
                covered.tenants.remove(&tenant);
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Stop {
    pub reason: String,
    pub started_by: Option<String>,
    pub started_at: i64,
}
crate::database::postgres_row!(Stop {
    reason,
    started_by,
    started_at
});

/// The stops that hold for a customer: its own, and the one for everybody.
#[derive(Debug, Serialize)]
pub struct Stops {
    pub tenant: Option<Stop>,
    pub platform: Option<Stop>,
}

/// What a new stop ended.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ended {
    pub remote: usize,
    pub terminals: usize,
    pub scripts: usize,
    pub restarts: usize,
    pub joins: usize,
}

impl Enrollment {
    /// Before the first agent connects: a restart of the server lifts nothing.
    pub async fn load_halt(&self) -> std::result::Result<(), sqlx::Error> {
        let scopes: Vec<Option<Uuid>> = sqlx::query_scalar(
            "SELECT tenant_id FROM midas.emergency_stops WHERE lifted_at IS NULL",
        )
        .fetch_all(&self.pool)
        .await?;
        for scope in scopes {
            self.halt.set(scope, true);
        }
        Ok(())
    }

    /// For everyone who can see the customer: why nothing starts.
    pub async fn tenant_stops(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Stops> {
        self.authorizer
            .tenant_context(sessions, token, tenant)
            .await?;
        Ok(Stops {
            tenant: self.active_stop(Some(tenant)).await?,
            platform: self.active_stop(None).await?,
        })
    }

    pub async fn platform_stop(&self, sessions: &Sessions, token: &SessionToken) -> Result<Stops> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, false).await?;
        Ok(Stops {
            tenant: None,
            platform: self.active_stop(None).await?,
        })
    }

    /// How the backups of the whole server are doing.
    pub async fn platform_backup(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
    ) -> Result<Option<crate::install::backup::State>> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, false).await?;
        Ok(crate::install::backup::read_state(&self.pool).await?)
    }

    async fn active_stop(&self, scope: Option<Uuid>) -> Result<Option<Stop>> {
        Ok(sqlx::query_as("SELECT s.reason, o.display_name AS started_by, extract(epoch FROM s.started_at)::bigint AS started_at FROM midas.emergency_stops s LEFT JOIN midas.operators o ON o.id = s.started_by WHERE s.lifted_at IS NULL AND s.tenant_id IS NOT DISTINCT FROM $1")
            .bind(scope).fetch_optional(&self.pool).await?)
    }

    /// Whoever may stop needs no fresh passkey for it, because it has to be quick; lifting does.
    async fn stopper(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        scope: Option<Uuid>,
        lifting: bool,
    ) -> Result<SessionInfo> {
        let identity = sessions.validate(token, false).await?;
        match scope {
            None => platform_admin(&self.pool, &identity, lifting).await?,
            Some(tenant) => {
                let target = Target {
                    tenant,
                    device: None,
                };
                if lifting {
                    self.authorizer
                        .authorize_identity(&identity, target, Permission::EmergencyStop)
                        .await?;
                } else {
                    self.authorizer
                        .authorize_view(&identity, target, Permission::EmergencyStop)
                        .await?;
                }
            }
        }
        Ok(identity)
    }

    /// Suspends new work for one customer, or for all of them without `scope`, and ends what runs.
    pub async fn start_stop(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        scope: Option<Uuid>,
        reason: &str,
    ) -> Result<Ended> {
        let identity = self.stopper(sessions, token, scope, false).await?;
        let reason = reason.trim();
        if !(3..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
            return Err(AccessError::InvalidInput);
        }
        let _turn = self.halt.turn.lock().await;
        if self.active_stop(scope).await?.is_some() {
            return Err(AccessError::Conflict);
        }
        // From here on nothing is signed, even if writing it down takes a while.
        self.halt.set(scope, true);
        let actor = Actor::session(&identity);
        if let Err(error) = self.record_stop(scope, reason, &identity, actor).await {
            self.halt.set(scope, false);
            return Err(error);
        }
        let tenants = match scope {
            Some(tenant) => vec![tenant],
            None => {
                sqlx::query_scalar("SELECT tenant_id FROM midas.audit_tenants")
                    .fetch_all(&self.pool)
                    .await?
            }
        };
        let mut ended = Ended {
            remote: self
                .remote_requests
                .end_all(|tenant| tenants.contains(&tenant)),
            ..Ended::default()
        };
        for tenant in &tenants {
            // One customer's trouble must not keep the others running.
            if let Err(error) = self.end_work(*tenant, actor, &mut ended).await {
                tracing::error!(%tenant, ?error, "running work could not be ended completely");
            }
        }
        tokio::time::sleep(GRACE).await;
        // Every grant is bound to its connection, so replacing it voids whatever is still under way.
        for tenant in &tenants {
            match self.reconnect(*tenant).await {
                Ok(()) => self.changed(*tenant),
                Err(error) => tracing::error!(%tenant, ?error, "agents could not be reconnected"),
            }
        }
        tracing::warn!(?scope, ?ended, "emergency stop started");
        Ok(ended)
    }

    async fn record_stop(
        &self,
        scope: Option<Uuid>,
        reason: &str,
        identity: &SessionInfo,
        actor: Actor,
    ) -> Result<()> {
        let event = Event::new(Action::EmergencyStop, Outcome::Success, actor)
            .detail(
                "scope",
                if scope.is_some() {
                    "tenant"
                } else {
                    "platform"
                },
            )
            .detail("reason", reason);
        let mut tx = match scope {
            Some(tenant) => self.tenant_tx(tenant).await?,
            None => self.pool.begin().await?,
        };
        sqlx::query("INSERT INTO midas.emergency_stops (id, tenant_id, reason, started_by) VALUES ($1, $2, $3, $4)")
            .bind(Uuid::new_v4()).bind(scope).bind(reason).bind(identity.operator_id)
            .execute(&mut *tx).await?;
        append(&mut tx, scope, event).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn end_work(&self, tenant: Uuid, actor: Actor, ended: &mut Ended) -> Result<()> {
        ended.restarts += self.end_restarts(tenant, actor).await?;
        ended.joins += self.end_joins(tenant, actor).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let scripts: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM midas.script_runs WHERE status IN ('pending', 'running')",
        )
        .fetch_all(&mut *tx)
        .await?;
        let terminals: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM midas.terminals WHERE ending IS NULL")
                .fetch_all(&mut *tx)
                .await?;
        tx.commit().await?;
        let count = |ids: Vec<Uuid>, live: &crate::script_runs::Live| {
            ids.into_iter().filter(|id| live.cancel(*id)).count()
        };
        ended.scripts += count(scripts, &self.script_live);
        ended.terminals += count(terminals, &self.terminal_live);
        Ok(())
    }

    async fn reconnect(&self, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let devices: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.devices")
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        for device in devices {
            self.signal(device, |signal| signal.reconnect += 1);
        }
        Ok(())
    }

    /// Lets new work start again. What the stop ended stays ended.
    pub async fn lift_stop(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        scope: Option<Uuid>,
    ) -> Result<()> {
        let identity = self.stopper(sessions, token, scope, true).await?;
        let _turn = self.halt.turn.lock().await;
        let mut tx = match scope {
            Some(tenant) => self.tenant_tx(tenant).await?,
            None => self.pool.begin().await?,
        };
        let lifted = sqlx::query("UPDATE midas.emergency_stops SET lifted_by = $2, lifted_at = clock_timestamp() WHERE lifted_at IS NULL AND tenant_id IS NOT DISTINCT FROM $1")
            .bind(scope).bind(identity.operator_id).execute(&mut *tx).await?.rows_affected();
        if lifted == 0 {
            return Err(AccessError::Conflict);
        }
        let event = Event::new(
            Action::EmergencyLift,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail(
            "scope",
            if scope.is_some() {
                "tenant"
            } else {
                "platform"
            },
        );
        append(&mut tx, scope, event).await?;
        tx.commit().await?;
        self.halt.set(scope, false);
        tracing::warn!(?scope, "emergency stop lifted");
        if let Some(tenant) = scope {
            self.changed(tenant);
        }
        Ok(())
    }
}

async fn append(tx: &mut sqlx::PgConnection, scope: Option<Uuid>, mut event: Event) -> Result<()> {
    event.tenant = scope;
    match scope {
        Some(_) => audit::append_tenant(tx, &event).await?,
        None => audit::append_platform(tx, &event).await?,
    }
    Ok(())
}

pub(crate) fn shared() -> Arc<Halt> {
    Arc::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_platform_stop_and_a_tenant_stop_are_lifted_apart() {
        let halt = Halt::default();
        let (one, two) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(halt.check(one).is_ok());
        halt.set(Some(one), true);
        assert_eq!(halt.check(one), Err(AccessError::Halted));
        assert!(halt.check(two).is_ok());
        halt.set(None, true);
        assert!(halt.covers(two));
        halt.set(Some(one), false);
        assert!(halt.covers(one), "the platform's stop still holds");
        halt.set(None, false);
        assert!(!halt.covers(one) && !halt.covers(two));
    }
}
