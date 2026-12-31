use axum::{
    Extension, Router,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use midas_protocol::{
    Body, CONNECT_PATH, Hello, MAX_AGENT_VERSION_BYTES, MAX_CAPABILITIES, MAX_CAPABILITY_BYTES,
    MAX_MESSAGE_BYTES, MAX_PLATFORM_BYTES, Pong, Reject, RejectReason, VersionRange, Welcome,
    patches::PACKAGE_PATH,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

use crate::{
    enrollment::{Admission, AgentIdentity, Enrollment, Signal},
    transport::PeerCertificate,
};

#[derive(Clone)]
pub struct AgentProtocol {
    pub supported: VersionRange,
    pub keepalive: Duration,
    pub handshake_timeout: Duration,
    /// Device identities for the operational channel. Without them any certificate the
    /// TLS layer accepted may connect, which only protocol tests use; the server binary
    /// always sets them.
    pub identities: Option<Arc<Enrollment>>,
}

impl Default for AgentProtocol {
    fn default() -> Self {
        Self {
            supported: midas_protocol::SUPPORTED,
            keepalive: Duration::from_secs(30),
            handshake_timeout: Duration::from_secs(10),
            identities: None,
        }
    }
}

impl AgentProtocol {
    /// Silence after which the server drops a session; three missed keepalives.
    fn idle_limit(&self) -> Duration {
        self.keepalive.saturating_mul(3)
    }
}

pub fn router(protocol: AgentProtocol) -> Router {
    Router::new()
        .route(CONNECT_PATH, get(connect))
        .route(&format!("{PACKAGE_PATH}{{digest}}"), get(package))
        .with_state(Arc::new(protocol))
}

async fn connect(
    State(protocol): State<Arc<AgentProtocol>>,
    peer: Option<Extension<PeerCertificate>>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return (
            StatusCode::UPGRADE_REQUIRED,
            [(header::UPGRADE, "websocket")],
        )
            .into_response();
    };
    let admission = match &protocol.identities {
        None => None,
        Some(identities) => {
            let certificate = peer.map(|Extension(peer)| peer.0);
            match identities
                .admit(certificate.as_deref().unwrap_or_default())
                .await
            {
                Some(admission) => Some(admission),
                None => {
                    tracing::warn!("agent certificate is not an active device credential");
                    return StatusCode::FORBIDDEN.into_response();
                }
            }
        }
    };
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| serve(socket, protocol, admission))
}

