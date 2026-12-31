//! Support without an installed agent. A program somebody downloads asks for a short code; an
//! operator who is told it takes the program in as a device of one customer, for this once. From
//! there on everything is as with any device: the grant, the user's consent and the audit log.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::StatusCode,
    response::Response,
};
use midas_protocol::enrollment::{Issued, MAX_NAME_CHARS, PollAnswer};
use midas_protocol::quick::{
    Agents, END_PATH, Finish, POLL_PATH, PROGRAM_PATH, START_PATH, Start, Started, file_name,
};
use rustls::pki_types::{CertificateSigningRequestDer, pem::PemObject};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, may},
    database::driver as sqlx,
    enrollment::{
        Enrollment, Refusal, answered, constant_time_eq, digest, refused, secret, verify_csr,
        well_formed,
    },
};

const CODE_MINUTES: i32 = 10;
/// Codes waiting at once: from one network, and altogether, so that guessing stays hopeless.
const FROM_NETWORK: i64 = 10;
const ALTOGETHER: i64 = 500;
/// The longest help; the certificate ends with it.
const HOURS: i64 = 8;
/// A program that was closed without a word, or never came.
const SILENCE_SECONDS: i32 = 120;

pub struct Quick {
    pub agents: Agents,
    pub program: Option<std::path::PathBuf>,
    pub origin: webauthn_rs::prelude::Url,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct Claimed {
    pub device: Uuid,
    pub name: String,
}

/// Nine digits, as the user reads them out: `123 456 789`.
fn code() -> Result<String, AccessError> {
    // The part of the numbers that would favour some codes is thrown away.
    const FAIR: u32 = u32::MAX - u32::MAX % 1_000_000_000;
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).map_err(|_| AccessError::Unavailable)?;
        let number = u32::from_le_bytes(bytes);
        if number < FAIR {
            return Ok(format!("{:09}", number % 1_000_000_000));
        }
    }
}

