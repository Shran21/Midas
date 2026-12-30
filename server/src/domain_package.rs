//! Joining a device to the customer's domain. The device gives a key for this one package, the
//! connector creates the computer in the directory with an account of its own and seals the
//! package to that key, and the device takes it for its next restart. The server only carries and
//! briefly keeps what it cannot read. After the restart the device itself tells whether it is a
//! member. Whatever may have happened without an answer is never repeated by itself.

use std::{sync::Arc, time::Duration};

use midas_protocol::{
    Body,
    domain::{
        Applied, Apply, Details, Membership, Outcome as Answer, Prepare, Provision, Ready,
        Verified, Verify,
    },
};
use midas_remote_auth::{
    Connection,
    join::{self, Claims, MAX_LIFETIME_SECONDS, MAX_SEALED, Purpose, package_digest},
};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    script_runs::{Offers, Order, Reserved},
};

type Result<T> = std::result::Result<T, AccessError>;

/// A check older than this says too little about the device and the directory.
const CHECK_SECONDS: f64 = 900.0;
/// How long a package waits for its device.
const KEPT_SECONDS: f64 = 3600.0;
/// How long an agent may take to answer an announcement, and to do its part.
const ANSWER: Duration = Duration::from_secs(30);
const WORK: Duration = Duration::from_secs(180);
/// How often a device is asked whether it has become a member.
const ASK_SECONDS: f64 = 60.0;
/// Replication and a slow network may keep a new member from being accepted for a while.
const TRUST_SECONDS: i64 = 1800;
/// Clocks and the measured uptime may differ this much.
const MARGIN: i64 = 5;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    /// The check the operator has seen.
    pub check: Uuid,
    /// Take over the account of this name that is already in the unit.
    pub reuse: bool,
}

#[derive(Debug, Serialize)]
pub struct JoinView {
    pub id: Uuid,
    pub operator: String,
    pub connector: String,
    pub domain: String,
    pub unit: String,
    pub name: String,
    pub status: String,
    pub reason: Option<String>,
    pub error: Option<i64>,
    pub created_at: i64,
    /// Until when the package waits for the device.
    pub kept_until: Option<i64>,
    /// When the device was first seen again after its restart.
    pub returned_at: Option<i64>,
    pub finished_at: Option<i64>,
}
crate::database::postgres_row!(JoinView {
    id,
    operator,
    connector,
    domain,
    unit,
    name,
    status,
    reason,
    error,
    created_at,
    kept_until,
    returned_at,
    finished_at
});

struct Join {
    id: Uuid,
    device: Uuid,
    connector: Uuid,
    operator: Uuid,
    domain: String,
    unit: String,
    name: String,
    reuse: bool,
    status: String,
    recipient: Option<Vec<u8>>,
    sealed: Option<Vec<u8>>,
}
crate::database::postgres_row!(Join {
    id,
    device,
    connector,
    operator,
    domain,
    unit,
    name,
    reuse,
    status,
    recipient,
    sealed
});

macro_rules! joins {
    ($rest:literal) => {
        concat!("SELECT id, device_id AS device, connector_id AS connector, operator_id AS operator, domain, unit, name, reuse, status, recipient, sealed FROM midas.domain_joins ", $rest)
    };
}

/// How a join ended, or why it has not begun.
struct End {
    status: &'static str,
    reason: Option<&'static str>,
    error: Option<u32>,
}

impl End {
    const fn failed(reason: &'static str) -> Self {
        Self {
            status: "failed",
            reason: Some(reason),
            error: None,
        }
    }
}

impl Join {
    fn details(&self) -> Details {
        Details {
            domain: self.domain.clone(),
            unit: self.unit.clone(),
            name: self.name.clone(),
            reuse: self.reuse,
        }
    }

    fn target(&self, tenant: Uuid) -> Target {
        Target {
            tenant,
            device: Some(self.device),
        }
    }

    fn event(&self, tenant: Uuid, action: Action, outcome: Outcome, result: &str) -> Event {
        let mut event = Event::new(action, outcome, Actor::operator(self.operator))
            .detail("join_id", self.id.to_string())
            .detail("connector", self.connector.to_string())
            .detail("domain", self.domain.as_str())
            .detail("unit", self.unit.as_str())
            .detail("name", self.name.as_str())
            .detail("reuse", self.reuse)
            .detail("result", result);
        event.tenant = Some(tenant);
        event.device = Some(self.device);
        event
    }
}

