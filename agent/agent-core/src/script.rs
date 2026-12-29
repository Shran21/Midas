//! Script runs on this device. A run starts only from a grant the server signed for this
//! connection, this device and the agent's own single-use challenge, and only when the text and
//! the parameters that arrived match the grant's digests. One script runs at a time, and it ends
//! with the connection that started it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use midas_protocol::{
    Body, Welcome,
    script::{
        Cancel, Challenge, Deliver, Ended, Ending, MAX_BODY, MAX_OUTPUT, Output, PIECE, Phase,
        Piece, Prepare, Query, Refusal, Started, parameters_fit,
    },
};
use midas_remote_auth::{
    Connection, Error, SignedGrant,
    script::{Claims, Language, content_digest, identity_valid, parameters_digest, verify},
};
use tokio::sync::mpsc;
use uuid::Uuid;

pub mod journal;
pub mod process;

use journal::Journal;

/// Messages waiting for the connection; a script that writes faster waits.
const QUEUE: usize = 32;
/// How long a prepared run waits for its grant and text.
const DELIVERY: Duration = Duration::from_secs(30);

/// A checked run, as the platform executes it.
pub struct Job {
    pub run: Uuid,
    pub language: Language,
    pub body: String,
    pub parameters: Vec<(String, String)>,
    pub timeout: Duration,
}

pub enum Event<'a> {
    Started,
    Output { error: bool, data: &'a [u8] },
}

/// How a started script ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub ending: Ending,
    pub code: Option<i32>,
}

/// Runs scripts on this platform as a fixed account.
pub trait Runner: Send + Sync + 'static {
    /// The account's name, as the operator sees it and the audit keeps it.
    fn identity(&self) -> String;
    /// Runs the job to its end and reports what happens; `stop` asks to end it early, together
    /// with everything it started. A script that never started returns the reason.
    fn run(
        &self,
        job: &Job,
        stop: &AtomicBool,
        event: &(dyn Fn(Event<'_>) + Sync),
    ) -> Result<Exit, Refusal>;
}

/// Offers scripts for the device this agent is enrolled as.
#[derive(Clone)]
pub struct Host {
    pub runner: Arc<dyn Runner>,
    pub journal: Arc<Journal>,
    pub tenant: Uuid,
    pub device: Uuid,
}

impl Host {
    /// The engine for a new connection; the server must name this very device.
    pub fn connect(&self, welcome: &Welcome) -> Result<Option<Engine>, Error> {
        let Some(context) = &welcome.scripts else {
            return Ok(None);
        };
        let connection = Connection {
            tenant: self.tenant,
            device: self.device,
            id: id(&welcome.connection_id).ok_or(Error::Invalid)?,
        };
        if id(&context.tenant) != Some(self.tenant) || id(&context.device) != Some(self.device) {
            return Err(Error::Target);
        }
        let key = context
            .public_key
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid)?;
        Engine::new(self.runner.clone(), self.journal.clone(), connection, key)
            .map(Some)
            .ok_or(Error::Invalid)
    }
}

enum State {
    Idle,
    /// Announced; waits for its grant.
    Prepared {
        run: Uuid,
        challenge: Uuid,
        at: Instant,
    },
    /// The grant and the parameters are checked; the text is arriving.
    Receiving {
        claims: Box<Claims>,
        parameters: Vec<(String, String)>,
        size: usize,
        body: Vec<u8>,
        at: Instant,
    },
    Running {
        run: Uuid,
        stop: Arc<AtomicBool>,
        done: Arc<AtomicBool>,
    },
}

/// The script side of one server connection.
pub struct Engine {
    runner: Arc<dyn Runner>,
    journal: Arc<Journal>,
    identity: String,
    connection: Connection,
    key: [u8; 32],
    state: State,
    out: mpsc::Sender<Body>,
    waiting: mpsc::Receiver<Body>,
}

fn id(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok().filter(|id| !id.is_nil())
}

impl Engine {
    /// `None` when the account has no usable name; the agent then does not offer scripts.
    pub fn new(
        runner: Arc<dyn Runner>,
        journal: Arc<Journal>,
        connection: Connection,
        key: [u8; 32],
    ) -> Option<Self> {
        let identity = runner.identity();
        if !identity_valid(&identity) || !connection.valid() {
            return None;
        }
        let (out, waiting) = mpsc::channel(QUEUE);
        Some(Self {
            runner,
            journal,
            identity,
            connection,
            key,
            state: State::Idle,
            out,
            waiting,
        })
    }