fn typed(code: &str) -> Option<String> {
    let digits: String = code.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    (digits.len() == 9 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

impl Enrollment {
    /// Lets people without an agent ask for support; later calls are ignored.
    pub fn set_quick(&self, quick: Quick) {
        let _ = self.quick.set(quick);
    }

    async fn quick_start(&self, request: &Start, source: SocketAddr) -> Result<Started, Refusal> {
        let agents = self.quick.get().ok_or(Refusal::Unavailable)?.agents.clone();
        let name = request.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(Refusal::Invalid);
        }
        let csr = CertificateSigningRequestDer::from_pem_slice(request.csr.as_bytes())
            .map_err(|_| Refusal::Invalid)?;
        verify_csr(csr.as_ref()).map_err(|_| Refusal::Invalid)?;
        let source = digest(b"quick-source", &crate::limits::network(source.ip()));
        let mut tx = self.pool.begin().await?;
        // One at a time, so that nobody slips past the count.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('midas.quick'))")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM midas.quick_requests WHERE expires_at <= clock_timestamp()")
            .execute(&mut *tx)
            .await?;
        let (all, near): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE source_digest = $1) FROM midas.quick_requests",
        )
        .bind(&source)
        .fetch_one(&mut *tx)
        .await?;
        if all >= ALTOGETHER || near >= FROM_NETWORK {
            return Err(Refusal::Unavailable);
        }
        let id = Uuid::new_v4();
        let own = secret().map_err(|_| Refusal::Unavailable)?;
        let shown = loop {
            let code = code().map_err(|_| Refusal::Unavailable)?;
            let added = sqlx::query("INSERT INTO midas.quick_requests (id, code_digest, digest, source_digest, csr, name, expires_at) VALUES ($1, $2, $3, $4, $5, $6, clock_timestamp() + make_interval(mins => $7)) ON CONFLICT (code_digest) DO NOTHING")
                .bind(id).bind(digest(b"quick-code", &code)).bind(digest(b"enrollment-request", &own))
                .bind(&source).bind(csr.as_ref()).bind(name).bind(CODE_MINUTES)
                .execute(&mut *tx).await?.rows_affected();
            if added == 1 {
                break code;
            }
        };
        tx.commit().await?;
        Ok(Started {
            id,
            secret: own,
            code: shown,
            minutes: CODE_MINUTES as u32,
            agents,
        })
    }

    async fn quick_poll(&self, request: &Finish) -> Result<PollAnswer, Refusal> {
        if !well_formed(&request.secret) {
            return Err(Refusal::Rejected);
        }
        let waiting: Option<Vec<u8>> = sqlx::query_scalar("SELECT digest FROM midas.quick_requests WHERE id = $1 AND expires_at > clock_timestamp()")
            .bind(request.id)
            .fetch_optional(&self.pool)
            .await?;
        match waiting {
            Some(known)
                if constant_time_eq(&known, &digest(b"enrollment-request", &request.secret)) =>
            {
                Ok(PollAnswer::Pending)
            }
            Some(_) => Err(Refusal::Rejected),
            // Once it was taken in, it is an enrolment like any other.
            None => self.poll(request.id, &request.secret).await,
        }
    }

    /// Takes the program with this code in as a device of the customer.
    pub async fn quick_claim(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        claim: &Claim,
    ) -> Result<Claimed, AccessError> {
        let identity = sessions.validate(token, false).await?;
        let code = typed(&claim.code).ok_or(AccessError::InvalidInput)?;
        let mut tx = self.tenant_tx(tenant).await?;
        let found: Option<(Uuid, Vec<u8>, Vec<u8>, String)> = sqlx::query_as("DELETE FROM midas.quick_requests WHERE code_digest = $1 AND expires_at > clock_timestamp() RETURNING id, digest, csr, name")
            .bind(digest(b"quick-code", &code))
            .fetch_optional(&mut *tx)
            .await?;
        let (id, own, csr, name) = found.ok_or(AccessError::Denied)?;
        let device = Uuid::new_v4();
        sqlx::query("INSERT INTO midas.devices (tenant_id, id, name, kind, platform, enrollment, quick, requested_at, decided_at, decided_by) VALUES ($1, $2, $3, 'workstation', 'windows', 'active', true, clock_timestamp(), clock_timestamp(), $4)")
            .bind(tenant).bind(device).bind(&name).bind(identity.operator_id)
            .execute(&mut *tx).await?;
        // Remote rights belong to devices; without them everything above is undone, the code too.
        for permission in [Permission::RemoteView, Permission::RemoteControl] {
            may(&mut tx, tenant, identity.operator_id, device, permission).await?;
        }
        self.halt.check(tenant)?;
        let lifetime = time::Duration::hours(HOURS);
        let certificate = self.authority.issue_for(&csr, tenant, device, lifetime)?;
        self.store(&mut tx, tenant, device, &certificate, lifetime)
            .await?;
        // The program keeps asking with what it knows already, now as any enrolment does.
        sqlx::query("INSERT INTO midas.enrollment_requests (id, digest, tenant_id, device_id, csr, certificate_pem, expires_at) SELECT $1, $2, $3, $4, $5, $6, clock_timestamp() + make_interval(mins => $7)")
            .bind(id).bind(own).bind(tenant).bind(device).bind(&csr)
            .bind(certificate.pem.as_bytes()).bind(CODE_MINUTES)
            .execute(&mut *tx).await?;
        self.decided(&mut tx, Action::QuickClaim, &identity, tenant, device)
            .await?;
        tx.commit().await?;
        self.changed(tenant);
        Ok(Claimed { device, name })
    }

    /// The program says that it is being closed.
    async fn quick_end(&self, request: &Finish) -> Result<(), Refusal> {
        if !well_formed(&request.secret) {
            return Err(Refusal::Rejected);
        }
        let known = digest(b"enrollment-request", &request.secret);
        sqlx::query("DELETE FROM midas.quick_requests WHERE id = $1 AND digest = $2")
            .bind(request.id)
            .bind(&known)
            .execute(&self.pool)
            .await?;
        let taken: Option<(Uuid, Uuid)> = sqlx::query_as("SELECT tenant_id, device_id FROM midas.enrollment_requests WHERE id = $1 AND digest = $2")
            .bind(request.id)
            .bind(&known)
            .fetch_optional(&self.pool)
            .await?;
        if let Some((tenant, device)) = taken {
            self.quick_over(tenant, device, "closed").await?;
        }
        Ok(())
    }

    async fn quick_over(
        &self,
        tenant: Uuid,
        device: Uuid,
        reason: &'static str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.tenant_tx(tenant).await?;
        let ended = sqlx::query("UPDATE midas.devices SET enrollment = 'revoked', online = false, decided_at = clock_timestamp() WHERE id = $1 AND quick AND enrollment = 'active'")
            .bind(device).execute(&mut *tx).await?.rows_affected();
        if ended == 0 {
            return Ok(());
        }
        sqlx::query("UPDATE midas.agent_credentials SET revoked_at = clock_timestamp() WHERE tenant_id = $1 AND device_id = $2 AND revoked_at IS NULL")
            .bind(tenant).bind(device).execute(&mut *tx).await?;
        let mut event =
            Event::new(Action::QuickEnd, Outcome::Success, Actor::SYSTEM).detail("reason", reason);
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        self.signal(device, |signal| signal.revoked = true);
        self.revoked.notify_one();
        self.changed(tenant);
        Ok(())
    }

    /// Ends what nobody ended: a program that is gone, and help that took too long.
    pub async fn quick_sweep(&self) -> Result<u64, sqlx::Error> {
        let mut ended = 0;
        for tenant in self.tenants().await? {
            let mut tx = self.tenant_tx(tenant).await?;
            let over: Vec<(Uuid, bool)> = sqlx::query_as("SELECT id, decided_at < clock_timestamp() - make_interval(hours => $1) FROM midas.devices WHERE quick AND enrollment = 'active' AND (decided_at < clock_timestamp() - make_interval(hours => $1) OR coalesce(last_seen_at, decided_at) < clock_timestamp() - make_interval(secs => $2))")
                .bind(HOURS as i32).bind(f64::from(SILENCE_SECONDS))
                .fetch_all(&mut *tx).await?;
            tx.commit().await?;
            for (device, late) in over {
                self.quick_over(tenant, device, if late { "expired" } else { "gone" })
                    .await?;
                ended += 1;
            }
        }
        Ok(ended)
    }
}