/// An agent that has answered an announcement and waits for what follows.
struct Talk {
    reserved: Reserved,
    messages: mpsc::UnboundedReceiver<Body>,
}

/// Which part of a join an agent is asked for.
#[derive(Clone, Copy)]
enum Part {
    Provision,
    Apply,
}

impl Part {
    const fn offered(self, offers: &Offers) -> bool {
        match self {
            Self::Provision => offers.domain_provision,
            Self::Apply => offers.domain_check,
        }
    }
    const fn purpose(self) -> Purpose {
        match self {
            Self::Provision => Purpose::Provision,
            Self::Apply => Purpose::Apply,
        }
    }
}

impl Enrollment {
    /// Starts joining a device, from the check the operator has just seen.
    pub async fn start_join(
        self: &Arc<Self>,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        request: &StartRequest,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_identity(&identity, target, Permission::DomainJoin)
            .await?;
        self.halt.check(tenant)?;
        let mut tx = self.tenant_tx(tenant).await?;
        // Only the latest check counts, made with the connector as it is set now.
        type Row = (Uuid, String, String, String, bool);
        let row: Option<Row> = sqlx::query_as("SELECT c.device_id, k.domain, k.unit, k.name, EXISTS (SELECT 1 FROM jsonb_array_elements(k.items) i WHERE i->>'id' = 'account' AND i->>'code' = 'exists') FROM midas.domain_checks k JOIN midas.directory_connectors c ON c.tenant_id = k.tenant_id AND c.revision = k.connector_revision AND c.domain = k.domain WHERE k.id = $1 AND k.device_id = $2 AND k.ready AND k.created_at > clock_timestamp() - make_interval(secs => $3) AND NOT EXISTS (SELECT 1 FROM midas.domain_checks n WHERE n.tenant_id = k.tenant_id AND n.device_id = k.device_id AND n.created_at > k.created_at)")
            .bind(request.check).bind(device).bind(CHECK_SECONDS).fetch_optional(&mut *tx).await?;
        let (connector, domain, unit, name, exists) = row.ok_or(AccessError::Conflict)?;
        // Taking over an account is always the operator's own decision, and only when there is one.
        if exists != request.reuse {
            return Err(AccessError::Conflict);
        }
        let join = Join {
            id: Uuid::new_v4(),
            device,
            connector,
            operator: identity.operator_id,
            domain,
            unit,
            name,
            reuse: request.reuse,
            status: "requested".into(),
            recipient: None,
            sealed: None,
        };
        let begun = sqlx::query("INSERT INTO midas.domain_joins (tenant_id, id, device_id, connector_id, check_id, operator_id, domain, unit, name, reuse) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(join.id).bind(device).bind(connector).bind(request.check)
            .bind(join.operator).bind(&join.domain).bind(&join.unit).bind(&join.name)
            .bind(join.reuse).execute(&mut *tx).await?.rows_affected();
        if begun == 0 {
            return Err(AccessError::Conflict);
        }
        let mut event = join.event(
            tenant,
            Action::DomainJoinRequest,
            Outcome::Success,
            "requested",
        );
        event.actor = Actor::session(&identity);
        audit::append_tenant(&mut tx, &event).await?;
        let _ = self.script_live.add(join.id);
        if let Err(error) = tx.commit().await {
            self.script_live.remove(join.id);
            return Err(error.into());
        }
        let enrollment = self.clone();
        tokio::spawn(async move {
            if let Err(error) = enrollment.make_package(tenant, &join).await {
                tracing::error!(join = %join.id, ?error, "domain join not followed");
            }
            enrollment.script_live.remove(join.id);
        });
        Ok(())
    }

    /// Withdraws a package its device has not taken yet. The computer stays in the directory.
    pub async fn cancel_join(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        join: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::DomainJoin)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let row: Option<Join> = sqlx::query_as(joins!(
            "WHERE id = $1 AND device_id = $2 AND status = 'provisioned' FOR UPDATE"
        ))
        .bind(join)
        .bind(device)
        .fetch_optional(&mut *tx)
        .await?;
        let join = row.ok_or(AccessError::Conflict)?;
        let end = End {
            status: "cancelled",
            reason: Some("operator"),
            error: None,
        };
        finish(&mut tx, tenant, &join, &end, Actor::session(&identity)).await?;
        tx.commit().await?;
        self.changed(tenant);
        Ok(())
    }

