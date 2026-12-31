use std::{sync::Arc, time::Duration};

use crate::{
    connection::{Reason, Settings, Status, run},
    directory::Credentials,
    enrollment::{EnrollError, Identity, Server, enroll, poll},
};
use midas_protocol::enrollment::{EnrollAnswer, EnrollRequest, Platform, PollAnswer};
use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer, pki_types::pem::PemObject};
use serde::Serialize;
use tokio::sync::watch;
use zeroize::Zeroizing;

use super::config::{Config, DirectoryAccount, Paths, Pending, read_json, write_atomic};

const RETRY: Duration = Duration::from_secs(60);

/// What the status IPC reports; it never contains keys, tokens or secrets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    #[default]
    Starting,
    Unconfigured,
    Unenrolled,
    Pending,
    Rejected,
    Connecting {
        attempt: u32,
    },
    Connected {
        protocol: u32,
    },
    Waiting {
        reason: &'static str,
        retry_in_ms: u64,
    },
    Stopped,
}

impl From<&Status> for State {
    fn from(status: &Status) -> Self {
        match status {
            Status::Connecting { attempt } => Self::Connecting { attempt: *attempt },
            Status::Connected { version, .. } => Self::Connected { protocol: *version },
            Status::Waiting { retry_in, reason } => Self::Waiting {
                reason: match reason {
                    Reason::Unreachable => "unreachable",
                    Reason::Handshake => "handshake",
                    Reason::Incompatible { .. } => "incompatible",
                    Reason::Lost => "lost",
                },
                retry_in_ms: u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX),
            },
            Status::Stopped => Self::Stopped,
        }
    }
}

fn roots(config: &Config) -> Result<RootCertStore, &'static str> {
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(config.server_ca.as_bytes()) {
        roots
            .add(certificate.map_err(|_| "invalid server_ca")?)
            .map_err(|_| "invalid server_ca")?;
    }
    if roots.is_empty() {
        return Err("server_ca has no certificate");
    }
    Ok(roots)
}

fn enrollment_server(config: &Config) -> Result<Server, &'static str> {
    let tls =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| "TLS setup failed")?
            .with_root_certificates(roots(config)?)
            .with_no_client_auth();
    Ok(Server {
        host: config.server.clone(),
        port: config.enrollment_port,
        tls: Arc::new(tls),
        timeout: Duration::from_secs(30),
    })
}

pub fn load_config(paths: &Paths) -> Result<Config, String> {
    let config: Config = read_json(&paths.config())
        .map_err(|error| format!("cannot read config: {error}"))?
        .ok_or("config.json is missing")?;
    config.validate()?;
    Ok(config)
}

/// Why an enrollment did not finish; a refusal is final, anything else may be retried.
#[derive(Debug)]
pub enum Failure {
    Refused(EnrollError),
    Failed(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(error) => write!(f, "enrollment refused: {error:?}"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_owned())
    }
}

/// One-time enrollment; the token is never stored by this call.
pub async fn enroll_with(
    paths: &Paths,
    platform: Platform,
    token: &str,
) -> Result<&'static str, String> {
    submit(paths, platform, token)
        .await
        .map_err(|failure| failure.to_string())
}

async fn submit(paths: &Paths, platform: Platform, token: &str) -> Result<&'static str, Failure> {
    let config = load_config(paths)?;
    if paths.certificate().exists() {
        return Err("this agent is already enrolled".into());
    }
    let identity = Identity::generate().map_err(|e| e.to_string())?;
    let request = EnrollRequest {
        token: token.trim().into(),
        csr: identity.signing_request().map_err(|e| e.to_string())?,
        platform,
        kind: config.kind,
        name: config.name.clone(),
    };
    let answer = enroll(&enrollment_server(&config)?, &request)
        .await
        .map_err(|error| match error {
            EnrollError::Rejected | EnrollError::Invalid => Failure::Refused(error),
            other => Failure::Failed(format!("enrollment unavailable: {other:?}")),
        })?;
    write_atomic(&paths.key(), identity.key_pem().as_bytes()).map_err(|e| e.to_string())?;
    match answer {
        EnrollAnswer::Issued(issued) => {
            write_atomic(&paths.certificate(), issued.certificate.as_bytes())
                .map_err(|e| e.to_string())?;
            Ok("enrolled")
        }
        EnrollAnswer::Pending {
            request_id,
            request_secret,
        } => {
            let pending = Pending {
                request_id,
                secret: request_secret,
            };
            let bytes = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
            write_atomic(&paths.pending(), &bytes).map_err(|e| e.to_string())?;
            Ok("waiting for operator approval")
        }
    }
}