async fn serve(
    mut socket: WebSocket,
    protocol: Arc<AgentProtocol>,
    mut admission: Option<Admission>,
) {
    let hello = match timeout(protocol.handshake_timeout, receive(&mut socket)).await {
        Ok(Ok(Body::Hello(hello))) => hello,
        _ => {
            tracing::warn!("agent handshake failed: no valid hello");
            refuse(&mut socket, RejectReason::InvalidHello, &protocol).await;
            return;
        }
    };
    let Some(peer) = valid_range(&hello) else {
        tracing::warn!("agent handshake failed: invalid hello");
        refuse(&mut socket, RejectReason::InvalidHello, &protocol).await;
        return;
    };
    let Some(version) = protocol.supported.negotiate(peer) else {
        tracing::warn!(
            agent_min = peer.min,
            agent_max = peer.max,
            server_min = protocol.supported.min,
            server_max = protocol.supported.max,
            "agent protocol versions unsupported"
        );
        refuse(&mut socket, RejectReason::UnsupportedVersion, &protocol).await;
        return;
    };
    let mut remote_grants = match (&protocol.identities, &admission) {
        (Some(identities), Some(admission))
            if hello
                .capabilities
                .iter()
                .any(|c| c == midas_protocol::remote::CAPABILITY) =>
        {
            match identities.remote_grants.register(admission) {
                Ok(registration) => Some(registration),
                Err(_) => return,
            }
        }
        _ => None,
    };
    let offers = crate::script_runs::Offers::from(&hello.capabilities);
    let mut scripts = match (&protocol.identities, &admission) {
        (Some(identities), Some(admission)) if offers.any() => {
            match identities.script_agents.register(admission, offers) {
                Ok(registration) => Some(registration),
                Err(_) => return,
            }
        }
        _ => None,
    };
    let welcome = Body::Welcome(Welcome {
        version,
        keepalive_seconds: u32::try_from(protocol.keepalive.as_secs()).unwrap_or(u32::MAX),
        server_version: env!("CARGO_PKG_VERSION").into(),
        connection_id: admission
            .as_ref()
            .map(|a| a.connection_id().as_bytes().to_vec())
            .unwrap_or_default(),
        remote: remote_grants
            .as_ref()
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        patches: scripts
            .as_ref()
            .filter(|_| offers.patches)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        restarts: scripts
            .as_ref()
            .filter(|_| offers.restarts)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        tools: scripts
            .as_ref()
            .filter(|_| offers.tools)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        domain: scripts
            .as_ref()
            .filter(|_| offers.domain_check || offers.domain_provision)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        terminal: scripts
            .as_ref()
            .filter(|_| offers.terminal)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
        scripts: scripts
            .as_ref()
            .filter(|_| offers.scripts)
            .zip(admission.as_ref())
            .map(|(registration, admission)| registration.context(admission)),
    });
    if send(&mut socket, welcome, protocol.keepalive)
        .await
        .is_err()
    {
        return;
    }
    let started = Instant::now();
    let identity = admission.as_ref().map(|admitted| admitted.identity);
    tracing::info!(
        version,
        agent_version = %hello.agent_version,
        platform = %hello.platform,
        tenant = ?identity.map(|i| i.tenant),
        device = ?identity.map(|i| i.device),
        "agent session started"
    );
    let mut assigned = None;
    let mut policy = None;
    let mut packages = None;
    let packaged = identity.filter(|_| {
        hello
            .capabilities
            .iter()
            .any(|c| c == midas_protocol::patches::PACKAGES_CAPABILITY)
    });
    let mut refreshed = admission
        .as_ref()
        .map_or(0, |admitted| admitted.signal.borrow().checks);
    let reconnect = admission
        .as_ref()
        .map_or(0, |admitted| admitted.signal.borrow().reconnect);
    seen(&protocol, identity).await;
    if let (Some(identities), Some(identity)) = (&protocol.identities, identity)
        && identities
            .record_capabilities(identity, &hello.capabilities)
            .await
            .is_err()
    {
        tracing::error!("device capabilities could not be recorded");
    }
    if let (Some(identities), Some(identity)) = (&protocol.identities, identity)
        && let Err(error) = identities
            .agent_introduced(identity, &hello.agent_version, &hello.package)
            .await
    {
        tracing::error!(?error, "the agent's version could not be recorded");
    }
    if let (Some(identities), Some(identity), Some(uptime)) =
        (&protocol.identities, identity, hello.uptime_seconds)
    {
        if let Err(error) = identities.restart_returned(identity, uptime).await {
            tracing::error!(?error, "return after a restart could not be recorded");
        }
        if let Err(error) = identities.patches_restarted(identity, uptime).await {
            tracing::error!(?error, "updates could not follow a restart");
        }
    }
    let mut patches = crate::patches::Inbox::default();
    let mut arriving: Option<crate::recordings::Arrival> = None;
    if !assign(&mut socket, &protocol, identity, &mut assigned).await
        || !send_policy(&mut socket, &protocol, identity, &mut policy).await
        || !send_packages(&mut socket, &protocol, packaged, &mut packages).await
    {
        return;
    }
    let mut session_queries = match (&protocol.identities, &admission) {
        (Some(identities), Some(admission))
            if hello
                .capabilities
                .iter()
                .any(|c| c == midas_protocol::sessions::CAPABILITY) =>
        {
            Some(identities.remote_sessions.register(admission))
        }
        _ => None,
    };
    let mut session_pending: Option<crate::remote_sessions::Pending> = None;
    let ending = loop {
        let next = tokio::select! {
            next = timeout(protocol.idle_limit(), receive(&mut socket)) => next,
            Some(event) = crate::remote_grants::next(&mut remote_grants) => {
                if let (Some(registration), Some(admission)) = (&mut remote_grants, &admission) {
                    let message = match event {
                        crate::remote_grants::Event::Command(command) => registration.command(command, admission),
                        crate::remote_grants::Event::Cancel => registration.cancel(),
                    };
                    if let Some(message) = message
                        && send(&mut socket, message, protocol.handshake_timeout).await.is_err()
                    { break "closed"; }
                }
                continue;
            }
            Some(order) = crate::script_runs::next(&mut scripts) => {
                if let Some(message) = scripts.as_mut().and_then(|scripts| scripts.order(order))
                    && send(&mut socket, message, protocol.handshake_timeout).await.is_err()
                { break "closed"; }
                continue;
            }
            Some(request) = crate::remote_sessions::next(&mut session_queries), if session_pending.is_none() => {
                if let Some(admission) = &admission
                    && let Some((pending, message)) = crate::remote_sessions::Pending::start(request, admission)
                {
                    session_pending = Some(pending);
                    if send(&mut socket, Body::SessionRequest(message), protocol.keepalive).await.is_err() { break "closed"; }
                }
                continue;
            }
            () = crate::remote_sessions::expired(&session_pending) => {
                if let Some(pending) = session_pending.take() { pending.expire(); }
                continue;
            }
            signal = changed(&mut admission) => {
                if signal.revoked {
                    drop(remote_grants.take());
                    drop(scripts.take());
                    let _ = timeout(protocol.handshake_timeout, socket.send(Message::Close(None))).await;
                    break "revoked";
                }
                if signal.reconnect != reconnect {
                    drop(remote_grants.take());
                    drop(scripts.take());
                    let _ = timeout(protocol.handshake_timeout, socket.send(Message::Close(None))).await;
                    break "halted";
                }
                if !assign(&mut socket, &protocol, identity, &mut assigned).await
                    || !send_policy(&mut socket, &protocol, identity, &mut policy).await
                    || !send_packages(&mut socket, &protocol, packaged, &mut packages).await
                {
                    break "closed";
                }
                if signal.checks != refreshed {
                    refreshed = signal.checks;
                    let request = Body::RefreshRequest(midas_protocol::RefreshRequest {});
                    if send(&mut socket, request, protocol.keepalive).await.is_err() {
                        break "closed";
                    }
                }
                continue;
            }
        };
        match next {
            Err(_) => break "idle",
            Ok(Err(())) => break "closed",
            Ok(Ok(Body::RemoteChallenge(message))) => {
                if let (Some(registration), Some(admission)) = (&mut remote_grants, &admission) {
                    registration.challenge(message, admission);
                }
            }
            Ok(Ok(Body::RemoteAck(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.acknowledged(message);
                }
            }
            Ok(Ok(Body::RemoteRenewed(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.renewed(message);
                }
            }
            Ok(Ok(Body::RemoteEnded(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.ended(message);
                }
            }
            Ok(Ok(Body::RemoteTransfer(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.transfer(message);
                }
            }
            Ok(Ok(Body::RemoteChat(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.chat(message);
                }
            }
            Ok(Ok(Body::MediaAnswer(message))) => {
                if let Some(registration) = &mut remote_grants {
                    registration.media_answer(message);
                }
            }
            Ok(Ok(
                message @ (Body::ScriptChallenge(_)
                | Body::ScriptStarted(_)
                | Body::ScriptOutput(_)
                | Body::ScriptEnded(_)
                | Body::ScriptState(_)
                | Body::RestartChallenge(_)
                | Body::RestartProgress(_)
                | Body::PatchChallenge(_)
                | Body::PatchProgress(_)
                | Body::DomainChecked(_)
                | Body::DomainUnitsFound(_)
                | Body::DomainReady(_)
                | Body::DomainProvisioned(_)
                | Body::DomainApplied(_)
                | Body::DomainVerified(_)),
            )) => {
                if let Some(scripts) = &mut scripts {
                    scripts.receive(message);
                }
            }
            Ok(Ok(
                message @ (Body::TerminalChallenge(_)
                | Body::TerminalOpened(_)
                | Body::TerminalOutput(_)
                | Body::TerminalEnded(_)),
            )) => {
                if let Some(scripts) = &mut scripts {
                    scripts.receive_terminal(message);
                }
            }
            Ok(Ok(message @ (Body::RecordingOffer(_) | Body::RecordingPiece(_)))) => {
                let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
                    continue;
                };
                let result = match (message, arriving.take()) {
                    (Body::RecordingOffer(offer), _) => {
                        identities.recording_offered(identity, offer).await
                    }
                    (Body::RecordingPiece(piece), Some(arrival)) => {
                        identities.recording_piece(identity, arrival, piece).await
                    }
                    _ => continue,
                };
                match result {
                    Ok((arrival, answer)) => {
                        arriving = arrival;
                        if let Some(answer) = answer
                            && send(&mut socket, answer, protocol.keepalive).await.is_err()
                        {
                            break "closed";
                        }
                    }
                    // It stays on the device and is offered again by the next connection.
                    Err(error) => tracing::error!(?error, "a recording could not be taken over"),
                }
                continue;
            }
            Ok(Ok(Body::AgentReport(report))) if offers.update => {
                if let (Some(identities), Some(identity)) = (&protocol.identities, identity)
                    && let Err(error) = identities.agent_reported(identity, &report).await
                {
                    tracing::error!(?error, "the agent's report could not be recorded");
                }
                continue;
            }
            Ok(Ok(Body::PatchReport(report))) if offers.patches => {
                if let (Some(identities), Some(identity)) = (&protocol.identities, identity)
                    && let Some(search) = patches.add(report)
                    && let Err(error) = identities.apply_patches(identity, search).await
                {
                    tracing::error!(?error, "missing updates could not be stored");
                }
            }
            Ok(Ok(Body::SessionReport(report))) => {
                if let Some(admission) = &admission
                    && session_pending
                        .as_ref()
                        .is_some_and(|pending| pending.matches(&report, admission))
                    && let Some(pending) = session_pending.take()
                {
                    pending.finish(report, admission);
                }
            }
            Ok(Ok(Body::Ping(ping))) => {
                seen(&protocol, identity).await;
                if send(
                    &mut socket,
                    Body::Pong(Pong { nonce: ping.nonce }),
                    protocol.keepalive,
                )
                .await
                .is_err()
                {
                    break "closed";
                }
            }
            Ok(Ok(Body::InventoryUpdate(update))) => {
                let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
                    continue;
                };
                let Ok(applied) = identities.apply_inventory(identity, &update).await else {
                    tracing::error!("inventory could not be stored; closing the session");
                    break "store";
                };
                let ack = Body::InventoryAck(midas_protocol::InventoryAck {
                    sequence: update.sequence,
                    applied,
                });
                if send(&mut socket, ack, protocol.keepalive).await.is_err() {
                    break "closed";
                }
            }
            Ok(Ok(Body::HealthReport(report))) => {
                let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
                    continue;
                };
                if identities.apply_health(identity, &report).await.is_err() {
                    tracing::error!("health report could not be stored; closing the session");
                    break "store";
                }
                let ack = Body::HealthAck(midas_protocol::HealthAck {
                    sequence: report.sequence,
                });
                if send(&mut socket, ack, protocol.keepalive).await.is_err() {
                    break "closed";
                }
            }
            Ok(Ok(Body::MetricsBatch(batch))) => {
                let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
                    continue;
                };
                // Without an acknowledgement the agent keeps the samples and resends them.
                if identities.ingest(identity, &batch).await.is_err() {
                    tracing::error!("metrics could not be stored; closing the session");
                    break "store";
                }
                let ack = Body::MetricsAck(midas_protocol::MetricsAck {
                    sequence: batch.sequence,
                });
                if send(&mut socket, ack, protocol.keepalive).await.is_err() {
                    break "closed";
                }
            }
            Ok(Ok(Body::DirectoryChunk(chunk))) => {
                let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
                    continue;
                };
                if identities.store_directory(identity, &chunk).await.is_err() {
                    tracing::error!("directory entries could not be stored; closing the session");
                    break "store";
                }
            }
            Ok(Ok(Body::DirectoryReport(report))) => {
                if let (Some(identities), Some(identity)) = (&protocol.identities, identity) {
                    identities.record(identity, &report).await;
                }
            }
            Ok(Ok(_)) => {}
        }
    };
    tracing::info!(
        ending,
        duration_s = started.elapsed().as_secs(),
        "agent session ended"
    );
}