    /// Withdraws every package no device has taken yet.
    pub(crate) async fn end_joins(&self, tenant: Uuid, actor: Actor) -> Result<usize> {
        let mut tx = self.tenant_tx(tenant).await?;
        let waiting: Vec<Join> = sqlx::query_as(joins!("WHERE status = 'provisioned' FOR UPDATE"))
            .fetch_all(&mut *tx)
            .await?;
        for join in &waiting {
            let end = End {
                status: "cancelled",
                reason: Some("halted"),
                error: None,
            };
            finish(&mut tx, tenant, join, &end, actor).await?;
        }
        tx.commit().await?;
        Ok(waiting.len())
    }

    /// The device's latest join.
    pub(crate) async fn latest_join(&self, tenant: Uuid, device: Uuid) -> Result<Option<JoinView>> {
        let mut tx = self.tenant_tx(tenant).await?;
        let join = sqlx::query_as("SELECT j.id, o.display_name AS operator, d.name AS connector, j.domain, j.unit, j.name, j.status, j.reason, j.error, extract(epoch FROM j.created_at)::bigint AS created_at, CASE WHEN j.sealed IS NOT NULL THEN extract(epoch FROM j.sealed_until)::bigint END AS kept_until, extract(epoch FROM j.returned_at)::bigint AS returned_at, extract(epoch FROM j.finished_at)::bigint AS finished_at FROM midas.domain_joins j JOIN midas.operators o ON o.id = j.operator_id JOIN midas.devices d ON d.tenant_id = j.tenant_id AND d.id = j.connector_id WHERE j.device_id = $1 ORDER BY j.created_at DESC, j.id LIMIT 1")
            .bind(device).fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        Ok(join)
    }

