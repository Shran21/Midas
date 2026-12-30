//! Running a library script on one online device. The operator's right is checked when they ask
//! and again when the grant is signed for the agent's challenge; the run's own task follows it to
//! its end and records what happened. Output is kept with the run and never reaches the audit.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use midas_protocol::{
    Body,
    script::{
        Cancel, Challenge, Deliver, Ending, MAX_OUTPUT, Parameter as Value, Prepare, Query,
        Refusal, parameters_fit, pieces,
    },
};
use midas_remote_auth::{
    Connection,
    script::{
        Claims, Language, MAX_LIFETIME_SECONDS, content_digest, identity_valid, parameters_digest,
    },
};
use prost::Message;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission, Target, unattended::grants::GrantAuthority},
    database::driver as sqlx,
    enrollment::{Admission, AgentIdentity, Enrollment},
    scripts::Parameter,
};

type Result<T> = std::result::Result<T, AccessError>;

/// The agent answers an announcement, and later the delivery, within this.
pub(crate) const ANSWER: Duration = Duration::from_secs(15);
/// The agent ends a script at its limit by itself; the server gives up this much later.
const GRACE: Duration = Duration::from_secs(30);
const FLUSH: Duration = Duration::from_secs(1);
/// Messages one run may send; far more than its output limit needs.
const MAX_MESSAGES: usize = 100_000;
const LISTED: i64 = 50;

#[derive(Clone, Default)]
pub(crate) struct Registry(Arc<Mutex<HashMap<Uuid, Entry>>>);

struct Entry {
    identity: AgentIdentity,
    authority: Arc<GrantAuthority>,
    orders: mpsc::Sender<Order>,
    slot: Arc<Semaphore>,
    /// A terminal and a script do not wait for each other.
    terminal: Arc<Semaphore>,
    tools: Arc<Semaphore>,
    offers: Offers,
}

/// What background work a connected agent takes.
#[derive(Clone, Copy, Default)]
pub(crate) struct Offers {
    pub scripts: bool,
    /// The agent keeps a record of its runs and answers for them later.
    pub tracks: bool,
    pub restarts: bool,
    pub patches: bool,
    pub terminal: bool,
    pub tools: bool,
    pub domain_check: bool,
    pub domain_units: bool,
    pub domain_provision: bool,
    pub update: bool,
}

impl Offers {
    /// Whether the agent takes any background work.
    pub const fn any(self) -> bool {
        self.scripts
            || self.restarts
            || self.patches
            || self.terminal
            || self.tools
            || self.domain_check
            || self.domain_units
            || self.domain_provision
            || self.update
    }

    pub fn from(capabilities: &[String]) -> Self {
        let has = |name: &str| capabilities.iter().any(|capability| capability == name);
        let scripts = has(midas_protocol::script::CAPABILITY);
        Self {
            scripts,
            tracks: scripts && has(midas_protocol::script::STATE_CAPABILITY),
            restarts: has(midas_protocol::restart::CAPABILITY),
            patches: has(midas_protocol::patches::CAPABILITY),
            terminal: has(midas_protocol::terminal::CAPABILITY),
            tools: has(midas_protocol::tools::CAPABILITY),
            domain_check: has(midas_protocol::domain::CHECK_CAPABILITY),
            domain_units: has(midas_protocol::domain::UNITS_CAPABILITY),
            domain_provision: has(midas_protocol::domain::PROVISION_CAPABILITY),
            update: has(midas_protocol::update::CAPABILITY),
        }
    }
}

/// What a run asks of its agent connection.
pub(crate) enum Order {
    Start {
        run: Uuid,
        inbound: mpsc::UnboundedSender<Body>,
    },
    Send(Box<Body>),
    /// Attends to a run and opens it with this message.
    Open {
        run: Uuid,
        inbound: mpsc::UnboundedSender<Body>,
        message: Box<Body>,
    },
    /// Announces a confirmed restart.
    Restart {
        run: Uuid,
        inbound: mpsc::UnboundedSender<Body>,
    },
    /// Attends to a terminal and asks what can be opened.
    Terminal {
        terminal: Uuid,
        tools: bool,
        inbound: mpsc::UnboundedSender<Body>,
    },
    /// What became of an earlier run.
    Ask {
        run: Uuid,
        inbound: mpsc::UnboundedSender<Body>,
    },
}

/// The script side of one agent connection; dropping it ends the run that uses it.
pub(crate) struct Registration {
    registry: Registry,
    connection: Uuid,
    authority: Arc<GrantAuthority>,
    orders: mpsc::Receiver<Order>,
    current: Option<Current>,
    /// The open terminal, and the open tools.
    watched: [Option<Watched>; 2],
}

