//! One interactive terminal at a time. It opens only from a grant the server signed for this
//! connection, this device and the agent's own single-use challenge, and it ends with everything
//! it started when the operator closes it, the connection breaks, nobody types for long or its
//! time is up. Nobody has to be signed in on the device.

use std::{
    io::{self, Read, Write},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc as blocking,
    },
    time::{Duration, Instant},
};

use midas_protocol::{
    Body, Welcome,
    terminal::{
        Challenge, Choice, Data, Ended, Ending, MAX_CHOICES, MAX_WAITING_INPUT, Open, Opened,
        PIECE, Prepare, Refusal, Size, WINDOW,
    },
};
use midas_remote_auth::{
    Connection, Error, SignedGrant,
    script::identity_valid,
    terminal::{Program, RunAs, verify},
};
use tokio::sync::mpsc;
use uuid::Uuid;

/// Messages waiting for the connection; a shell that prints faster waits.
const QUEUE: usize = 32;
const DELIVERY: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(25);
/// What the shell printed last may take this long to arrive after its end.
const DRAIN: Duration = Duration::from_secs(5);
/// Without a keystroke the terminal closes; an unwatched one is a risk.
pub const IDLE: Duration = Duration::from_secs(30 * 60);

/// A program that can be opened and the account it would run as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub program: Program,
    pub run_as: RunAs,
    pub identity: String,
}

/// An open console.
pub struct Console {
    pub output: Box<dyn Read + Send>,
    pub input: Box<dyn Write + Send>,
    pub control: Box<dyn Control>,
}

pub trait Control: Send {
    fn resize(&self, size: Size) -> io::Result<()>;
    /// The shell's exit code once it has ended.
    fn exited(&mut self) -> io::Result<Option<Option<i32>>>;
    /// Ends the shell with everything it started and closes the console, so its output ends too.
    fn finish(&mut self);
}

/// The consoles of this platform.
pub trait Consoles: Send + Sync + 'static {
    /// What can be opened right now.
    fn offers(&self) -> Vec<Offer>;
    /// Opens the program of one of the offers, possibly with a narrower scope.
    fn open(&self, offer: &Offer, size: Size) -> Result<Console, Refusal>;
}

/// Offers a terminal for the device this agent is enrolled as.
#[derive(Clone)]
pub struct Host {
    pub consoles: Arc<dyn Consoles>,
    /// Whether it carries the tools instead of shells.
    pub tools: bool,
    pub tenant: Uuid,
    pub device: Uuid,
}

fn id(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok().filter(|id| !id.is_nil())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Host {
    /// The engine for a new connection; the server must name this very device.
    pub fn connect(&self, welcome: &Welcome) -> Result<Option<Engine>, Error> {
        let context = if self.tools {
            &welcome.tools
        } else {
            &welcome.terminal
        };
        let Some(context) = context else {
            return Ok(None);
        };
        if id(&context.tenant) != Some(self.tenant) || id(&context.device) != Some(self.device) {
            return Err(Error::Target);
        }
        let connection = Connection {
            tenant: self.tenant,
            device: self.device,
            id: id(&welcome.connection_id).ok_or(Error::Invalid)?,
        };
        let key = context
            .public_key
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid)?;
        Ok(Some(Engine::new(
            self.consoles.clone(),
            connection,
            key,
            IDLE,
        )))
    }
}

/// What the operator's side and the console's threads share.
struct Shared {
    stop: AtomicBool,
    done: AtomicBool,
    /// Output sent and not yet taken by the browser.
    ahead: Mutex<usize>,
    taken: Condvar,
    waiting_input: AtomicUsize,
    typed: Mutex<Instant>,
}