    /// Announces a join to an agent and returns its answer with the conversation.
    async fn announce(
        &self,
        tenant: Uuid,
        device: Uuid,
        join: Uuid,
        part: Part,
    ) -> std::result::Result<(Talk, Body), &'static str> {
        let reserved = match self.script_agents.reserve(AgentIdentity { tenant, device }) {
            Ok(reserved) if part.offered(&reserved.offers) => reserved,
            Ok(_) => return Err("not_enabled"),
            Err(AccessError::Conflict) => return Err("busy"),
            Err(_) => return Err("offline"),
        };
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let order = Order::Open {
            run: join,
            inbound,
            message: Box::new(Body::DomainPrepare(Prepare {
                run: join.as_bytes().to_vec(),
                apply: matches!(part, Part::Apply),
            })),
        };
        if reserved.orders.send(order).await.is_err() {
            return Err("offline");
        }
        match tokio::time::timeout(ANSWER, messages.recv()).await {
            Ok(Some(answer)) => Ok((Talk { reserved, messages }, answer)),
            Ok(None) => Err("offline"),
            Err(_) => Err("no_answer"),
        }
    }

    /// Signs one part of a join after asking for the operator's right as it is now.
    async fn grant_join(
        &self,
        tenant: Uuid,
        join: &Join,
        part: Part,
        (talk, agent, ready): (&Talk, Uuid, &Ready),
        subject: [u8; 32],
    ) -> Result<Vec<u8>> {
        self.authorizer
            .authorize_operator(join.operator, join.target(tenant), Permission::DomainJoin)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::from_slice(&ready.challenge).map_err(|_| AccessError::InvalidInput)?,
            join: join.id,
            operator: join.operator,
            connection: Connection {
                tenant,
                device: agent,
                id: talk.reserved.connection,
            },
            target: join.device,
            details: join::Details {
                domain: &join.domain,
                unit: &join.unit,
                name: &join.name,
                reuse: join.reuse,
            }
            .digest(),
            subject,
            issued_at: now,
            expires_at: now + MAX_LIFETIME_SECONDS,
        };
        let grant = talk.reserved.authority.sign_join(part.purpose(), &claims)?;
        let what = match part {
            Part::Provision => "provision",
            Part::Apply => "apply",
        };
        // No grant leaves the server without its audit entry.
        let event = join
            .event(tenant, Action::DomainJoinGrant, Outcome::Success, "issued")
            .detail("purpose", what)
            .detail("grant_id", claims.id.to_string());
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(grant.encode_to_vec())
    }

    /// Asks the device for its key and the connector for a package sealed to it.
    async fn make_package(&self, tenant: Uuid, join: &Join) -> Result<()> {
        let key = match self
            .announce(tenant, join.device, join.id, Part::Apply)
            .await
        {
            Ok((_, Body::DomainReady(ready))) => <[u8; 32]>::try_from(ready.key).ok(),
            Ok(_) => None,
            Err(reason) => return self.end_join(tenant, join, &End::failed(reason)).await,
        };
        let Some(key) = key else {
            return self.end_join(tenant, join, &End::failed("no_answer")).await;
        };
        let connector = match self
            .announce(tenant, join.connector, join.id, Part::Provision)
            .await
        {
            Ok((talk, Body::DomainReady(ready))) => (talk, ready),
            Ok(_) => return self.end_join(tenant, join, &End::failed("connector")).await,
            Err(reason) => {
                tracing::warn!(join = %join.id, reason, "the connector cannot create the computer");
                return self.end_join(tenant, join, &End::failed("connector")).await;
            }
        };
        let (mut talk, ready) = connector;
        let who = (&talk, join.connector, &ready);
        let grant = match self
            .grant_join(tenant, join, Part::Provision, who, key)
            .await
        {
            Ok(grant) => grant,
            Err(AccessError::Denied) => {
                return self.end_join(tenant, join, &End::failed("denied")).await;
            }
            Err(error) => {
                self.end_join(tenant, join, &End::failed("server")).await?;
                return Err(error);
            }
        };
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("UPDATE midas.domain_joins SET status = 'provisioning', recipient = $2 WHERE id = $1 AND status = 'requested'")
            .bind(join.id).bind(&key[..]).execute(&mut *tx).await?;
        tx.commit().await?;
        self.changed(tenant);
        let provision = Body::DomainProvision(Provision {
            run: join.id.as_bytes().to_vec(),
            grant,
            details: Some(join.details()),
        });
        // From here on the computer may exist in the directory whatever is heard of it.
        let unknown = End::failed("unknown");
        let send = Order::Send(Box::new(provision));
        if talk.reserved.orders.send(send).await.is_err() {
            return self.end_join(tenant, join, &unknown).await;
        }
        let made = match tokio::time::timeout(WORK, talk.messages.recv()).await {
            Ok(Some(Body::DomainProvisioned(made))) => made,
            _ => return self.end_join(tenant, join, &unknown).await,
        };
        let end = match made.outcome() {
            Answer::Done if (49..=MAX_SEALED).contains(&made.sealed.len()) => None,
            Answer::Refused => Some(End::failed("refused")),
            Answer::Failed => Some(End {
                error: Some(made.error),
                ..End::failed("directory")
            }),
            _ => Some(unknown),
        };
        if let Some(end) = end {
            return self.end_join(tenant, join, &end).await;
        }
        // The connector's place is free again before the device is asked; they may be one.
        drop(talk);
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("UPDATE midas.domain_joins SET status = 'provisioned', sealed = $2, sealed_until = clock_timestamp() + make_interval(secs => $3) WHERE id = $1 AND status = 'provisioning'")
            .bind(join.id).bind(&made.sealed).bind(KEPT_SECONDS).execute(&mut *tx).await?;
        tx.commit().await?;
        self.changed(tenant);
        self.deliver_package(tenant, join.id).await
    }

    /// Hands the package over, or learns what became of an earlier delivery.
    async fn deliver_package(&self, tenant: Uuid, id: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let join: Option<Join> = sqlx::query_as(joins!(
            "WHERE id = $1 AND status IN ('provisioned', 'delivered')"
        ))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        let Some(join) = join else { return Ok(()) };
        let Ok((mut talk, answer)) = self
            .announce(tenant, join.device, join.id, Part::Apply)
            .await
        else {
            // The next round tries again while the package is kept.
            return Ok(());
        };
        let ready = match answer {
            Body::DomainApplied(applied) => return self.settle_join(tenant, &join, &applied).await,
            Body::DomainReady(ready) => ready,
            _ => return Ok(()),
        };
        // The device has not begun, so nothing is lost by giving up here.
        let Some(sealed) = join.sealed.clone() else {
            let end = End {
                status: "expired",
                reason: None,
                error: None,
            };
            return self.end_join(tenant, &join, &end).await;
        };
        if join.recipient.as_deref() != Some(&ready.key[..]) {
            return self.end_join(tenant, &join, &End::failed("key_lost")).await;
        }
        let who = (&talk, join.device, &ready);
        let grant = match self
            .grant_join(tenant, &join, Part::Apply, who, package_digest(&sealed))
            .await
        {
            Ok(grant) => grant,
            Err(AccessError::Denied) => {
                return self.end_join(tenant, &join, &End::failed("denied")).await;
            }
            Err(error) => return Err(error),
        };
        let mut tx = self.tenant_tx(tenant).await?;
        // Withdrawn or expired meanwhile, it does not leave.
        let sent = sqlx::query("UPDATE midas.domain_joins SET status = 'delivered' WHERE id = $1 AND status IN ('provisioned', 'delivered') AND sealed IS NOT NULL AND sealed_until > clock_timestamp()")
            .bind(join.id).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        if sent == 0 {
            return Ok(());
        }
        self.changed(tenant);
        let apply = Body::DomainApply(Apply {
            run: join.id.as_bytes().to_vec(),
            grant,
            details: Some(join.details()),
            sealed,
        });
        if talk
            .reserved
            .orders
            .send(Order::Send(Box::new(apply)))
            .await
            .is_err()
        {
            return Ok(());
        }
        match tokio::time::timeout(WORK, talk.messages.recv()).await {
            Ok(Some(Body::DomainApplied(applied))) => {
                self.settle_join(tenant, &join, &applied).await
            }
            // The device wrote it down; it is asked again.
            _ => Ok(()),
        }
    }

    async fn settle_join(&self, tenant: Uuid, join: &Join, applied: &Applied) -> Result<()> {
        let end = match applied.outcome() {
            Answer::Done => End {
                status: "applied",
                reason: None,
                error: None,
            },
            Answer::Failed => End {
                error: Some(applied.error),
                ..End::failed("device")
            },
            Answer::Refused => End::failed("refused"),
            Answer::Unreadable => End::failed("unreadable"),
            // Windows may have taken it. Only a restart shows that, so nothing new begins before.
            Answer::Interrupted | Answer::Unspecified => End {
                status: "uncertain",
                reason: Some("interrupted"),
                error: None,
            },
        };
        self.end_join(tenant, join, &end).await
    }

    async fn end_join(&self, tenant: Uuid, join: &Join, end: &End) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        finish(&mut tx, tenant, join, end, Actor::operator(join.operator)).await?;
        tx.commit().await?;
        self.changed(tenant);
        Ok(())
    }

    /// Drops packages that waited too long, closes what a restart of this server cut, and hands
    /// over what waits.
    pub(crate) async fn domain_round(self: &Arc<Self>, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let open: Vec<Join> = sqlx::query_as(joins!(
            "WHERE status IN ('requested', 'provisioning', 'provisioned', 'delivered') ORDER BY created_at, id"
        ))
        .fetch_all(&mut *tx)
        .await?;
        let mut waiting = Vec::new();
        for join in open {
            if self.script_live.contains(join.id) {
                continue;
            }
            let end = match join.status.as_str() {
                "requested" => End::failed("server"),
                "provisioning" => End::failed("unknown"),
                "provisioned" => {
                    let late: bool = sqlx::query_scalar("SELECT sealed_until <= clock_timestamp() FROM midas.domain_joins WHERE id = $1")
                        .bind(join.id).fetch_one(&mut *tx).await?;
                    if !late {
                        waiting.push(join.id);
                        continue;
                    }
                    End {
                        status: "expired",
                        reason: None,
                        error: None,
                    }
                }
                _ => {
                    // The device may have taken it: only the package goes, the question stays.
                    sqlx::query("UPDATE midas.domain_joins SET sealed = NULL WHERE id = $1 AND sealed_until <= clock_timestamp()")
                        .bind(join.id).execute(&mut *tx).await?;
                    waiting.push(join.id);
                    continue;
                }
            };
            finish(&mut tx, tenant, &join, &end, Actor::operator(join.operator)).await?;
        }
        let asking: Vec<Join> = sqlx::query_as(joins!(
            "WHERE status IN ('applied', 'uncertain') AND (asked_at IS NULL OR asked_at <= clock_timestamp() - make_interval(secs => $1)) ORDER BY created_at, id"
        ))
        .bind(ASK_SECONDS)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        for id in waiting {
            let _ = self.script_live.add(id);
            let enrollment = self.clone();
            tokio::spawn(async move {
                if let Err(error) = enrollment.deliver_package(tenant, id).await {
                    tracing::error!(join = %id, ?error, "domain package not delivered");
                }
                enrollment.script_live.remove(id);
            });
        }
        for join in asking {
            if self.script_live.contains(join.id) {
                continue;
            }
            let _ = self.script_live.add(join.id);
            let enrollment = self.clone();
            tokio::spawn(async move {
                if let Err(error) = enrollment.verify_join(tenant, &join).await {
                    tracing::error!(join = %join.id, ?error, "domain membership not verified");
                }
                enrollment.script_live.remove(join.id);
            });
        }
        Ok(())
    }

    /// Asks the device what it is a member of. Its answer counts only when it has started anew
    /// since it took the package; asking changes nothing on it.
    async fn verify_join(&self, tenant: Uuid, join: &Join) -> Result<()> {
        let agent = AgentIdentity {
            tenant,
            device: join.device,
        };
        let question = |run| {
            Body::DomainVerify(Verify {
                run,
                domain: join.domain.clone(),
            })
        };
        let answer = self
            .ask_agent(agent, |offers| offers.domain_check, question)
            .await;
        let Ok(Body::DomainVerified(verified)) = answer else {
            // Away or busy: the next round asks again.
            return Ok(());
        };
        let mut tx = self.tenant_tx(tenant).await?;
        let row: Option<(i64, Option<i64>)> = sqlx::query_as("UPDATE midas.domain_joins SET asked_at = clock_timestamp() WHERE id = $1 AND status IN ('applied', 'uncertain') RETURNING extract(epoch FROM clock_timestamp() - applied_at)::bigint, extract(epoch FROM clock_timestamp() - returned_at)::bigint")
            .bind(join.id).fetch_optional(&mut *tx).await?;
        let Some((applied, returned)) = row else {
            return Ok(());
        };
        let uptime = verified
            .uptime_seconds
            .and_then(|seconds| i64::try_from(seconds).ok());
        if uptime.is_none_or(|uptime| uptime + MARGIN >= applied) {
            tx.commit().await?;
            return Ok(());
        }
        let found = judge(&verified, &join.domain, &join.name);
        let end = match found {
            Found::Joined => End {
                status: "joined",
                reason: None,
                error: None,
            },
            Found::Not(reason) => End::failed(reason),
            Found::Untrusted(error) if returned.is_some_and(|past| past >= TRUST_SECONDS) => End {
                error: Some(error),
                ..End::failed("trust")
            },
            Found::Untrusted(error) => {
                sqlx::query("UPDATE midas.domain_joins SET returned_at = coalesce(returned_at, clock_timestamp()), reason = 'trust', error = $2 WHERE id = $1")
                    .bind(join.id).bind(i64::from(error)).execute(&mut *tx).await?;
                tx.commit().await?;
                self.changed(tenant);
                return Ok(());
            }
        };
        sqlx::query("UPDATE midas.domain_joins SET returned_at = coalesce(returned_at, clock_timestamp()) WHERE id = $1")
            .bind(join.id).execute(&mut *tx).await?;
        let seen = join
            .event(
                tenant,
                Action::DomainJoinVerify,
                Outcome::Success,
                end.reason.unwrap_or(end.status),
            )
            .detail("member_of", short(&verified.domain))
            .detail("host_name", short(&verified.host_name))
            .detail("trusted", verified.trusted);
        audit::append_tenant(&mut tx, &seen).await?;
        finish(&mut tx, tenant, join, &end, Actor::operator(join.operator)).await?;
        tx.commit().await?;
        self.changed(tenant);
        if end.status == "joined" {
            // Its own identity in the directory ties it to the computer discovery finds.
            self.signal(join.device, |signal| signal.checks += 1);
        }
        Ok(())
    }
}