struct Watched {
    terminal: Vec<u8>,
    inbound: mpsc::UnboundedSender<Body>,
    /// Output passed on that the browser has not taken; the agent holds itself to a window.
    ahead: usize,
}

struct Current {
    run: Vec<u8>,
    inbound: mpsc::UnboundedSender<Body>,
    bytes: usize,
    messages: usize,
}

pub(crate) struct Reserved {
    pub authority: Arc<GrantAuthority>,
    pub connection: Uuid,
    pub offers: Offers,
    pub orders: mpsc::Sender<Order>,
    _slot: OwnedSemaphorePermit,
}

impl Registry {
    pub fn register(&self, admission: &Admission, offers: Offers) -> Result<Registration> {
        let authority = Arc::new(GrantAuthority::for_agent(admission)?);
        let (orders, waiting) = mpsc::channel(16);
        let connection = admission.connection_id();
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(
            connection,
            Entry {
                identity: admission.identity,
                authority: authority.clone(),
                orders,
                slot: Arc::new(Semaphore::new(1)),
                terminal: Arc::new(Semaphore::new(1)),
                tools: Arc::new(Semaphore::new(1)),
                offers,
            },
        );
        Ok(Registration {
            registry: self.clone(),
            connection,
            authority,
            orders: waiting,
            current: None,
            watched: [None, None],
        })
    }

    /// The device's only connection, for one run at a time.
    pub fn reserve(&self, identity: AgentIdentity) -> Result<Reserved> {
        self.reserve_slot(identity, |entry| Some(&entry.slot))
    }

    /// The same connection, for one terminal and one session of the tools at a time.
    pub fn reserve_terminal(&self, identity: AgentIdentity, tools: bool) -> Result<Reserved> {
        self.reserve_slot(identity, |entry| {
            if tools {
                entry.offers.tools.then_some(&entry.tools)
            } else {
                entry.offers.terminal.then_some(&entry.terminal)
            }
        })
    }

    fn reserve_slot(
        &self,
        identity: AgentIdentity,
        slot: impl Fn(&Entry) -> Option<&Arc<Semaphore>>,
    ) -> Result<Reserved> {
        let entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut matching = entries
            .iter()
            .filter(|(_, entry)| entry.identity == identity);
        let (connection, entry) = matching.next().ok_or(AccessError::Offline)?;
        if matching.next().is_some() {
            return Err(AccessError::Conflict);
        }
        Ok(Reserved {
            authority: entry.authority.clone(),
            connection: *connection,
            offers: entry.offers,
            orders: entry.orders.clone(),
            _slot: slot(entry)
                .ok_or(AccessError::Offline)?
                .clone()
                .try_acquire_owned()
                .map_err(|_| AccessError::Conflict)?,
        })
    }
}

impl Registration {
    pub fn context(&self, admission: &Admission) -> midas_protocol::remote::Context {
        midas_protocol::remote::Context {
            tenant: admission.identity.tenant.as_bytes().to_vec(),
            device: admission.identity.device.as_bytes().to_vec(),
            public_key: self.authority.public_key().to_vec(),
        }
    }

    fn attend(&mut self, run: Uuid, inbound: mpsc::UnboundedSender<Body>) {
        self.current = Some(Current {
            run: run.as_bytes().to_vec(),
            inbound,
            bytes: 0,
            messages: 0,
        });
    }

    /// The next message for the agent.
    pub fn order(&mut self, order: Order) -> Option<Body> {
        match order {
            Order::Start { run, inbound } => {
                self.attend(run, inbound);
                Some(Body::ScriptPrepare(Prepare {
                    run: run.as_bytes().to_vec(),
                }))
            }
            Order::Open {
                run,
                inbound,
                message,
            } => {
                self.attend(run, inbound);
                Some(*message)
            }
            Order::Restart { run, inbound } => {
                self.attend(run, inbound);
                Some(Body::RestartPrepare(midas_protocol::restart::Prepare {
                    run: run.as_bytes().to_vec(),
                }))
            }
            Order::Ask { run, inbound } => {
                self.attend(run, inbound);
                Some(Body::ScriptQuery(Query {
                    run: run.as_bytes().to_vec(),
                }))
            }
            Order::Terminal {
                terminal,
                tools,
                inbound,
            } => {
                let name = terminal.as_bytes().to_vec();
                self.watched[usize::from(tools)] = Some(Watched {
                    terminal: name.clone(),
                    inbound,
                    ahead: 0,
                });
                Some(Body::TerminalPrepare(midas_protocol::terminal::Prepare {
                    terminal: name,
                    tools,
                }))
            }
            Order::Send(body) => {
                if let Body::TerminalTaken(taken) = &*body
                    && let Some(watched) = self
                        .watched
                        .iter_mut()
                        .flatten()
                        .find(|watched| watched.terminal == taken.terminal)
                {
                    watched.ahead = watched.ahead.saturating_sub(taken.bytes as usize);
                }
                Some(*body)
            }
        }
    }

