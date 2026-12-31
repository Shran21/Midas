use crate::backoff::{Backoff, BackoffPolicy};
use futures_util::{SinkExt, StreamExt};
use midas_protocol::{
    Body, CONNECT_PATH, Hello, MAX_MESSAGE_BYTES, Ping, Pong, RejectReason, VersionRange,
};
use rustls::pki_types::ServerName;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, sync::watch, time::timeout};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};

const KEEPALIVE_LIMITS: (u32, u32) = (1, 300);
/// How often the designated connector reads the directory again.
pub const DIRECTORY_EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone)]
pub struct Settings {
    pub sessions: Option<crate::sessions::Probe>,
    pub remote: Option<crate::remote::transport::Backend>,
    /// Present only when the configuration turns scripts on.
    pub scripts: Option<crate::script::Host>,
    /// Present only when the configuration turns restarts on.
    pub restarts: Option<crate::restart::Host>,
    /// Present only when the configuration turns updates on.
    pub patches: Option<crate::patches::Host>,
    /// Present only when the configuration turns the terminal on.
    pub terminal: Option<crate::terminal::Host>,
    /// The same for files, processes and services.
    pub tools: Option<crate::terminal::Host>,
    /// Seconds since the operating system started, where the platform tells.
    pub uptime: Option<fn() -> Option<u64>>,
    pub host: String,
    pub port: u16,
    /// Must carry the agent's client certificate; the server only accepts mTLS.
    pub tls: Arc<rustls::ClientConfig>,
    pub supported: VersionRange,
    pub agent_version: String,
    pub platform: String,
    /// How this agent was installed; empty when it is not known.
    pub package: String,
    /// Present when the agent can replace itself with a release of its publisher.
    pub update: Option<crate::update::Host>,
    pub handshake_timeout: Duration,
    pub backoff: BackoffPolicy,
    /// A session lasting this long resets the backoff.
    pub stable_after: Duration,
    /// Present only on the agent the tenant designated as its directory connector.
    pub directory: Option<crate::directory::Credentials>,
    /// What this agent can tell before a device joins a domain.
    pub domain: crate::domain::Host,
    /// Samples waiting for upload; they stay until the server acknowledges them.
    pub metrics: Option<crate::metrics::Shared>,
    /// Inventory plan waiting for upload, resumed chunk by chunk after reconnecting.
    pub inventory: Option<crate::inventory::Shared>,
    /// Latest health result; every session sends it once and then each newer one.
    pub health: Option<crate::health::Shared>,
    /// Recordings of sessions that wait for the server.
    pub recordings: Option<crate::recordings::Waiting>,
    /// Announced in the handshake so the server knows what this agent can do.
    pub capabilities: Vec<String>,
}