/// What an answer after the restart means.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Joined,
    /// Settled, and not as it was meant.
    Not(&'static str),
    /// A member the domain does not accept yet, or a state Windows could not tell.
    Untrusted(u32),
}

fn judge(verified: &Verified, domain: &str, name: &str) -> Found {
    match verified.membership() {
        Membership::Workgroup => Found::Not("not_member"),
        Membership::Unknown => Found::Untrusted(verified.trust_error),
        Membership::Domain if !verified.domain.eq_ignore_ascii_case(domain) => {
            Found::Not("other_domain")
        }
        Membership::Domain if !verified.host_name.eq_ignore_ascii_case(name) => {
            Found::Not("other_name")
        }
        Membership::Domain if verified.trusted => Found::Joined,
        Membership::Domain => Found::Untrusted(verified.trust_error),
    }
}

/// What an agent wrote, short enough for the audit.
fn short(text: &str) -> String {
    text.chars().filter(|c| *c != '\0').take(256).collect()
}

/// Ends a join once, drops its package and writes the end down.
async fn finish(
    tx: &mut sqlx::PgConnection,
    tenant: Uuid,
    join: &Join,
    end: &End,
    actor: Actor,
) -> Result<()> {
    // What waits for a restart is not over yet.
    let ended = sqlx::query("UPDATE midas.domain_joins SET status = $2, reason = $3, error = $4, sealed = NULL, recipient = NULL, applied_at = CASE WHEN $2 IN ('applied', 'uncertain') THEN clock_timestamp() ELSE applied_at END, finished_at = CASE WHEN $2 NOT IN ('applied', 'uncertain') THEN clock_timestamp() END WHERE id = $1 AND status IN ('requested', 'provisioning', 'provisioned', 'delivered', 'applied', 'uncertain')")
        .bind(join.id).bind(end.status).bind(end.reason).bind(end.error.map(i64::from))
        .execute(&mut *tx).await?.rows_affected();
    if ended == 0 {
        return Ok(());
    }
    let outcome = match end.status {
        "applied" | "joined" | "cancelled" => Outcome::Success,
        _ => Outcome::Failure,
    };
    let mut event = join.event(tenant, Action::DomainJoinEnd, outcome, end.status);
    event.actor = actor;
    if let Some(reason) = end.reason {
        event = event.detail("reason", reason);
    }
    if let Some(error) = end.error {
        event = event.detail("error", error);
    }
    audit::append_tenant(tx, &event).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_accepted_member_of_the_right_name_has_joined() {
        let member = || Verified {
            membership: Membership::Domain as i32,
            domain: "Corp.Example".into(),
            host_name: "pc-01".into(),
            trusted: true,
            ..Default::default()
        };
        type Case = (fn(&mut Verified), Found);
        let cases: [Case; 6] = [
            (|_| {}, Found::Joined),
            (
                |v| v.membership = Membership::Workgroup as i32,
                Found::Not("not_member"),
            ),
            (
                |v| v.domain = "other.example".into(),
                Found::Not("other_domain"),
            ),
            (|v| v.host_name = "OLD".into(), Found::Not("other_name")),
            (
                |v| {
                    v.trusted = false;
                    v.trust_error = 1311;
                },
                Found::Untrusted(1311),
            ),
            (|v| v.membership = 0, Found::Untrusted(0)),
        ];
        for (change, expected) in cases {
            let mut verified = member();
            change(&mut verified);
            assert_eq!(judge(&verified, "corp.example", "PC-01"), expected);
        }
    }
}