    /// Passes the agent's message to the terminal it names. An agent that ignores the window
    /// loses its terminal, so it cannot fill the server's memory.
    pub fn receive_terminal(&mut self, message: Body) {
        let (terminal, bytes) = match &message {
            Body::TerminalChallenge(m) => (&m.terminal, 0),
            Body::TerminalOpened(m) => (&m.terminal, 0),
            Body::TerminalOutput(m) => (&m.terminal, m.data.len().max(1)),
            Body::TerminalEnded(m) => (&m.terminal, 0),
            _ => return,
        };
        let slot = self.watched.iter_mut().find(|slot| {
            slot.as_ref()
                .is_some_and(|watched| watched.terminal == *terminal)
        });
        let Some(slot) = slot else { return };
        let Some(watched) = slot else { return };
        watched.ahead += bytes;
        if watched.ahead > 2 * midas_protocol::terminal::WINDOW
            || watched.inbound.send(message).is_err()
        {
            *slot = None;
        }
    }

    /// Passes the agent's message to the run it names; anything else, and whatever exceeds the
    /// bounds of a run, is dropped.
    pub fn receive(&mut self, message: Body) {
        let Some(current) = &mut self.current else {
            return;
        };
        let (run, bytes) = match &message {
            Body::ScriptChallenge(m) => (&m.run, 0),
            Body::ScriptStarted(m) => (&m.run, 0),
            Body::ScriptOutput(m) => (&m.run, m.data.len()),
            Body::ScriptEnded(m) => (&m.run, 0),
            Body::ScriptState(m) => (&m.run, 0),
            Body::RestartChallenge(m) => (&m.run, 0),
            Body::RestartProgress(m) => (&m.run, 0),
            Body::PatchChallenge(m) => (&m.run, 0),
            Body::PatchProgress(m) => (&m.run, 0),
            Body::DomainChecked(m) => (&m.run, 0),
            Body::DomainUnitsFound(m) => (&m.run, 0),
            Body::DomainReady(m) => (&m.run, 0),
            Body::DomainProvisioned(m) => (&m.run, m.sealed.len()),
            Body::DomainApplied(m) => (&m.run, 0),
            Body::DomainVerified(m) => (&m.run, 0),
            _ => return,
        };
        if *run != current.run {
            return;
        }
        current.bytes += bytes;
        current.messages += 1;
        if current.bytes <= MAX_OUTPUT && current.messages <= MAX_MESSAGES {
            let _ = current.inbound.send(message);
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.registry
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.connection);
    }
}

pub(crate) async fn next(registration: &mut Option<Registration>) -> Option<Order> {
    match registration {
        Some(registration) => registration.orders.recv().await,
        None => std::future::pending().await,
    }
}

/// Runs this server follows, with the switch that ends each.
#[derive(Clone, Default)]
pub(crate) struct Live(Arc<Mutex<HashMap<Uuid, watch::Sender<bool>>>>);

impl Live {
    pub fn add(&self, run: Uuid) -> watch::Receiver<bool> {
        let (cancel, cancelled) = watch::channel(false);
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run, cancel);
        cancelled
    }
    pub fn contains(&self, run: Uuid) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&run)
    }
    pub fn cancel(&self, run: Uuid) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&run)
            .is_some_and(|cancel| cancel.send(true).is_ok())
    }
    pub fn remove(&self, run: Uuid) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&run);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub script: Uuid,
    pub version: i32,
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
}

/// A parameter as the run keeps it; a secret one without its value.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GivenParameter {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default)]
    pub secret: bool,
}