impl Shared {
    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.taken.notify_all();
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

enum State {
    Idle,
    Prepared {
        terminal: Uuid,
        challenge: Uuid,
        offers: Vec<Offer>,
        at: Instant,
    },
    Open {
        terminal: Uuid,
        shared: Arc<Shared>,
        input: blocking::Sender<Vec<u8>>,
        sizes: blocking::Sender<Size>,
    },
}

/// The terminal side of one server connection.
pub struct Engine {
    consoles: Arc<dyn Consoles>,
    connection: Connection,
    key: [u8; 32],
    idle: Duration,
    state: State,
    out: mpsc::Sender<Body>,
    waiting: mpsc::Receiver<Body>,
}

impl Engine {
    pub fn new(
        consoles: Arc<dyn Consoles>,
        connection: Connection,
        key: [u8; 32],
        idle: Duration,
    ) -> Self {
        let (out, waiting) = mpsc::channel(QUEUE);
        Self {
            consoles,
            connection,
            key,
            idle,
            state: State::Idle,
            out,
            waiting,
        }
    }

    /// Whether a message is about the session this engine has announced or open.
    pub fn knows(&self, asked: &[u8]) -> bool {
        match &self.state {
            State::Idle => false,
            State::Prepared { terminal, .. } | State::Open { terminal, .. } => {
                id(asked) == Some(*terminal)
            }
        }
    }

    /// The next message for the server.
    pub async fn next(&mut self) -> Option<Body> {
        self.waiting.recv().await
    }

    /// Handles a terminal message of the server; the answer goes back at once.
    pub fn receive(&mut self, message: Body, now: Instant) -> Option<Body> {
        match message {
            Body::TerminalPrepare(message) => self.prepare(&message, now),
            Body::TerminalOpen(message) => self.open(&message, now),
            Body::TerminalInput(message) => {
                self.typed(message, now);
                None
            }
            Body::TerminalTaken(message) => {
                if let Some(shared) = self.current(&message.terminal) {
                    let mut ahead = lock(&shared.ahead);
                    *ahead = ahead.saturating_sub(message.bytes as usize);
                    shared.taken.notify_all();
                }
                None
            }
            Body::TerminalResize(message) => {
                if let State::Open {
                    terminal, sizes, ..
                } = &self.state
                    && id(&message.terminal) == Some(*terminal)
                    && let Some(size) = Size::new(message.columns, message.rows)
                {
                    let _ = sizes.send(size);
                }
                None
            }
            Body::TerminalClose(message) => {
                if let Some(shared) = self.current(&message.terminal) {
                    shared.stop();
                } else if matches!(&self.state, State::Prepared { terminal, .. } if id(&message.terminal) == Some(*terminal))
                {
                    self.state = State::Idle;
                }
                None
            }
            _ => None,
        }
    }

    fn current(&self, asked: &[u8]) -> Option<&Arc<Shared>> {
        match &self.state {
            State::Open {
                terminal, shared, ..
            } if id(asked) == Some(*terminal) => Some(shared),
            _ => None,
        }
    }

    fn busy(&self, asked: Uuid, now: Instant) -> bool {
        match &self.state {
            State::Idle => false,
            State::Prepared { terminal, at, .. } => {
                *terminal != asked && now.duration_since(*at) < DELIVERY
            }
            State::Open { shared, .. } => !shared.done.load(Ordering::Acquire),
        }
    }

    /// Asked again for the same terminal, it answers with a fresh challenge and list.
    fn prepare(&mut self, message: &Prepare, now: Instant) -> Option<Body> {
        let terminal = id(&message.terminal)?;
        let mut answer = Challenge {
            terminal: message.terminal.clone(),
            ..Default::default()
        };
        if !self.busy(terminal, now) {
            let mut offers = self.consoles.offers();
            offers.retain(|offer| identity_valid(&offer.identity));
            offers.truncate(MAX_CHOICES);
            let challenge = Uuid::new_v4();
            answer.challenge = challenge.as_bytes().to_vec();
            answer.choices = offers
                .iter()
                .map(|offer| Choice {
                    shell: offer.program.name(),
                    run_as: offer.run_as.as_str().into(),
                    identity: offer.identity.clone(),
                })
                .collect();
            self.state = State::Prepared {
                terminal,
                challenge,
                offers,
                at: now,
            };
        }
        Some(Body::TerminalChallenge(answer))
    }