    /// The next message for the server.
    pub async fn next(&mut self) -> Option<Body> {
        self.waiting.recv().await
    }

    /// Handles a script message of the server; the answer goes back at once.
    pub fn receive(&mut self, message: Body, now: Instant) -> Option<Body> {
        match message {
            Body::ScriptPrepare(message) => self.prepare(&message, now),
            Body::ScriptDeliver(message) => self.deliver(message, now),
            Body::ScriptPiece(message) => self.piece(message, now),
            Body::ScriptQuery(message) => self.query(&message),
            Body::ScriptCancel(message) => {
                self.cancel(&message);
                None
            }
            _ => None,
        }
    }

    /// Silent when the journal cannot be read; the server then asks again later.
    pub fn query(&self, message: &Query) -> Option<Body> {
        let run = id(&message.run)?;
        match self.journal.state(run) {
            Ok(state) => Some(Body::ScriptState(state)),
            Err(error) => {
                tracing::error!(%run, %error, "script journal not readable");
                None
            }
        }
    }

    fn busy(&self, now: Instant) -> bool {
        // A script of a former connection may still be ending.
        if self.journal.busy() {
            return true;
        }
        match &self.state {
            State::Idle => false,
            State::Prepared { at, .. } | State::Receiving { at, .. } => {
                now.duration_since(*at) < DELIVERY
            }
            State::Running { done, .. } => !done.load(Ordering::Acquire),
        }
    }

    pub fn prepare(&mut self, message: &Prepare, now: Instant) -> Option<Body> {
        let run = id(&message.run)?;
        let known = self.query(&Query {
            run: message.run.clone(),
        })?;
        if !matches!(&known, Body::ScriptState(state) if state.phase() == Phase::Unknown) {
            return Some(known);
        }
        let challenge = if self.busy(now) {
            Vec::new()
        } else {
            let challenge = Uuid::new_v4();
            self.state = State::Prepared {
                run,
                challenge,
                at: now,
            };
            challenge.as_bytes().to_vec()
        };
        Some(Body::ScriptChallenge(Challenge {
            run: message.run.clone(),
            challenge,
            identity: self.identity.clone(),
        }))
    }

    fn refuse(&mut self, run: &[u8], refusal: Refusal) -> Option<Body> {
        tracing::warn!(?refusal, "script run refused");
        self.state = State::Idle;
        Some(Body::ScriptStarted(Started {
            run: run.to_vec(),
            refusal: refusal as i32,
        }))
    }

    /// Checks the grant against this connection, the pending challenge and the parameters. The
    /// challenge is spent by the first attempt, whatever its outcome.
    pub fn deliver(&mut self, message: Deliver, now: Instant) -> Option<Body> {
        let State::Prepared { run, challenge, at } = self.state else {
            return None;
        };
        if id(&message.run) != Some(run) {
            return None;
        }
        let claims =
            SignedGrant::decode_checked(&message.grant).and_then(|grant| verify(&self.key, &grant));
        let parameters: Vec<(String, String)> = message
            .parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.value.clone()))
            .collect();
        let size = message.size as usize;
        let claims = match claims {
            Ok(claims)
                if claims.run == run
                    && claims.challenge == challenge
                    && claims.connection == self.connection
                    && claims.identity == self.identity
                    && parameters_fit(&message.parameters)
                    && claims.parameters == parameters_digest(&parameters)
                    && (1..=MAX_BODY).contains(&size) =>
            {
                claims
            }
            _ => return self.refuse(&message.run, Refusal::Grant),
        };
        if !in_time(&claims, at, now) {
            return self.refuse(&message.run, Refusal::Expired);
        }
        self.state = State::Receiving {
            claims: Box::new(claims),
            parameters,
            size,
            body: Vec::with_capacity(size),
            at,
        };
        None
    }

    /// Collects the text; the complete one must match the grant's digest before it runs.
    pub fn piece(&mut self, message: Piece, now: Instant) -> Option<Body> {
        let State::Receiving {
            claims, size, body, ..
        } = &mut self.state
        else {
            return None;
        };
        if id(&message.run) != Some(claims.run) {
            return None;
        }
        if message.data.is_empty() || body.len() + message.data.len() > *size {
            return self.refuse(&message.run, Refusal::Grant);
        }
        body.extend_from_slice(&message.data);
        if body.len() < *size {
            return None;
        }
        let State::Receiving {
            claims,
            parameters,
            body,
            at,
            ..
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return None;
        };
        let body = match String::from_utf8(body) {
            Ok(body) if content_digest(claims.language, &body) == claims.content => body,
            _ => return self.refuse(&message.run, Refusal::Grant),
        };
        if !in_time(&claims, at, now) {
            return self.refuse(&message.run, Refusal::Expired);
        }
        self.start(Job {
            run: claims.run,
            language: claims.language,
            body,
            parameters,
            timeout: Duration::from_secs(claims.timeout_seconds.into()),
        });
        None
    }

    pub fn cancel(&mut self, message: &Cancel) {
        let asked = id(&message.run);
        match &self.state {
            State::Running { run, stop, .. } if asked == Some(*run) => {
                stop.store(true, Ordering::Release);
            }
            State::Prepared { run, .. } if asked == Some(*run) => self.state = State::Idle,
            State::Receiving { claims, .. } if asked == Some(claims.run) => {
                self.state = State::Idle;
            }
            _ => {}
        }
    }

    fn start(&mut self, job: Job) {
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        self.state = State::Running {
            run: job.run,
            stop: stop.clone(),
            done: done.clone(),
        };
        let (runner, journal, out) = (self.runner.clone(), self.journal.clone(), self.out.clone());
        tracing::info!(run = %job.run, language = job.language.as_str(), "script starting");
        std::thread::spawn(move || {
            let last = execute(&*runner, &journal, &job, &stop, &out);
            done.store(true, Ordering::Release);
            let _ = out.blocking_send(last);
        });
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let State::Running { stop, .. } = &self.state {
            stop.store(true, Ordering::Release);
        }
    }
}