impl From<&(String, String, bool)> for GivenParameter {
    fn from((name, value, secret): &(String, String, bool)) -> Self {
        Self {
            name: name.clone(),
            value: (!secret).then(|| value.clone()),
            secret: *secret,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RunSummary {
    pub id: Uuid,
    pub script_id: Uuid,
    pub name: String,
    pub version: i32,
    pub operator: Option<String>,
    pub identity: String,
    pub status: String,
    pub reason: Option<String>,
    pub exit_code: Option<i32>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Set for a scheduled run: its job, when it was due and until when it may wait.
    pub job_id: Option<Uuid>,
    pub due_at: Option<i64>,
    pub expires_at: Option<i64>,
    /// The alert it answered, when a rule started it.
    pub alert_id: Option<Uuid>,
}
crate::database::postgres_row!(RunSummary {
    id,
    script_id,
    name,
    version,
    operator,
    identity,
    status,
    reason,
    exit_code,
    created_at,
    started_at,
    finished_at,
    job_id,
    due_at,
    expires_at,
    alert_id
});

#[derive(Debug, Serialize)]
pub struct RunView {
    #[serde(flatten)]
    pub run: RunSummary,
    pub parameters: Vec<GivenParameter>,
    pub output: String,
    pub errors: String,
    pub truncated: bool,
    /// The retention time of the output is over.
    pub output_removed: bool,
}

/// A script as the device page offers it for running.
#[derive(Debug, Serialize)]
pub struct Runnable {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub version: i32,
    pub language: String,
    pub parameters: Vec<Parameter>,
    pub timeout_seconds: i32,
}

macro_rules! run_sql {
    ($tail:literal) => {
        concat!(
            "SELECT r.id, r.script_id, s.name, r.version, o.display_name AS operator, r.identity, r.status, r.reason, r.exit_code, extract(epoch FROM r.created_at)::bigint AS created_at, extract(epoch FROM r.started_at)::bigint AS started_at, extract(epoch FROM r.finished_at)::bigint AS finished_at, r.job_id, extract(epoch FROM r.due_at)::bigint AS due_at, extract(epoch FROM r.expires_at)::bigint AS expires_at, r.alert_id FROM midas.script_runs r JOIN midas.scripts s ON s.tenant_id = r.tenant_id AND s.id = r.script_id LEFT JOIN midas.operators o ON o.id = r.operator_id ",
            $tail
        )
    };
}

/// The values of a run: every declared parameter in its order, defaults filled in. Unknown names
/// and missing required values are refused.
pub(crate) fn values(
    declared: &[Parameter],
    given: &BTreeMap<String, String>,
) -> Result<Vec<(String, String, bool)>> {
    if given
        .keys()
        .any(|name| !declared.iter().any(|parameter| &parameter.name == name))
    {
        return Err(AccessError::InvalidInput);
    }
    let mut values = Vec::new();
    for parameter in declared {
        let value = given
            .get(&parameter.name)
            .or(parameter.default.as_ref())
            .filter(|value| !value.is_empty());
        match value {
            Some(value) if value.contains('\0') => return Err(AccessError::InvalidInput),
            Some(value) => values.push((parameter.name.clone(), value.clone(), parameter.secret)),
            None if parameter.required => return Err(AccessError::InvalidInput),
            None => {}
        }
    }
    Ok(values)
}

/// Everything a run's task needs.
pub(crate) struct Run {
    pub id: Uuid,
    pub target: Target,
    pub device: Uuid,
    pub by: By,
    pub language: Language,
    pub body: String,
    pub values: Vec<(String, String, bool)>,
    pub timeout_seconds: u32,
    pub script: Uuid,
    pub name: String,
    pub version: i32,
}

/// Whose right a run rests on.
pub(crate) enum By {
    Session(SessionInfo),
    /// The operator who scheduled it; they need not be signed in any more.
    Job(Uuid),
}

impl By {
    fn operator(&self) -> Uuid {
        match self {
            Self::Session(info) => info.operator_id,
            Self::Job(operator) => *operator,
        }
    }

    fn actor(&self) -> Actor {
        match self {
            Self::Session(info) => Actor::session(info),
            Self::Job(operator) => Actor {
                operator: Some(*operator),
                session: None,
            },
        }
    }
}

/// How a run ended, as stored and audited.
struct Finish {
    status: &'static str,
    reason: Option<&'static str>,
    code: Option<i32>,
    truncated: bool,
}

impl Finish {
    fn new(status: &'static str, reason: Option<&'static str>) -> Self {
        Self {
            status,
            reason,
            code: None,
            truncated: false,
        }
    }
}

#[derive(Default)]
struct Collected {
    output: Vec<u8>,
    errors: Vec<u8>,
    changed: bool,
}

/// PostgreSQL text holds no NUL, and a cut character becomes a replacement mark.
fn text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).replace('\0', "\u{fffd}")
}

impl Enrollment {
    async fn run_reader(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::ScriptExecute)
            .await?;
        Ok(())
    }