async fn seen(protocol: &AgentProtocol, identity: Option<AgentIdentity>) {
    if let (Some(identities), Some(identity)) = (&protocol.identities, identity)
        && identities.seen(identity).await.is_err()
    {
        tracing::error!("device presence could not be recorded");
    }
}

async fn changed(admission: &mut Option<Admission>) -> Signal {
    match admission {
        Some(admitted) => match admitted.signal.changed().await {
            Ok(()) => *admitted.signal.borrow_and_update(),
            Err(_) => Signal {
                revoked: true,
                ..Signal::default()
            },
        },
        None => std::future::pending().await,
    }
}

/// Sends the directory assignment when the device is its tenant's connector and it changed.
async fn assign(
    socket: &mut WebSocket,
    protocol: &AgentProtocol,
    identity: Option<AgentIdentity>,
    assigned: &mut Option<u64>,
) -> bool {
    let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
        return true;
    };
    let Some(assignment) = identities.assignment(identity).await else {
        return true;
    };
    if *assigned == Some(assignment.revision) {
        return true;
    }
    *assigned = Some(assignment.revision);
    send(
        socket,
        Body::DirectoryAssignment(assignment),
        protocol.keepalive,
    )
    .await
    .is_ok()
}

/// Sends the device's effective policy when it differs from what this session last sent.
async fn send_policy(
    socket: &mut WebSocket,
    protocol: &AgentProtocol,
    identity: Option<AgentIdentity>,
    sent: &mut Option<midas_protocol::PolicyAssignment>,
) -> bool {
    let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
        return true;
    };
    let Some(assignment) = identities.policy_assignment(identity).await else {
        return true;
    };
    if sent.as_ref() == Some(&assignment) {
        return true;
    }
    *sent = Some(assignment.clone());
    send(
        socket,
        Body::PolicyAssignment(assignment),
        protocol.keepalive,
    )
    .await
    .is_ok()
}