async fn pause(shutdown: &mut watch::Receiver<bool>, period: Duration) -> bool {
    tokio::select! {
        () = tokio::time::sleep(period) => false,
        _ = shutdown.wait_for(|stop| *stop) => true,
    }
}

/// Enrolls with a token an installer staged; it is deleted once the server decided.
async fn enroll_staged(paths: &Paths, platform: Platform, state: &watch::Sender<State>) {
    let Ok(token) = std::fs::read_to_string(paths.token()).map(Zeroizing::new) else {
        return;
    };
    match submit(paths, platform, token.trim()).await {
        Ok(outcome) => {
            tracing::info!(outcome, "enrollment with the staged token answered");
            let _ = std::fs::remove_file(paths.token());
        }
        Err(Failure::Refused(error)) => {
            tracing::warn!(?error, "the staged enrollment token was refused");
            let _ = std::fs::remove_file(paths.token());
            state.send_replace(State::Rejected);
        }
        Err(Failure::Failed(error)) => {
            tracing::warn!(error, "enrollment with the staged token will be retried");
        }
    }
}

/// Waits until the agent holds a certificate, polling a pending request.
async fn credentials(
    paths: &Paths,
    platform: Platform,
    state: &watch::Sender<State>,
    shutdown: &mut watch::Receiver<bool>,
) -> Option<(Config, Identity, String)> {
    loop {
        if !paths.key().exists() {
            enroll_staged(paths, platform, state).await;
        }
        if let Some(found) = attempt(paths, state).await {
            return Some(found);
        }
        if pause(shutdown, RETRY).await {
            return None;
        }
    }
}

async fn attempt(
    paths: &Paths,
    state: &watch::Sender<State>,
) -> Option<(Config, Identity, String)> {
    let config = match load_config(paths) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(error, "agent not configured");
            state.send_replace(State::Unconfigured);
            return None;
        }
    };
    let Ok(key) = std::fs::read_to_string(paths.key()) else {
        state.send_replace(State::Unenrolled);
        return None;
    };
    let Ok(identity) = Identity::from_pem(&key) else {
        tracing::error!("agent key is unreadable");
        state.send_replace(State::Unenrolled);
        return None;
    };
    if !paths.certificate().exists() {
        collect(paths, &config, state).await;
    }
    let certificate = std::fs::read_to_string(paths.certificate()).ok()?;
    Some((config, identity, certificate))
}

async fn collect(paths: &Paths, config: &Config, state: &watch::Sender<State>) {
    let Ok(Some(pending)) = read_json::<Pending>(&paths.pending()) else {
        state.send_replace(State::Unenrolled);
        return;
    };
    let Ok(server) = enrollment_server(config) else {
        state.send_replace(State::Unconfigured);
        return;
    };
    match poll(&server, pending.request_id, &pending.secret).await {
        Ok(PollAnswer::Issued(issued)) => {
            if write_atomic(&paths.certificate(), issued.certificate.as_bytes()).is_ok() {
                let _ = std::fs::remove_file(paths.pending());
                tracing::info!(device = %issued.device_id, "agent certificate issued");
            }
        }
        Ok(PollAnswer::Pending) => {
            state.send_replace(State::Pending);
        }
        Err(EnrollError::Rejected) => {
            tracing::warn!("enrollment request was rejected or revoked");
            state.send_replace(State::Rejected);
        }
        Err(error) => {
            tracing::warn!(?error, "enrollment status unavailable");
            state.send_replace(State::Pending);
        }
    }
}

/// Keeps the agent enrolled and connected until `shutdown` becomes true.
pub type OpenScripts = fn(std::path::PathBuf) -> std::io::Result<Arc<dyn crate::script::Runner>>;