/// Measured from the announcement on this device's own clock, so clocks need not agree.
fn in_time(claims: &Claims, prepared: Instant, now: Instant) -> bool {
    let lifetime = Duration::from_secs((claims.expires_at - claims.issued_at).max(0) as u64);
    now.duration_since(prepared) < lifetime
}

/// Runs the job and passes its output on within the limit; returns the closing message.
fn execute(
    runner: &dyn Runner,
    journal: &Arc<Journal>,
    job: &Job,
    stop: &AtomicBool,
    out: &mpsc::Sender<Body>,
) -> Body {
    let run = job.run.as_bytes().to_vec();
    let entry = match journal.begin(job.run) {
        Ok(entry) => entry,
        Err(error) => {
            tracing::error!(run = %job.run, %error, "script not started: the run could not be written down");
            return Body::ScriptStarted(Started {
                run,
                refusal: Refusal::Failed as i32,
            });
        }
    };
    let sent = std::sync::Mutex::new(0usize);
    let truncated = AtomicBool::new(false);
    let send = |message| {
        // The connection is gone: nobody waits for this script any more.
        if out.blocking_send(message).is_err() {
            stop.store(true, Ordering::Release);
        }
    };
    let result = runner.run(job, stop, &|event| match event {
        Event::Started => send(Body::ScriptStarted(Started {
            run: run.clone(),
            refusal: Refusal::None as i32,
        })),
        Event::Output { error, data } => {
            let allowed = {
                let mut sent = sent.lock().unwrap_or_else(|e| e.into_inner());
                let allowed = data.len().min(MAX_OUTPUT - *sent);
                *sent += allowed;
                allowed
            };
            if allowed < data.len() {
                truncated.store(true, Ordering::Release);
            }
            for piece in data[..allowed].chunks(PIECE) {
                send(Body::ScriptOutput(Output {
                    run: run.clone(),
                    error,
                    data: piece.to_vec(),
                }));
            }
        }
    });
    match result {
        Ok(exit) => {
            let truncated = truncated.into_inner();
            entry.ended(exit, truncated);
            tracing::info!(run = %job.run, ending = ?exit.ending, code = ?exit.code, "script ended");
            Body::ScriptEnded(Ended {
                run,
                ending: exit.ending as i32,
                exit_code: exit.code,
                truncated,
            })
        }
        Err(refusal) => {
            entry.refused(refusal);
            tracing::warn!(run = %job.run, ?refusal, "script did not start");
            Body::ScriptStarted(Started {
                run,
                refusal: refusal as i32,
            })
        }
    }
}

#[cfg(test)]
mod tests;