    /// Checks the grant against this connection, the pending challenge and what was offered. The
    /// challenge is spent by the first attempt, whatever its outcome.
    fn open(&mut self, message: &Open, now: Instant) -> Option<Body> {
        if !matches!(&self.state, State::Prepared { terminal, .. } if id(&message.terminal) == Some(*terminal))
        {
            return None;
        }
        let State::Prepared {
            terminal,
            challenge,
            offers,
            at,
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return None;
        };
        let refuse = |refusal: Refusal| {
            tracing::warn!(?refusal, "terminal refused");
            Some(Body::TerminalOpened(Opened {
                terminal: message.terminal.clone(),
                refusal: refusal as i32,
            }))
        };
        let claims =
            SignedGrant::decode_checked(&message.grant).and_then(|grant| verify(&self.key, &grant));
        let (claims, size) = match (claims, Size::new(message.columns, message.rows)) {
            (Ok(claims), Some(size))
                if claims.terminal == terminal
                    && claims.challenge == challenge
                    && claims.connection == self.connection =>
            {
                (claims, size)
            }
            _ => return refuse(Refusal::Grant),
        };
        // Measured on this device's own clock, so clocks need not agree.
        let lifetime = Duration::from_secs((claims.expires_at - claims.issued_at).max(0) as u64);
        if now.duration_since(at) >= lifetime {
            return refuse(Refusal::Expired);
        }
        let Some(offer) = offers.into_iter().find(|offer| {
            offer.program.covers(claims.program)
                && offer.run_as == claims.run_as
                && offer.identity == claims.identity
        }) else {
            return refuse(Refusal::Unavailable);
        };
        // No more than the grant says, whatever was offered.
        let offer = Offer {
            program: claims.program,
            ..offer
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            done: AtomicBool::new(false),
            ahead: Mutex::new(0),
            taken: Condvar::new(),
            waiting_input: AtomicUsize::new(0),
            typed: Mutex::new(now),
        });
        let (input, keys) = blocking::channel();
        let (sizes, resized) = blocking::channel();
        self.state = State::Open {
            terminal,
            shared: shared.clone(),
            input,
            sizes,
        };
        tracing::info!(%terminal, operator = %claims.operator, program = offer.program.name(), run_as = offer.run_as.as_str(), "terminal opening");
        let session = Session {
            terminal,
            consoles: self.consoles.clone(),
            offer,
            size,
            until: now + Duration::from_secs(claims.open_seconds.into()),
            idle: self.idle,
            shared,
            out: self.out.clone(),
        };
        std::thread::spawn(move || session.run(keys, resized));
        None
    }

    fn typed(&self, message: Data, now: Instant) {
        let State::Open {
            terminal,
            shared,
            input,
            ..
        } = &self.state
        else {
            return;
        };
        if id(&message.terminal) != Some(*terminal) || message.data.is_empty() {
            return;
        }
        *lock(&shared.typed) = now;
        let length = message.data.len();
        let waiting = shared.waiting_input.fetch_add(length, Ordering::AcqRel) + length;
        // The shell has stopped reading; dropping keys silently could change a command.
        if waiting > MAX_WAITING_INPUT {
            tracing::warn!(%terminal, "terminal closed: its shell does not read");
            shared.stop();
            return;
        }
        let _ = input.send(message.data);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let State::Open { shared, .. } = &self.state {
            shared.stop();
        }
    }
}

struct Session {
    terminal: Uuid,
    consoles: Arc<dyn Consoles>,
    offer: Offer,
    size: Size,
    until: Instant,
    idle: Duration,
    shared: Arc<Shared>,
    out: mpsc::Sender<Body>,
}