pub fn router(enrollment: Arc<Enrollment>) -> axum::Router {
    use axum::routing::post;
    axum::Router::new()
        .route(START_PATH, post(start))
        .route(POLL_PATH, post(poll))
        .route(END_PATH, post(end))
        .route(PROGRAM_PATH, axum::routing::get(program))
        .layer(axum::extract::DefaultBodyLimit::max(
            midas_protocol::enrollment::MAX_BODY_BYTES,
        ))
        .with_state(enrollment)
}

type Body<T> = Result<Json<T>, axum::extract::rejection::JsonRejection>;

/// The program, named after this server so that it knows where to ask.
async fn program(State(enrollment): State<Arc<Enrollment>>) -> Response {
    use axum::{http::header, response::IntoResponse};
    let quick = enrollment.quick.get();
    let Some((quick, path)) = quick.and_then(|quick| Some((quick, quick.program.as_ref()?))) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (Ok(file), Some(host)) = (tokio::fs::File::open(path).await, quick.origin.host_str())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let name = file_name(host, quick.origin.port().unwrap_or(443));
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file));
    (
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.microsoft.portable-executable".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        body,
    )
        .into_response()
}

async fn start(
    State(enrollment): State<Arc<Enrollment>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Body<Start>,
) -> Response {
    let Ok(Json(request)) = body else {
        return refused(Refusal::Invalid);
    };
    match enrollment.quick_start(&request, peer).await {
        Ok(started) => answered(StatusCode::CREATED, &started),
        Err(refusal) => refused(refusal),
    }
}

async fn poll(State(enrollment): State<Arc<Enrollment>>, body: Body<Finish>) -> Response {
    let Ok(Json(request)) = body else {
        return refused(Refusal::Invalid);
    };
    match enrollment.quick_poll(&request).await {
        Ok(answer @ PollAnswer::Issued(Issued { .. })) => answered(StatusCode::OK, &answer),
        Ok(answer) => answered(StatusCode::ACCEPTED, &answer),
        Err(refusal) => refused(refusal),
    }
}

async fn end(State(enrollment): State<Arc<Enrollment>>, body: Body<Finish>) -> Response {
    let Ok(Json(request)) = body else {
        return refused(Refusal::Invalid);
    };
    match enrollment.quick_end(&request).await {
        Ok(()) => answered(StatusCode::OK, &serde_json::json!({})),
        Err(refusal) => refused(refusal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_as_people_write_it() {
        for text in ["123456789", "123 456 789", " 123-456-789 "] {
            assert_eq!(typed(text).as_deref(), Some("123456789"), "{text}");
        }
        for text in ["", "12345678", "1234567890", "12345678a", "１23456789"] {
            assert_eq!(typed(text), None, "{text}");
        }
        assert!((0..50).all(|_| typed(&code().unwrap()).is_some()));
    }
}