pub type OpenConsoles = fn() -> std::io::Result<Arc<dyn crate::terminal::Consoles>>;

pub type OpenUpdater =
    fn(std::path::PathBuf, updates: bool, applications: bool) -> Arc<dyn crate::patches::Updater>;

type OpenReplacer =
    fn(std::path::PathBuf) -> std::io::Result<Option<Arc<dyn crate::update::Backend>>>;

/// What a platform adds to the shared agent logic.
#[derive(Clone, Default)]
pub struct Probes {
    pub sessions: Option<crate::sessions::Probe>,
    /// Protected native backend for remote grants; only a platform service provides one.
    pub remote: Option<Arc<dyn crate::remote::transport::Native>>,
    /// Opens the platform's script runner on its working directory; called only when the
    /// configuration turns scripts on.
    pub scripts: Option<OpenScripts>,
    /// The platform's consoles; opened only when the configuration turns the terminal on.
    pub terminal: Option<OpenConsoles>,
    /// The same for files, processes and services.
    pub tools: Option<OpenConsoles>,
    /// Looks at this device before it joins a domain; used only when the configuration allows it.
    pub domain: Option<Arc<dyn crate::domain::Target>>,
    /// Creates computers in a domain, where the platform can; used only with an account for it.
    pub provisioner: Option<Arc<dyn crate::domain::Provisioner>>,
    /// Restarts this platform; offered only when the configuration turns restarts on.
    pub restarter: Option<Arc<dyn crate::restart::Restarter>>,
    pub uptime: Option<fn() -> Option<u64>>,
    /// Opens the platform's update mechanisms on a working directory, for those of the operating
    /// system and of applications the configuration turns on.
    pub updater: Option<OpenUpdater>,
    /// Runs installers of the package library; used only when the configuration turns it on.
    pub installer: Option<Arc<dyn crate::packages::Installer>>,
    /// How this agent was installed, in the words of a release; empty when unknown.
    pub package: &'static str,
    /// Opens the way to replace this agent, unless it was built without a publisher's key.
    pub replacer: Option<OpenReplacer>,
    pub inventory: Option<crate::inventory::Collector>,
    pub health: Option<crate::health::Checker>,
    /// Health check ids the platform implements; each becomes a `health.<id>` capability.
    pub checks: Vec<&'static str>,
    pub profile: crate::profile::Profile,
}

impl Probes {
    pub fn capabilities(&self) -> Vec<String> {
        let mut capabilities = vec!["metrics".to_owned()];
        if self.inventory.is_some() {
            capabilities.push("inventory".into());
        }
        if self.health.is_some() {
            capabilities.extend(self.checks.iter().map(|check| format!("health.{check}")));
        }
        if self.sessions.is_some() {
            capabilities.push(midas_protocol::sessions::CAPABILITY.into());
        }
        capabilities.extend(self.profile.capabilities());
        capabilities
    }
}