impl Session {
    fn run(self, keys: blocking::Receiver<Vec<u8>>, sizes: blocking::Receiver<Size>) {
        let terminal = self.terminal.as_bytes().to_vec();
        let opened = |refusal: Refusal| {
            Body::TerminalOpened(Opened {
                terminal: terminal.clone(),
                refusal: refusal as i32,
            })
        };
        let console = match self.consoles.open(&self.offer, self.size) {
            Ok(console) => console,
            Err(refusal) => {
                tracing::warn!(terminal = %self.terminal, ?refusal, "terminal did not open");
                self.shared.done.store(true, Ordering::Release);
                let _ = self.out.blocking_send(opened(refusal));
                return;
            }
        };
        if self.out.blocking_send(opened(Refusal::None)).is_err() {
            self.shared.stop();
        }
        let Console {
            output,
            input,
            mut control,
        } = console;
        let writer = self.shared.clone();
        std::thread::spawn(move || write(input, &keys, &writer));
        let (shared, out, name) = (self.shared.clone(), self.out.clone(), terminal.clone());
        let reader = std::thread::spawn(move || read(output, &name, &shared, &out));
        let (ending, exit_code) = loop {
            match control.exited() {
                Ok(Some(code)) => break (Ending::Exited, code),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "terminal lost its shell");
                    break (Ending::Failed, None);
                }
            }
            if self.shared.stopped() {
                break (Ending::Closed, None);
            }
            let now = Instant::now();
            if now >= self.until {
                break (Ending::TimedOut, None);
            }
            if now.saturating_duration_since(*lock(&self.shared.typed)) >= self.idle {
                break (Ending::Idle, None);
            }
            // The last of several sizes counts.
            let size = match sizes.recv_timeout(POLL) {
                Ok(first) => sizes.try_iter().last().unwrap_or(first),
                Err(blocking::RecvTimeoutError::Timeout) => continue,
                Err(blocking::RecvTimeoutError::Disconnected) => {
                    // The engine is gone, and its stop follows.
                    std::thread::sleep(POLL);
                    continue;
                }
            };
            if let Err(error) = control.resize(size) {
                tracing::debug!(%error, "terminal not resized");
            }
        };
        if ending != Ending::Exited {
            // From here on the reader throws output away, so closing never waits for a browser.
            self.shared.stop();
        }
        control.finish();
        let until = Instant::now() + DRAIN;
        while !reader.is_finished() && Instant::now() < until {
            std::thread::sleep(POLL);
        }
        self.shared.stop();
        self.shared.done.store(true, Ordering::Release);
        tracing::info!(terminal = %self.terminal, ?ending, code = ?exit_code, "terminal ended");
        let _ = self.out.blocking_send(Body::TerminalEnded(Ended {
            terminal,
            ending: ending as i32,
            exit_code,
        }));
    }
}

fn write(mut input: Box<dyn Write + Send>, keys: &blocking::Receiver<Vec<u8>>, shared: &Shared) {
    loop {
        let data = match keys.recv_timeout(Duration::from_millis(200)) {
            Ok(data) => data,
            Err(blocking::RecvTimeoutError::Timeout) if !shared.stopped() => continue,
            Err(_) => return,
        };
        if shared.stopped() || input.write_all(&data).and_then(|()| input.flush()).is_err() {
            return;
        }
        shared.waiting_input.fetch_sub(data.len(), Ordering::AcqRel);
    }
}

fn read(
    mut output: Box<dyn Read + Send>,
    terminal: &[u8],
    shared: &Shared,
    out: &mpsc::Sender<Body>,
) {
    let mut block = vec![0; PIECE];
    loop {
        let length = match output.read(&mut block) {
            Ok(0) => return,
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        {
            let mut ahead = lock(&shared.ahead);
            while *ahead + length > WINDOW && !shared.stopped() {
                ahead = shared
                    .taken
                    .wait_timeout(ahead, Duration::from_millis(500))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            *ahead += length;
        }
        if shared.stopped() {
            continue;
        }
        let data = Body::TerminalOutput(Data {
            terminal: terminal.to_vec(),
            data: block[..length].to_vec(),
        });
        // The connection is gone: nobody watches any more.
        if out.blocking_send(data).is_err() {
            shared.stop();
        }
    }
}

#[cfg(test)]
mod tests;