impl Settings {
    pub fn new(host: String, port: u16, tls: Arc<rustls::ClientConfig>, platform: &str) -> Self {
        Self {
            sessions: None,
            remote: None,
            scripts: None,
            restarts: None,
            patches: None,
            terminal: None,
            tools: None,
            uptime: None,
            host,
            port,
            tls,
            supported: midas_protocol::SUPPORTED,
            agent_version: env!("CARGO_PKG_VERSION").into(),
            platform: platform.into(),
            package: String::new(),
            update: None,
            handshake_timeout: Duration::from_secs(10),
            backoff: BackoffPolicy::default(),
            stable_after: Duration::from_secs(60),
            directory: None,
            domain: crate::domain::Host::default(),
            metrics: None,
            inventory: None,
            health: None,
            recordings: None,
            capabilities: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting { attempt: u32 },
    Connected { version: u32, keepalive: Duration },
    Waiting { retry_in: Duration, reason: Reason },
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Unreachable,
    Handshake,
    Incompatible { server: VersionRange },
    Lost,
}

enum Outcome {
    Failed(Reason),
    Ended { connected: Instant },
    Shutdown,
}

/// Keeps one outbound session open until `shutdown` becomes true.
pub async fn run(
    settings: Settings,
    status: watch::Sender<Status>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut backoff = Backoff::new(settings.backoff);
    let mut attempt = 0u32;
    loop {
        attempt = attempt.saturating_add(1);
        status.send_replace(Status::Connecting { attempt });
        let outcome = session(&settings, &status, &mut shutdown).await;
        let (reason, delay) = match outcome {
            Outcome::Shutdown => break,
            Outcome::Ended { connected } => {
                if connected.elapsed() >= settings.stable_after {
                    backoff.reset();
                }
                (Reason::Lost, backoff.next_delay(random()))
            }
            Outcome::Failed(reason @ Reason::Incompatible { .. }) => {
                (reason, backoff.longest_delay(random()))
            }
            Outcome::Failed(reason) => (reason, backoff.next_delay(random())),
        };
        tracing::info!(
            ?reason,
            retry_in_ms = delay.as_millis() as u64,
            "agent connection waiting"
        );
        status.send_replace(Status::Waiting {
            retry_in: delay,
            reason,
        });
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            () = stopped(&mut shutdown) => break,
        }
    }
    status.send_replace(Status::Stopped);
}

async fn session(
    settings: &Settings,
    status: &watch::Sender<Status>,
    shutdown: &mut watch::Receiver<bool>,
) -> Outcome {
    let mut socket = tokio::select! {
        socket = open(settings) => match socket {
            Ok(socket) => socket,
            Err(reason) => return Outcome::Failed(reason),
        },
        () = stopped(shutdown) => return Outcome::Shutdown,
    };
    let mut capabilities: Vec<_> = settings
        .capabilities
        .iter()
        .filter(|name| {
            ![
                midas_protocol::remote::CAPABILITY,
                midas_protocol::remote::AUDIO_CAPABILITY,
                midas_protocol::remote::RECORDING_CAPABILITY,
                midas_protocol::script::CAPABILITY,
                midas_protocol::restart::CAPABILITY,
                midas_protocol::patches::CAPABILITY,
                midas_protocol::patches::PACKAGES_CAPABILITY,
                midas_protocol::terminal::CAPABILITY,
                midas_protocol::tools::CAPABILITY,
                midas_protocol::domain::CHECK_CAPABILITY,
                midas_protocol::domain::UNITS_CAPABILITY,
                midas_protocol::domain::PROVISION_CAPABILITY,
            ]
            .contains(&name.as_str())
        })
        .cloned()
        .collect();
    if let Some(backend) = &settings.remote {
        capabilities.push(midas_protocol::remote::CAPABILITY.into());
        if backend.audio() {
            capabilities.push(midas_protocol::remote::AUDIO_CAPABILITY.into());
        }
        if backend.recording() {
            capabilities.push(midas_protocol::remote::RECORDING_CAPABILITY.into());
        }
    }
    if settings.scripts.is_some() {
        capabilities.push(midas_protocol::script::CAPABILITY.into());
        capabilities.push(midas_protocol::script::STATE_CAPABILITY.into());
    }
    if let Some(host) = &settings.patches {
        capabilities.push(midas_protocol::patches::CAPABILITY.into());
        if host.has_library() {
            capabilities.push(midas_protocol::patches::PACKAGES_CAPABILITY.into());
        }
    }
    if settings.restarts.is_some() {
        capabilities.push(midas_protocol::restart::CAPABILITY.into());
    }
    if settings.terminal.is_some() {
        capabilities.push(midas_protocol::terminal::CAPABILITY.into());
    }
    if settings.tools.is_some() {
        capabilities.push(midas_protocol::tools::CAPABILITY.into());
    }
    if settings.domain.can_apply() {
        capabilities.push(midas_protocol::domain::CHECK_CAPABILITY.into());
    }
    if settings.domain.account.is_some() {
        capabilities.push(midas_protocol::domain::UNITS_CAPABILITY.into());
    }
    if settings.domain.can_provision() {
        capabilities.push(midas_protocol::domain::PROVISION_CAPABILITY.into());
    }
    if settings.update.is_some() {
        capabilities.push(midas_protocol::update::CAPABILITY.into());
    }
    let hello = Body::Hello(Hello {
        min_version: settings.supported.min,
        max_version: settings.supported.max,
        agent_version: settings.agent_version.clone(),
        platform: settings.platform.clone(),
        capabilities,
        uptime_seconds: settings.uptime.and_then(|uptime| uptime()),
        package: settings.package.clone(),
    });
    let handshake = async {
        send(&mut socket, hello, settings.handshake_timeout).await?;
        timeout(settings.handshake_timeout, receive(&mut socket))
            .await
            .map_err(|_| ())?
    };
    let answer = tokio::select! {
        answer = handshake => answer,
        () = stopped(shutdown) => return Outcome::Shutdown,
    };
    let welcome = match answer {
        Ok(Body::Welcome(welcome)) if settings.supported.contains(welcome.version) => welcome,
        Ok(Body::Reject(reject)) if reject.reason == RejectReason::UnsupportedVersion as i32 => {
            let server = VersionRange::new(reject.min_version, reject.max_version)
                .unwrap_or(VersionRange { min: 0, max: 0 });
            tracing::warn!(?server, supported = ?settings.supported, "server refused agent protocol versions");
            return Outcome::Failed(Reason::Incompatible { server });
        }
        _ => return Outcome::Failed(Reason::Handshake),
    };
    let mut remote = match &settings.remote {
        Some(backend) => match crate::remote::transport::Transport::connect(backend, &welcome) {
            Ok(transport) => transport,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.remote.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let mut scripts = match &settings.scripts {
        Some(host) => match host.connect(&welcome) {
            Ok(engine) => engine,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.scripts.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let mut restarts = match &settings.restarts {
        Some(host) => match host.connect(&welcome) {
            Ok(engine) => engine,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.restarts.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let mut patches = match &settings.patches {
        Some(host) => match host.connect(&welcome) {
            Ok(engine) => engine,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.patches.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let mut terminal = match &settings.terminal {
        Some(host) => match host.connect(&welcome) {
            Ok(engine) => engine,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.terminal.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let mut tools = match &settings.tools {
        Some(host) => match host.connect(&welcome) {
            Ok(engine) => engine,
            Err(_) => return Outcome::Failed(Reason::Handshake),
        },
        None if welcome.tools.is_some() => return Outcome::Failed(Reason::Handshake),
        None => None,
    };
    let keepalive = Duration::from_secs(
        welcome
            .keepalive_seconds
            .clamp(KEEPALIVE_LIMITS.0, KEEPALIVE_LIMITS.1)
            .into(),
    );
    let connected = Instant::now();
    tracing::info!(version = welcome.version, server_version = %welcome.server_version, "agent connected");
    status.send_replace(Status::Connected {
        version: welcome.version,
        keepalive,
    });
    let mut tick = tokio::time::interval(keepalive);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick.tick().await;
    let Ok(mut domain) = crate::domain::Asked::new(settings.domain.clone(), &welcome) else {
        return Outcome::Failed(Reason::Handshake);
    };
    let mut update = settings.update.clone().map(crate::update::Engine::new);
    let (films, mut film) = tokio::sync::mpsc::channel(1);
    let mut recordings = settings
        .recordings
        .clone()
        .map(|waiting| crate::recordings::Upload::new(waiting, films));
    let proof = tokio::time::sleep(crate::update::PROOF);
    tokio::pin!(proof);
    let mut proven = update.is_none();
    let mut pending: Option<u64> = None;
    let (session_reports, mut session_results) = tokio::sync::mpsc::channel(1);
    let (reports, mut finished) = tokio::sync::mpsc::channel(1);
    // One directory check at a time; a newer assignment waits for the running one.
    let mut checking = false;
    let mut queued: Option<midas_protocol::DirectoryAssignment> = None;
    // The directory is read again on a schedule while the assignment stays the same.
    let mut current: Option<midas_protocol::DirectoryAssignment> = None;
    let mut rescan = tokio::time::interval_at(
        tokio::time::Instant::now() + DIRECTORY_EVERY,
        DIRECTORY_EVERY,
    );
    rescan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut upload = Upload::default();
    let mut inventory = InventoryUpload::default();
    let mut health = HealthUpload::default();
    if upload
        .offer(&mut socket, settings, keepalive)
        .await
        .is_err()
        || inventory
            .offer(&mut socket, settings, keepalive)
            .await
            .is_err()
        || health
            .offer(&mut socket, settings, keepalive)
            .await
            .is_err()
    {
        return Outcome::Ended { connected };
    }
    loop {
        tokio::select! {
            result = crate::remote::transport::next(&mut remote), if remote.is_some() => {
                let Some(result) = result else { return Outcome::Ended { connected }; };
                if send(&mut socket, result, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            message = next_patch(&mut patches) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            () = &mut proof, if !proven => {
                proven = true;
                if let Some(update) = &update {
                    update.confirm();
                }
            }
            (message, after) = next_update(&mut update) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
                if let Some(update) = &update {
                    update.after(after).await;
                }
            }
            message = next_restart(&mut restarts) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            message = next_terminal(&mut terminal) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            message = next_terminal(&mut tools) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            message = domain.next() => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            message = next_script(&mut scripts) => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            Some(report) = session_results.recv() => {
                if send(&mut socket, Body::SessionReport(report), keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            Some(scan) = finished.recv() => {
                checking = false;
                if let Some(next) = queued.take() {
                    checking = true;
                    directory_check(next, settings.directory.clone(), reports.clone());
                }
                for chunk in scan.chunks() {
                    if send(&mut socket, Body::DirectoryChunk(chunk), keepalive).await.is_err() {
                        return Outcome::Ended { connected };
                    }
                }
                if send(&mut socket, Body::DirectoryReport(scan.report), keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            _ = rescan.tick() => {
                if let Some(assignment) = current.clone() {
                    if checking {
                        queued.get_or_insert(assignment);
                    } else {
                        checking = true;
                        directory_check(assignment, settings.directory.clone(), reports.clone());
                    }
                }
            }
            _ = tick.tick() => {
                if pending.is_some() {
                    tracing::warn!("agent keepalive unanswered");
                    return Outcome::Ended { connected };
                }
                let nonce = random();
                if send(&mut socket, Body::Ping(Ping { nonce }), keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
                pending = Some(nonce);
                if let Some(recordings) = &mut recordings {
                    recordings.tick();
                }
                if upload.offer(&mut socket, settings, keepalive).await.is_err()
                    || inventory.offer(&mut socket, settings, keepalive).await.is_err()
                    || health.offer(&mut socket, settings, keepalive).await.is_err()
                {
                    return Outcome::Ended { connected };
                }
            }
            Some(message) = film.recv() => {
                if send(&mut socket, message, keepalive).await.is_err() {
                    return Outcome::Ended { connected };
                }
            }
            frame = receive(&mut socket) => match frame {
                Ok(Body::RecordingWant(want)) => {
                    if let Some(recordings) = &mut recordings {
                        recordings.wanted(want);
                    }
                }
                Ok(Body::RecordingSettled(settled)) => {
                    if let Some(recordings) = &mut recordings {
                        recordings.settled(&settled);
                    }
                }
                Ok(Body::RemotePrepare(request)) => {
                    if remote.as_mut().is_none_or(|remote| remote.prepare(request).is_err()) {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::RemoteDeliver(delivery)) => {
                    if remote.as_mut().is_none_or(|remote| remote.deliver(delivery).is_err()) {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::RemoteRenew(renewal)) => {
                    if remote.as_mut().is_none_or(|remote| remote.renew(renewal).is_err()) {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::RemoteRevoke(request)) => {
                    if remote.as_mut().is_none_or(|remote| remote.revoke(request).is_err()) {
                        return Outcome::Ended { connected };
                    }
                }
                // A refused offer only ends that media setup; the server times it out.
                Ok(Body::MediaOffer(offer)) => {
                    if let Some(remote) = remote.as_mut()
                        && let Err(error) = remote.media(offer)
                    {
                        tracing::warn!(?error, "media offer refused");
                    }
                }
                // A refused chat message only loses that message.
                Ok(Body::RemoteChat(chat)) => {
                    if let Some(remote) = remote.as_mut()
                        && let Err(error) = remote.chat(chat)
                    {
                        tracing::debug!(?error, "chat message refused");
                    }
                }
                // A message without a matching run is ignored; the server times that run out.
                Ok(
                    message @ (Body::PatchPrepare(_)
                    | Body::PatchDeliver(_)
                    | Body::PatchQuery(_)
                    | Body::PackageAssignment(_)),
                ) => {
                    if let Some(patches) = &mut patches
                        && let Some(answer) = patches.receive(message, Instant::now())
                        && send(&mut socket, answer, keepalive).await.is_err()
                    {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(
                    message @ (Body::RestartPrepare(_)
                    | Body::RestartDeliver(_)
                    | Body::RestartCancel(_)),
                ) => {
                    if let Some(restarts) = &mut restarts
                        && let Some(answer) = restarts.receive(message, Instant::now())
                        && send(&mut socket, answer, keepalive).await.is_err()
                    {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(
                    message @ (Body::ScriptPrepare(_)
                    | Body::ScriptDeliver(_)
                    | Body::ScriptPiece(_)
                    | Body::ScriptCancel(_)
                    | Body::ScriptQuery(_)),
                ) => {
                    if let Some(scripts) = &mut scripts
                        && let Some(answer) = scripts.receive(message, Instant::now())
                        && send(&mut socket, answer, keepalive).await.is_err()
                    {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(
                    message @ (Body::TerminalPrepare(_)
                    | Body::TerminalOpen(_)
                    | Body::TerminalInput(_)
                    | Body::TerminalTaken(_)
                    | Body::TerminalResize(_)
                    | Body::TerminalClose(_)),
                ) => {
                    if let Some(engine) = addressed(&message, &mut terminal, &mut tools)
                        && let Some(answer) = engine.receive(message, Instant::now())
                        && send(&mut socket, answer, keepalive).await.is_err()
                    {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(
                    message @ (Body::DomainCheck(_)
                    | Body::DomainUnits(_)
                    | Body::DomainVerify(_)
                    | Body::DomainPrepare(_)
                    | Body::DomainProvision(_)
                    | Body::DomainApply(_)),
                ) => {
                    if let Some(answer) = domain.receive(message, Instant::now())
                        && send(&mut socket, answer, keepalive).await.is_err()
                    {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::AgentOffer(offer)) => {
                    if let Some(update) = &mut update {
                        update.offered(offer);
                    }
                }
                Ok(Body::SessionRequest(request)) => {
                    if let Some(probe) = &settings.sessions
                        && midas_protocol::sessions::identifier(&request.request_id)
                        && midas_protocol::sessions::identifier(&welcome.connection_id)
                        && request.connection_id == welcome.connection_id
                    {
                        probe.request(request, session_reports.clone());
                    }
                }
                Ok(Body::Pong(pong)) if Some(pong.nonce) == pending => pending = None,
                Ok(Body::Ping(ping)) => {
                    if send(&mut socket, Body::Pong(Pong { nonce: ping.nonce }), keepalive).await.is_err() {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::InventoryAck(ack)) => {
                    inventory.acknowledged(&ack, settings);
                    if inventory.offer(&mut socket, settings, keepalive).await.is_err() {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::HealthAck(ack)) => {
                    health.acknowledged(&ack);
                    if health.offer(&mut socket, settings, keepalive).await.is_err() {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::PolicyAssignment(assignment)) => {
                    if let Some(shared) = &settings.health
                        && crate::health::lock(shared).assign(&assignment.settings)
                    {
                        tracing::info!(settings = assignment.settings.len(), "agent policy applied");
                    }
                }
                Ok(Body::RefreshRequest(_)) => {
                    if let Some(shared) = &settings.health {
                        crate::health::lock(shared).refresh();
                    }
                    if let Some(shared) = &settings.inventory {
                        crate::inventory::lock(shared).wake.notify_one();
                    }
                    if let Some(host) = &settings.patches {
                        host.refresh();
                    }
                    tracing::info!("agent refresh requested");
                }
                Ok(Body::MetricsAck(ack)) => {
                    upload.acknowledged(&ack, settings);
                    if upload.offer(&mut socket, settings, keepalive).await.is_err() {
                        return Outcome::Ended { connected };
                    }
                }
                Ok(Body::DirectoryAssignment(assignment)) => {
                    current = Some(assignment.clone());
                    if checking {
                        queued = Some(assignment);
                    } else {
                        checking = true;
                        directory_check(assignment, settings.directory.clone(), reports.clone());
                    }
                }
                Ok(_) => {}
                Err(()) => return Outcome::Ended { connected },
            },
            () = stopped(shutdown) => {
                drop(remote.take());
                let _ = timeout(settings.handshake_timeout, socket.close(None)).await;
                return Outcome::Shutdown;
            }
        }
    }
}

/// The next message about updates; without an engine this never resolves.
async fn next_patch(patches: &mut Option<crate::patches::Engine>) -> Body {
    if let Some(engine) = patches
        && let Some(message) = engine.next().await
    {
        return message;
    }
    std::future::pending().await
}

/// The next message about a new agent; without a way to update this never resolves.
async fn next_update(update: &mut Option<crate::update::Engine>) -> (Body, crate::update::After) {
    if let Some(engine) = update
        && let Some(message) = engine.next().await
    {
        return message;
    }
    std::future::pending().await
}

/// The next message of the restart engine; without one this never resolves.
async fn next_restart(restarts: &mut Option<crate::restart::Engine>) -> Body {
    if let Some(engine) = restarts
        && let Some(message) = engine.next().await
    {
        return message;
    }
    std::future::pending().await
}

/// Which of the two a terminal message is for.
fn addressed<'a>(
    message: &Body,
    terminal: &'a mut Option<crate::terminal::Engine>,
    tools: &'a mut Option<crate::terminal::Engine>,
) -> Option<&'a mut crate::terminal::Engine> {
    let asked = match message {
        Body::TerminalPrepare(message) if message.tools => return tools.as_mut(),
        Body::TerminalPrepare(_) => return terminal.as_mut(),
        Body::TerminalOpen(message) => &message.terminal,
        Body::TerminalInput(message) => &message.terminal,
        Body::TerminalTaken(message) => &message.terminal,
        Body::TerminalResize(message) => &message.terminal,
        Body::TerminalClose(message) => &message.terminal,
        _ => return None,
    };
    [terminal, tools]
        .into_iter()
        .flatten()
        .find(|engine| engine.knows(asked))
}

/// The next message of the open terminal; without one this never resolves.
async fn next_terminal(terminal: &mut Option<crate::terminal::Engine>) -> Body {
    if let Some(engine) = terminal
        && let Some(message) = engine.next().await
    {
        return message;
    }
    std::future::pending().await
}

/// The next message of the script engine; without one this never resolves.
async fn next_script(scripts: &mut Option<crate::script::Engine>) -> Body {
    if let Some(engine) = scripts
        && let Some(message) = engine.next().await
    {
        return message;
    }
    std::future::pending().await
}

type Socket = WebSocketStream<TlsStream<TcpStream>>;

async fn open(settings: &Settings) -> Result<Socket, Reason> {
    let limit = settings.handshake_timeout;
    let tcp = reach(&settings.host, settings.port, limit)
        .await
        .ok_or(Reason::Unreachable)?;
    let _ = tcp.set_nodelay(true);
    let name = ServerName::try_from(settings.host.clone()).map_err(|_| Reason::Handshake)?;
    let tls = match timeout(
        limit,
        TlsConnector::from(settings.tls.clone()).connect(name, tcp),
    )
    .await
    {
        Ok(Ok(tls)) => tls,
        _ => return Err(Reason::Handshake),
    };
    let request = format!("wss://{}:{}{CONNECT_PATH}", settings.host, settings.port)
        .into_client_request()
        .map_err(|_| Reason::Handshake)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    match timeout(limit, client_async_with_config(request, tls, Some(config))).await {
        Ok(Ok((socket, _))) => Ok(socket),
        _ => Err(Reason::Handshake),
    }
}

/// At most one metrics batch in flight; the next waits for its acknowledgement.
#[derive(Default)]
struct Upload {
    sequence: u64,
    in_flight: Option<(u64, usize, u64)>,
}

impl Upload {
    async fn offer(
        &mut self,
        socket: &mut Socket,
        settings: &Settings,
        limit: Duration,
    ) -> Result<(), ()> {
        let Some(buffer) = &settings.metrics else {
            return Ok(());
        };
        if self.in_flight.is_some() {
            return Ok(());
        }
        let (samples, dropped) = crate::metrics::lock(buffer).peek();
        if samples.is_empty() && dropped == 0 {
            return Ok(());
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.in_flight = Some((self.sequence, samples.len(), dropped));
        let batch = midas_protocol::MetricsBatch {
            sequence: self.sequence,
            samples,
            dropped,
        };
        send(socket, Body::MetricsBatch(batch), limit).await
    }

    fn acknowledged(&mut self, ack: &midas_protocol::MetricsAck, settings: &Settings) {
        if let (Some((sequence, count, dropped)), Some(buffer)) =
            (self.in_flight, &settings.metrics)
            && sequence == ack.sequence
        {
            crate::metrics::lock(buffer).acknowledge(count, dropped);
            self.in_flight = None;
        }
    }
}

/// One inventory chunk in flight; an interrupted plan resumes from the unacknowledged chunk.
#[derive(Default)]
struct InventoryUpload {
    sequence: u64,
    in_flight: Option<u64>,
}

impl InventoryUpload {
    async fn offer(
        &mut self,
        socket: &mut Socket,
        settings: &Settings,
        limit: Duration,
    ) -> Result<(), ()> {
        let Some(shared) = &settings.inventory else {
            return Ok(());
        };
        if self.in_flight.is_some() {
            return Ok(());
        }
        let update = {
            let pending = crate::inventory::lock(shared);
            let sequence = self.sequence.wrapping_add(1);
            pending
                .plan
                .as_ref()
                .and_then(|plan| plan.update(pending.next, sequence))
        };
        let Some(update) = update else {
            return Ok(());
        };
        self.sequence = update.sequence;
        self.in_flight = Some(update.sequence);
        send(socket, Body::InventoryUpdate(update), limit).await
    }

    fn acknowledged(&mut self, ack: &midas_protocol::InventoryAck, settings: &Settings) {
        if let Some(shared) = &settings.inventory
            && self.in_flight == Some(ack.sequence)
        {
            crate::inventory::lock(shared).acknowledged(ack.applied, crate::inventory::unix_now());
            self.in_flight = None;
        }
    }
}

/// The newest health result not yet acknowledged in this session, one at a time.
#[derive(Default)]
struct HealthUpload {
    sequence: u64,
    in_flight: Option<(u64, u64)>,
    acknowledged: u64,
}

impl HealthUpload {
    async fn offer(
        &mut self,
        socket: &mut Socket,
        settings: &Settings,
        limit: Duration,
    ) -> Result<(), ()> {
        let Some(shared) = &settings.health else {
            return Ok(());
        };
        if self.in_flight.is_some() {
            return Ok(());
        }
        let (revision, report) = {
            let latest = crate::health::lock(shared);
            (
                latest.revision,
                latest.report(self.sequence.wrapping_add(1)),
            )
        };
        let Some(report) = report.filter(|_| revision > self.acknowledged) else {
            return Ok(());
        };
        self.sequence = report.sequence;
        self.in_flight = Some((report.sequence, revision));
        send(socket, Body::HealthReport(report), limit).await
    }

    fn acknowledged(&mut self, ack: &midas_protocol::HealthAck) {
        if let Some((sequence, revision)) = self.in_flight
            && sequence == ack.sequence
        {
            self.acknowledged = revision;
            self.in_flight = None;
        }
    }
}

fn directory_check(
    assignment: midas_protocol::DirectoryAssignment,
    credentials: Option<crate::directory::Credentials>,
    reports: tokio::sync::mpsc::Sender<crate::directory::Scan>,
) {
    tokio::spawn(async move {
        let scan = match credentials {
            Some(credentials) => crate::directory::check(&assignment, &credentials).await,
            None => crate::directory::Scan {
                computers: Vec::new(),
                report: midas_protocol::DirectoryReport {
                    revision: assignment.revision,
                    ok: false,
                    objects: 0,
                    error: "unconfigured".into(),
                    scan: 0,
                },
            },
        };
        let _ = reports.send(scan).await;
    });
}

/// Each resolved address gets its own time limit: Windows retries a refused
/// connection for about two seconds, which would otherwise starve the next address.
pub(crate) async fn reach(host: &str, port: u16, limit: Duration) -> Option<TcpStream> {
    let addresses = timeout(limit, tokio::net::lookup_host((host, port)))
        .await
        .ok()?
        .ok()?;
    for address in addresses {
        if let Ok(Ok(tcp)) = timeout(limit, TcpStream::connect(address)).await {
            return Some(tcp);
        }
    }
    None
}

/// Bounded so a stalled send buffer counts as a lost connection instead of hanging.
async fn send(socket: &mut Socket, body: Body, limit: Duration) -> Result<(), ()> {
    let message = Message::Binary(midas_protocol::encode(body).into());
    match timeout(limit, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// Next known protocol message; unknown message types from newer servers are skipped.
async fn receive(socket: &mut Socket) -> Result<Body, ()> {
    loop {
        match socket.next().await {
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

async fn stopped(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

fn random() -> u64 {
    getrandom::u64().unwrap_or_default()
}