pub async fn serve(
    paths: Paths,
    platform: Platform,
    probes: Probes,
    state: watch::Sender<State>,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some((config, identity, certificate)) =
        credentials(&paths, platform, &state, &mut shutdown).await
    else {
        state.send_replace(State::Stopped);
        return;
    };
    let tls = match roots(&config).map(|roots| identity.client_config(roots, &certificate)) {
        Ok(Ok(tls)) => tls,
        _ => {
            tracing::error!("agent certificate or server_ca is unusable");
            state.send_replace(State::Unconfigured);
            return;
        }
    };
    let account = |path: std::path::PathBuf| {
        read_json::<DirectoryAccount>(&path)
            .ok()
            .flatten()
            .map(|account| Credentials {
                user: account.user,
                password: Zeroizing::new(account.password),
            })
    };
    let directory = account(paths.directory());
    let target = probes.domain.clone().filter(|_| config.domain_join);
    let journal = target.is_some().then(|| {
        crate::script::journal::Journal::open(paths.root.join("domain-joins"))
            .inspect_err(|error| {
                tracing::error!(%error, "domain joining disabled: no place to write it down");
            })
            .ok()
    });
    let domain = crate::domain::Host {
        target,
        journal: journal.flatten().map(Arc::new),
        account: account(paths.domain_join()),
        provisioner: probes.provisioner.clone(),
        identity: crate::enrollment::device_identity(&certificate),
        key: Arc::default(),
    };
    let buffer = crate::metrics::Buffer::shared(crate::metrics::CAPACITY);
    let sampling = tokio::spawn(crate::metrics::collect(
        buffer.clone(),
        Some(paths.metrics()),
        shutdown.clone(),
    ));
    let capabilities = probes.capabilities();
    let quiet = crate::quiet::Quiet::default();
    let inventory = probes.inventory.map(|collector| {
        let shared = crate::inventory::shared(paths.inventory());
        let schedule = tokio::spawn(crate::inventory::schedule(
            collector,
            shared.clone(),
            crate::inventory::staggered(),
            quiet.clone(),
            shutdown.clone(),
        ));
        (shared, schedule)
    });
    let health = probes.health.map(|checker| {
        let shared = crate::health::shared();
        let schedule = tokio::spawn(crate::health::schedule(
            checker,
            shared.clone(),
            crate::inventory::staggered(),
            quiet.clone(),
            shutdown.clone(),
        ));
        (shared, schedule)
    });
    if probes.remote.is_some() && !config.remote_support {
        tracing::info!("remote grants are off in the agent configuration");
    }
    let remote = probes
        .remote
        .filter(|_| config.remote_support)
        .and_then(|native| {
            let backend =
                crate::enrollment::device_identity(&certificate).and_then(|(tenant, device)| {
                    crate::remote::transport::Backend::new(tenant, device, native)
                        .ok()
                        .map(|backend| backend.quieting(quiet.clone()))
                });
            if backend.is_none() {
                tracing::warn!("remote grants disabled: the agent certificate names no device");
            }
            backend
        });
    let scripts = probes.scripts.filter(|_| config.scripts).and_then(|open| {
        let (tenant, device) = crate::enrollment::device_identity(&certificate)?;
        let opened = crate::script::journal::Journal::open(paths.root.join("script-runs"))
            .and_then(|journal| Ok((open(paths.root.join("scripts"))?, journal)));
        match opened {
            Ok((runner, journal)) => {
                tracing::info!(identity = %runner.identity(), "scripts are on");
                Some(crate::script::Host {
                    runner,
                    journal: Arc::new(journal),
                    tenant,
                    device,
                })
            }
            Err(error) => {
                tracing::error!(%error, "scripts disabled: the runner could not start");
                None
            }
        }
    });
    let consoles = |open: Option<OpenConsoles>, tools: bool| {
        let (tenant, device) = crate::enrollment::device_identity(&certificate)?;
        match open?() {
            Ok(consoles) => {
                tracing::info!(tools, "the terminal is on");
                Some(crate::terminal::Host {
                    consoles,
                    tools,
                    tenant,
                    device,
                })
            }
            Err(error) => {
                tracing::error!(tools, %error, "the terminal is disabled: no console could be prepared");
                None
            }
        }
    };
    let terminal = consoles(probes.terminal.filter(|_| config.terminal), false);
    let tools = consoles(probes.tools.filter(|_| config.tools), true);
    let restarts = probes
        .restarter
        .filter(|_| config.restarts)
        .and_then(|restarter| {
            let (tenant, device) = crate::enrollment::device_identity(&certificate)?;
            match crate::script::journal::Journal::open(paths.root.join("restarts")) {
                Ok(journal) => {
                    tracing::info!("restarts are on");
                    Some(crate::restart::Host {
                        restarter,
                        journal: Arc::new(journal),
                        tenant,
                        device,
                    })
                }
                Err(error) => {
                    tracing::error!(%error, "restarts disabled: no place to write them down");
                    None
                }
            }
        });
    let patches = probes
        .updater
        .filter(|_| config.updates || config.applications || config.packages)
        .and_then(|open| {
            let (tenant, device) = crate::enrollment::device_identity(&certificate)?;
            let root = paths.root.join("updates");
            let updater = open(root.join("work"), config.updates, config.applications);
            let library = probes
                .installer
                .filter(|_| config.packages)
                .map(|installer| {
                    let server = crate::enrollment::Server {
                        host: config.server.clone(),
                        port: config.port,
                        tls: tls.clone(),
                        timeout: std::time::Duration::from_secs(60),
                    };
                    let fetch = crate::packages::fetcher(server);
                    crate::packages::Library::open(installer, fetch, root.join("files"))
                });
            crate::patches::Host::open(updater, root, tenant, device)
                .and_then(|host| match library {
                    Some(library) => Ok(host.with_library(library?)),
                    None => Ok(host),
                })
                .inspect_err(|error| {
                    tracing::error!(%error, "updates disabled: no place to write them down");
                })
                .ok()
        });
    let update = probes
        .replacer
        .filter(|_| config.agent_updates)
        .and_then(|open| match open(paths.root.join("agent-update")) {
            Ok(backend) => {
                let server = crate::enrollment::Server {
                    host: config.server.clone(),
                    port: config.port,
                    tls: tls.clone(),
                    timeout: std::time::Duration::from_secs(60),
                };
                backend.map(|backend| crate::update::Host {
                    backend,
                    fetch: crate::packages::fetcher(server),
                })
            }
            Err(error) => {
                tracing::error!(%error, "agent updates disabled: no place to keep them");
                None
            }
        });
    let resting = quiet.clone();
    let searching = patches.clone().map(|host| {
        tracing::info!("updates are on");
        tokio::spawn(host.schedule(crate::inventory::staggered(), quiet, shutdown.clone()))
    });
    let settings = Settings {
        recordings: Some(crate::recordings::Waiting {
            root: paths.root.join("recordings"),
            quiet: resting,
        }),
        remote,
        scripts,
        terminal,
        tools,
        restarts,
        patches,
        update,
        package: probes.package.into(),
        uptime: probes.uptime,
        sessions: probes.sessions,
        directory,
        domain,
        metrics: Some(buffer),
        inventory: inventory.as_ref().map(|(shared, _)| shared.clone()),
        health: health.as_ref().map(|(shared, _)| shared.clone()),
        capabilities,
        ..Settings::new(config.server.clone(), config.port, tls, platform.as_str())
    };
    let (status_tx, mut status) = watch::channel(Status::Connecting { attempt: 0 });
    let connection = tokio::spawn(run(settings, status_tx, shutdown.clone()));
    while status.changed().await.is_ok() {
        state.send_replace(State::from(&*status.borrow_and_update()));
    }
    let _ = connection.await;
    let _ = sampling.await;
    if let Some((_, schedule)) = inventory {
        let _ = schedule.await;
    }
    if let Some((_, schedule)) = health {
        let _ = schedule.await;
    }
    if let Some(searching) = searching {
        let _ = searching.await;
    }
    state.send_replace(State::Stopped);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_follow_the_platform_probes() {
        assert_eq!(Probes::default().capabilities(), ["metrics"]);
        let probes = Probes {
            sessions: None,
            remote: None,
            scripts: None,
            terminal: None,
            tools: None,
            domain: None,
            provisioner: None,
            restarter: None,
            uptime: None,
            updater: None,
            installer: None,
            package: "",
            replacer: None,
            inventory: Some(Arc::new(crate::inventory::Snapshot::new)),
            health: Some(Arc::new(|_: &crate::health::Thresholds| Vec::new())),
            checks: vec![crate::health::SERVICES, crate::health::STORAGE],
            profile: crate::profile::Profile::windows(Some("Server Core")),
        };
        assert_eq!(
            probes.capabilities(),
            [
                "metrics",
                "inventory",
                "health.services",
                "health.storage",
                "host.headless",
                "host.server"
            ]
        );
    }

    #[test]
    fn status_is_reported_without_secrets() {
        let waiting = State::from(&Status::Waiting {
            retry_in: Duration::from_millis(1500),
            reason: Reason::Lost,
        });
        assert_eq!(
            serde_json::to_string(&waiting).unwrap(),
            r#"{"state":"waiting","reason":"lost","retry_in_ms":1500}"#
        );
        let connected = State::from(&Status::Connected {
            version: 1,
            keepalive: Duration::from_secs(30),
        });
        assert_eq!(
            serde_json::to_string(&connected).unwrap(),
            r#"{"state":"connected","protocol":1}"#
        );
    }
}