/// The packages approved for this device; sent on connecting and whenever they change.
async fn send_packages(
    socket: &mut WebSocket,
    protocol: &AgentProtocol,
    identity: Option<AgentIdentity>,
    sent: &mut Option<Vec<Body>>,
) -> bool {
    let (Some(identities), Some(identity)) = (&protocol.identities, identity) else {
        return true;
    };
    let assignment = match identities.package_assignment(identity).await {
        Ok(assignment) => assignment,
        Err(error) => {
            tracing::error!(?error, "assigned packages could not be read");
            return true;
        }
    };
    if sent.as_ref() == Some(&assignment) {
        return true;
    }
    *sent = Some(assignment.clone());
    for part in assignment {
        if send(socket, part, protocol.keepalive).await.is_err() {
            return false;
        }
    }
    true
}

/// A package file for the device whose certificate opened this connection.
async fn package(
    State(protocol): State<Arc<AgentProtocol>>,
    peer: Option<Extension<PeerCertificate>>,
    Path(digest): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (Some(identities), Some(Extension(peer))) = (&protocol.identities, peer) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Ok(Some(identity)) = identities.identify(&peer.0).await else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let digest: Option<Vec<u8>> = (digest.len() == 64)
        .then(|| {
            (0..64)
                .step_by(2)
                .map(|at| u8::from_str_radix(digest.get(at..at + 2)?, 16).ok())
                .collect()
        })
        .flatten();
    let Some(digest) = digest else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Only an open range is supported: the rest of a file whose beginning already arrived.
    let start = match headers.get(header::RANGE) {
        None => Some(0),
        Some(range) => range.to_str().ok().and_then(|range| {
            range
                .strip_prefix("bytes=")?
                .strip_suffix('-')?
                .parse()
                .ok()
        }),
    };
    let Some(start) = start else {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    };
    match identities.open_package(identity, &digest, start).await {
        Ok((file, size)) => {
            let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(
                file,
                64 * 1024,
            ));
            let status = if start == 0 {
                StatusCode::OK
            } else {
                StatusCode::PARTIAL_CONTENT
            };
            let mut response = (
                status,
                [(header::CONTENT_LENGTH, (size - start).to_string())],
                body,
            )
                .into_response();
            if start > 0
                && let Ok(range) = format!("bytes {start}-{}/{size}", size - 1).parse()
            {
                response.headers_mut().insert(header::CONTENT_RANGE, range);
            }
            response
        }
        Err(crate::authorization::AccessError::InvalidInput) => {
            StatusCode::RANGE_NOT_SATISFIABLE.into_response()
        }
        Err(crate::authorization::AccessError::Unavailable) => {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn valid_capability(name: &str) -> bool {
    (1..=MAX_CAPABILITY_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
}

fn valid_range(hello: &Hello) -> Option<VersionRange> {
    // They end up in the log, where a line break would forge an entry.
    let plain = |text: &str| text.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
    ([&hello.agent_version, &hello.package, &hello.platform]
        .into_iter()
        .all(|text| plain(text))
        && hello.agent_version.len() <= MAX_AGENT_VERSION_BYTES
        && hello.package.len() <= MAX_PLATFORM_BYTES
        && hello.platform.len() <= MAX_PLATFORM_BYTES
        && hello.capabilities.len() <= MAX_CAPABILITIES
        && hello.capabilities.iter().all(|name| valid_capability(name)))
    .then(|| VersionRange::new(hello.min_version, hello.max_version))
    .flatten()
}

async fn refuse(socket: &mut WebSocket, reason: RejectReason, protocol: &AgentProtocol) {
    let reject = Body::Reject(Reject {
        reason: reason as i32,
        min_version: protocol.supported.min,
        max_version: protocol.supported.max,
    });
    if send(socket, reject, protocol.handshake_timeout)
        .await
        .is_ok()
    {
        let _ = timeout(
            protocol.handshake_timeout,
            socket.send(Message::Close(None)),
        )
        .await;
    }
}

/// Bounded so an agent that stops reading cannot hold the session task.
async fn send(socket: &mut WebSocket, body: Body, limit: Duration) -> Result<(), ()> {
    let message = Message::Binary(midas_protocol::encode(body).into());
    match timeout(limit, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// Next known message; unknown message types from newer agents are skipped.
async fn receive(socket: &mut WebSocket) -> Result<Body, ()> {
    loop {
        match socket.recv().await {
            Some(Ok(Message::Binary(bytes))) => match midas_protocol::decode(&bytes) {
                Ok(Some(body)) => return Ok(body),
                Ok(None) => {}
                Err(_) => return Err(()),
            },
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Err(()),
            Some(Ok(_)) => {}
        }
    }
}