    /// The scripts an operator may run on this device.
    pub async fn runnable_scripts(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<Vec<Runnable>> {
        self.run_reader(sessions, token, tenant, device).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        type Row = (Uuid, String, String, i32, String, String, i32);
        let rows: Vec<Row> = sqlx::query_as("SELECT DISTINCT ON (lower(s.name), s.id) s.id, s.name, s.description, v.version, v.language, v.parameters::text, v.timeout_seconds FROM midas.scripts s JOIN midas.script_versions v ON v.tenant_id = s.tenant_id AND v.script_id = s.id WHERE NOT s.archived ORDER BY lower(s.name), s.id, v.version DESC")
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        rows.into_iter()
            .map(
                |(id, name, description, version, language, parameters, timeout_seconds)| {
                    Ok(Runnable {
                        id,
                        name,
                        description,
                        version,
                        language,
                        parameters: serde_json::from_str(&parameters)
                            .map_err(|_| AccessError::Unavailable)?,
                        timeout_seconds,
                    })
                },
            )
            .collect()
    }

    /// Starts a script on an online device and returns at once; the run is then followed by id.
    pub async fn run_script(
        self: &Arc<Self>,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        request: &RunRequest,
    ) -> Result<RunView> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        let run = async {
            self.authorizer
                .authorize_identity(&identity, target, Permission::ScriptExecute)
                .await?;
            self.halt.check(tenant)?;
            let mut tx = self.tenant_tx(tenant).await?;
            type Row = (String, String, String, String, i32);
            let row: Option<Row> = sqlx::query_as("SELECT s.name, v.language, v.body, v.parameters::text, v.timeout_seconds FROM midas.scripts s JOIN midas.script_versions v ON v.tenant_id = s.tenant_id AND v.script_id = s.id WHERE s.id = $1 AND v.version = $2 AND NOT s.archived")
                .bind(request.script).bind(request.version).fetch_optional(&mut *tx).await?;
            tx.commit().await?;
            let (name, language, body, parameters, timeout) = row.ok_or(AccessError::Denied)?;
            let declared: Vec<Parameter> =
                serde_json::from_str(&parameters).map_err(|_| AccessError::Unavailable)?;
            let values = values(&declared, &request.parameters)?;
            if !parameters_fit(&wire(&values)) {
                return Err(AccessError::InvalidInput);
            }
            let reserved = self.script_agents.reserve(AgentIdentity { tenant, device })?;
            if !reserved.offers.scripts {
                return Err(AccessError::Offline);
            }
            Ok((
                Run {
                    id: Uuid::new_v4(),
                    target,
                    device,
                    by: By::Session(identity.clone()),
                    language: Language::parse(&language).ok_or(AccessError::Unavailable)?,
                    body,
                    values,
                    timeout_seconds: timeout.try_into().map_err(|_| AccessError::Unavailable)?,
                    script: request.script,
                    name,
                    version: request.version,
                },
                reserved,
            ))
        }
        .await;
        let (run, reserved) = match run {
            Ok(run) => run,
            Err(error) => {
                self.record_run_refusal(&identity, target, request, &error)
                    .await?;
                return Err(error);
            }
        };
        let kept: Vec<GivenParameter> = run.values.iter().map(GivenParameter::from).collect();
        let kept = serde_json::to_string(&kept).map_err(|_| AccessError::InvalidInput)?;
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, operator_id, parameters) VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb)")
            .bind(tenant).bind(run.id).bind(device).bind(run.script).bind(run.version)
            .bind(run.by.operator()).bind(kept).execute(&mut *tx).await?;
        audit::append_tenant(
            &mut tx,
            &run.event(Action::ScriptRunRequest, Outcome::Success, "requested"),
        )
        .await?;
        let view = run_view(&mut tx, device, run.id).await?;
        // Known as followed before others can see it.
        let live = self.script_live.add(run.id);
        if let Err(error) = tx.commit().await {
            self.script_live.remove(run.id);
            return Err(error.into());
        }
        self.follow_script(run, reserved, live);
        Ok(view)
    }

    pub(crate) fn follow_script(
        self: &Arc<Self>,
        run: Run,
        reserved: Reserved,
        mut cancelled: watch::Receiver<bool>,
    ) {
        let enrollment = self.clone();
        tokio::spawn(async move {
            enrollment.follow_run(&run, reserved, &mut cancelled).await;
            enrollment.script_live.remove(run.id);
        });
    }

    async fn record_run_refusal(
        &self,
        identity: &SessionInfo,
        target: Target,
        request: &RunRequest,
        error: &AccessError,
    ) -> Result<()> {
        let label = match error {
            AccessError::FreshPasskeyRequired => "fresh_passkey_required",
            AccessError::InvalidInput => "invalid_request",
            AccessError::Offline => "offline",
            AccessError::Halted => "halted",
            AccessError::Conflict => "busy",
            AccessError::Denied => "denied",
            other => return Err(*other),
        };
        let mut event = Event::new(
            Action::ScriptRunRequest,
            Outcome::Denied,
            Actor::session(identity),
        )
        .detail("script_id", request.script.to_string())
        .detail("version", request.version)
        .detail("result", label);
        event.tenant = Some(target.tenant);
        event.device = target.device;
        self.authorizer.record_decision(&event).await
    }

    async fn follow_run(
        &self,
        run: &Run,
        reserved: Reserved,
        cancelled: &mut watch::Receiver<bool>,
    ) {
        let mut collected = Collected::default();
        let finish = self
            .execute_run(run, &reserved, cancelled, &mut collected)
            .await;
        let stored = self
            .finish_run(run, &collected, &finish, reserved.offers.tracks)
            .await;
        if let Err(error) = stored {
            tracing::error!(run = %run.id, ?error, "script run result not stored");
        }
    }

    async fn execute_run(
        &self,
        run: &Run,
        reserved: &Reserved,
        cancelled: &mut watch::Receiver<bool>,
        collected: &mut Collected,
    ) -> Finish {
        let lost = || Finish::new("lost", Some("connection"));
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let start = Order::Start {
            run: run.id,
            inbound,
        };
        if reserved.orders.send(start).await.is_err() {
            return lost();
        }
        let challenge = tokio::select! {
            answer = tokio::time::timeout(ANSWER, messages.recv()) => match answer {
                Ok(Some(Body::ScriptChallenge(challenge))) => challenge,
                Ok(None) => return lost(),
                // It knows this run already; its record settles it.
                Ok(Some(Body::ScriptState(_))) => return Finish::new("lost", Some("repeated")),
                _ => return Finish::new("lost", Some("no_answer")),
            },
            () = asked(cancelled) => {
                self.tell(run, reserved).await;
                return Finish::new("cancelled", None);
            }
        };
        if challenge.challenge.is_empty() {
            // A scheduled run waits again once the agent confirms that it never started.
            let status = match run.by {
                By::Session(_) => "refused",
                By::Job(_) => "lost",
            };
            return Finish::new(status, Some("busy"));
        }
        let grant = match self.grant_run(run, reserved, &challenge).await {
            Ok(grant) => grant,
            Err(error) => {
                self.tell(run, reserved).await;
                let status = match (&run.by, error) {
                    (By::Job(_), AccessError::Offline | AccessError::Unavailable) => "lost",
                    _ => "refused",
                };
                return Finish::new(
                    status,
                    Some(match error {
                        AccessError::FreshPasskeyRequired => "fresh_passkey_required",
                        AccessError::Offline => "connection",
                        AccessError::Halted => "halted",
                        AccessError::Unavailable => "unavailable",
                        _ => "denied",
                    }),
                );
            }
        };
        let id = run.id.as_bytes().to_vec();
        let deliver = Body::ScriptDeliver(Deliver {
            run: id.clone(),
            grant,
            parameters: wire(&run.values),
            size: run.body.len() as u32,
        });
        let text = pieces(&id, &run.body).into_iter().map(Body::ScriptPiece);
        for message in std::iter::once(deliver).chain(text) {
            if reserved
                .orders
                .send(Order::Send(Box::new(message)))
                .await
                .is_err()
            {
                return lost();
            }
        }
        let mut limit = Instant::now() + ANSWER;
        let mut started = false;
        let mut told = false;
        let mut flush = tokio::time::interval(FLUSH);
        loop {
            tokio::select! {
                message = messages.recv() => match message {
                    None => return lost(),
                    Some(Body::ScriptStarted(answer)) if !started => match answer.refusal() {
                        Refusal::None => {
                            started = true;
                            limit = Instant::now()
                                + Duration::from_secs(run.timeout_seconds.into())
                                + GRACE;
                            if let Err(error) = self.run_started(run).await {
                                tracing::error!(run = %run.id, ?error, "script start not stored");
                            }
                        }
                        refusal => {
                            return Finish::new("refused", Some(refusal_reason(refusal)));
                        }
                    },
                    Some(Body::ScriptOutput(part)) if started => {
                        let kept = if part.error { &mut collected.errors } else { &mut collected.output };
                        kept.extend_from_slice(&part.data);
                        collected.changed = true;
                    }
                    Some(Body::ScriptEnded(end)) if started => {
                        let status = match end.ending() {
                            Ending::Exited => "exited",
                            Ending::TimedOut => "timed_out",
                            Ending::Cancelled => "cancelled",
                            Ending::Lost | Ending::Unspecified => "lost",
                        };
                        return Finish {
                            status,
                            reason: None,
                            code: end.exit_code,
                            truncated: end.truncated,
                        };
                    }
                    Some(_) => {}
                },
                _ = flush.tick() => {
                    if collected.changed {
                        collected.changed = false;
                        if let Err(error) = self.store_output(run, collected).await {
                            tracing::warn!(run = %run.id, ?error, "script output not stored yet");
                        }
                    }
                }
                () = asked(cancelled), if !told => {
                    told = true;
                    self.tell(run, reserved).await;
                    // The agent confirms the end; without that the run counts as lost.
                    limit = limit.min(Instant::now() + ANSWER);
                }
                () = tokio::time::sleep_until(limit.into()) => {
                    self.tell(run, reserved).await;
                    return Finish::new("lost", Some("no_answer"));
                }
            }
        }
    }

    /// Asks the agent to end the run.
    async fn tell(&self, run: &Run, reserved: &Reserved) {
        let cancel = Body::ScriptCancel(Cancel {
            run: run.id.as_bytes().to_vec(),
        });
        let _ = reserved.orders.send(Order::Send(Box::new(cancel))).await;
    }

    /// Signs the run for the agent's challenge, after checking the operator's right again.
    async fn grant_run(
        &self,
        run: &Run,
        reserved: &Reserved,
        challenge: &Challenge,
    ) -> Result<Vec<u8>> {
        match &run.by {
            By::Session(identity) => {
                self.authorizer
                    .authorize_identity(identity, run.target, Permission::ScriptExecute)
                    .await?;
            }
            By::Job(operator) => {
                self.authorizer
                    .authorize_operator(*operator, run.target, Permission::ScriptExecute)
                    .await?;
            }
        }
        if !identity_valid(&challenge.identity) {
            return Err(AccessError::InvalidInput);
        }
        let nonce =
            Uuid::from_slice(&challenge.challenge).map_err(|_| AccessError::InvalidInput)?;
        let parameters: Vec<(String, String)> = run
            .values
            .iter()
            .map(|(name, value, _)| (name.clone(), value.clone()))
            .collect();
        let mut tx = self.tenant_tx(run.target.tenant).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge: nonce,
            run: run.id,
            operator: run.by.operator(),
            connection: Connection {
                tenant: run.target.tenant,
                device: run.device,
                id: reserved.connection,
            },
            language: run.language,
            content: content_digest(run.language, &run.body),
            parameters: parameters_digest(&parameters),
            identity: challenge.identity.clone(),
            timeout_seconds: run.timeout_seconds,
            issued_at: now,
            expires_at: now + MAX_LIFETIME_SECONDS,
        };
        let grant = reserved.authority.sign_script(&claims)?;
        sqlx::query("UPDATE midas.script_runs SET identity = $2 WHERE id = $1")
            .bind(run.id)
            .bind(&challenge.identity)
            .execute(&mut *tx)
            .await?;
        // No grant leaves the server without its audit entry.
        let event = run
            .event(Action::ScriptRunGranted, Outcome::Success, "issued")
            .detail("grant_id", claims.id.to_string())
            .detail("identity", challenge.identity.as_str());
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(grant.encode_to_vec())
    }

    async fn run_started(&self, run: &Run) -> Result<()> {
        let mut tx = self.tenant_tx(run.target.tenant).await?;
        sqlx::query("UPDATE midas.script_runs SET status = 'running', started_at = clock_timestamp() WHERE id = $1")
            .bind(run.id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn store_output(&self, run: &Run, collected: &Collected) -> Result<()> {
        let mut tx = self.tenant_tx(run.target.tenant).await?;
        sqlx::query("UPDATE midas.script_runs SET output = $2, errors = $3 WHERE id = $1")
            .bind(run.id)
            .bind(text(&collected.output))
            .bind(text(&collected.errors))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// `tracks`: the agent can still tell how a lost run ended.
    async fn finish_run(
        &self,
        run: &Run,
        collected: &Collected,
        finish: &Finish,
        tracks: bool,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(run.target.tenant).await?;
        sqlx::query("UPDATE midas.script_runs SET status = $2, reason = $3, exit_code = $4, truncated = $5, output = $6, errors = $7, settled = $8, finished_at = clock_timestamp() WHERE id = $1")
            .bind(run.id).bind(finish.status).bind(finish.reason).bind(finish.code)
            .bind(finish.truncated).bind(text(&collected.output)).bind(text(&collected.errors))
            .bind(finish.status != "lost" || !tracks)
            .execute(&mut *tx).await?;
        let outcome = match (finish.status, finish.code) {
            ("exited", Some(0)) | ("cancelled", _) => Outcome::Success,
            ("refused", _) => Outcome::Denied,
            _ => Outcome::Failure,
        };
        let mut event = run.event(Action::ScriptRunEnd, outcome, finish.status);
        if let Some(reason) = finish.reason {
            event = event.detail("reason", reason);
        }
        if let Some(code) = finish.code {
            event = event.detail("exit_code", code);
        }
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// A run this server no longer follows, for example after a restart, counts as lost.
    pub(crate) async fn settle_runs(&self, tenant: Uuid, device: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let open: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.script_runs WHERE device_id = $1 AND status IN ('pending', 'running')")
            .bind(device).fetch_all(&mut *tx).await?;
        for id in open
            .into_iter()
            .filter(|id| !self.script_live.contains(*id))
        {
            sqlx::query("UPDATE midas.script_runs SET status = 'lost', reason = 'server', settled = false, finished_at = clock_timestamp() WHERE id = $1 AND status IN ('pending', 'running')")
                .bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn script_runs(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<Vec<RunSummary>> {
        self.run_reader(sessions, token, tenant, device).await?;
        self.settle_runs(tenant, device).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let runs = sqlx::query_as(run_sql!(
            "WHERE r.device_id = $1 ORDER BY r.created_at DESC, r.id LIMIT $2"
        ))
        .bind(device)
        .bind(LISTED)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(runs)
    }

    pub async fn script_run(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        run: Uuid,
    ) -> Result<RunView> {
        self.run_reader(sessions, token, tenant, device).await?;
        self.settle_runs(tenant, device).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let view = run_view(&mut tx, device, run).await?;
        tx.commit().await?;
        Ok(view)
    }

    /// Ends a run; whoever may run scripts on the device may also stop one there.
    pub async fn cancel_script_run(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        run: Uuid,
    ) -> Result<()> {
        self.run_reader(sessions, token, tenant, device).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        run_view(&mut tx, device, run).await?;
        tx.commit().await?;
        if !self.cancel_waiting(tenant, run).await? && !self.script_live.cancel(run) {
            return Err(AccessError::Conflict);
        }
        Ok(())
    }
}

pub(crate) async fn asked(cancelled: &mut watch::Receiver<bool>) {
    if cancelled.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(crate) fn refusal_reason(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Expired => "expired",
        Refusal::Interpreter => "interpreter",
        Refusal::Failed => "not_started",
        Refusal::Grant | Refusal::None => "grant",
    }
}

pub(crate) fn wire(values: &[(String, String, bool)]) -> Vec<Value> {
    values
        .iter()
        .map(|(name, value, _)| Value {
            name: name.clone(),
            value: value.clone(),
        })
        .collect()
}

impl Run {
    /// Names what runs and with which parameters; a secret value and the output are left out.
    pub(crate) fn event(&self, action: Action, outcome: Outcome, result: &str) -> Event {
        let parameters: serde_json::Map<String, serde_json::Value> = self
            .values
            .iter()
            .map(|(name, value, secret)| {
                let shown = if *secret { "(secret)" } else { value.as_str() };
                (name.clone(), shown.into())
            })
            .collect();
        let digest: String = content_digest(self.language, &self.body)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut event = Event::new(action, outcome, self.by.actor())
            .detail("run_id", self.id.to_string())
            .detail("script_id", self.script.to_string())
            .detail("name", self.name.as_str())
            .detail("version", self.version)
            .detail("sha256", digest)
            .detail("parameters", parameters)
            .detail("result", result);
        event.tenant = Some(self.target.tenant);
        event.device = self.target.device;
        event
    }
}

async fn run_view(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    device: Uuid,
    run: Uuid,
) -> Result<RunView> {
    let summary: RunSummary = sqlx::query_as(run_sql!("WHERE r.device_id = $1 AND r.id = $2"))
        .bind(device)
        .bind(run)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AccessError::Denied)?;
    type Texts = (String, String, String, bool, bool);
    let (parameters, output, errors, truncated, output_removed): Texts = sqlx::query_as(
        "SELECT parameters::text, output, errors, truncated, output_removed FROM midas.script_runs WHERE id = $1",
    )
    .bind(run)
    .fetch_one(&mut **tx)
    .await?;
    Ok(RunView {
        run: summary,
        parameters: serde_json::from_str(&parameters).map_err(|_| AccessError::Unavailable)?,
        output,
        errors,
        truncated,
        output_removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameter(name: &str, required: bool, default: Option<&str>) -> Parameter {
        Parameter {
            name: name.into(),
            label: String::new(),
            required,
            secret: false,
            default: default.map(str::to_owned),
        }
    }

    #[test]
    fn values_follow_the_declaration() {
        let declared = [
            parameter("Path", true, None),
            parameter("Days", false, Some("7")),
            parameter("Note", false, None),
        ];
        let given = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect()
        };
        assert_eq!(
            values(&declared, &given(&[("Path", "C:\\")])).unwrap(),
            [
                ("Path".into(), "C:\\".into(), false),
                ("Days".into(), "7".into(), false)
            ]
        );
        for refused in [
            given(&[]),
            given(&[("Path", "")]),
            given(&[("Path", "a\0b")]),
            given(&[("Path", "x"), ("path", "y")]),
        ] {
            assert_eq!(
                values(&declared, &refused).unwrap_err(),
                AccessError::InvalidInput
            );
        }
    }

    #[test]
    fn stored_text_survives_cut_and_unusual_bytes() {
        assert_eq!(text("\u{feff}kész".as_bytes()), "kész");
        assert_eq!(text(b"a\0b\xc5"), "a\u{fffd}b\u{fffd}");
    }
}
