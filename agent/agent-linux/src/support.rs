//! Remote support of a user's X11 desktop. The browser's connection ends here, in the service,
//! which holds the permission; the companion in the desktop asks its user, captures, encodes and
//! types. It gets input only while the permission lasts and the desktop is the one that agreed.

use std::{
    collections::{HashMap, VecDeque},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use midas_agent_core::{
    companion::{
        ANSWER, ASK, BEGIN, CHAT, CLOSE, END, HELLO, MEDIA, Question, Reply, SAID, SOCKET, account,
        receive, send,
    },
    media::{
        adapt::{Limits, Profile},
        codec::{Encoder, Kind, Profile as H264},
        link::{Command, KEEPALIVE_MESSAGE, command_message, sas_result_message},
        peer::{Answered, answer},
        run::{Reports, run},
        session::Transport,
        transfer::Report,
        turn::{allocate, udp_relay},
    },
    remote::{
        Cancellation, Consent, ConsentRequest, DesktopKind, Lease, Observation, Presence, Worker,
        transport::{Native, Relay},
    },
};
use midas_protocol::sessions::OsSession;
use midas_remote_auth::{Error, Mode, Target, Transfer};
use serde::Serialize;
use uuid::Uuid;

use crate::desktops::{self, Desktop, Watch, wire};

/// Several people may be signed in at once, each with a desktop or two.
const MOST_COMPANIONS: usize = 32;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Logind's names are short.
const MAX_NAME: usize = 32;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the desktop is compared with the one that agreed.
const LOOK: Duration = Duration::from_secs(1);
const ANSWER_GRACE: Duration = Duration::from_secs(2);
const RELAY_WAIT: Duration = Duration::from_secs(3);
/// Between the user's yes and the session it was for.
const START_WAIT: Duration = Duration::from_secs(30);
const CHAT_QUEUE: usize = 50;
const FRAMES: usize = 64;

struct Companion {
    generation: Uuid,
    writer: Mutex<UnixStream>,
}

impl Companion {
    fn send(&self, kind: u8, body: &[u8]) -> bool {
        let sent = send(&mut *lock(&self.writer), kind, body);
        sent.inspect_err(|error| tracing::warn!(%error, "the desktop's companion does not listen"))
            .is_ok()
    }

    fn say(&self, kind: u8, body: &impl Serialize) -> bool {
        serde_json::to_vec(body).is_ok_and(|body| self.send(kind, &body))
    }
}

struct Asked {
    request: Uuid,
    session: u32,
    reply: mpsc::Sender<Option<bool>>,
}

struct Active {
    session: u32,
    companion: Arc<Companion>,
    end: Cancellation,
    transfer: Transfer,
    stop: Arc<AtomicBool>,
    frames: Option<mpsc::SyncSender<Vec<u8>>>,
}

#[derive(Default)]
struct State {
    companions: HashMap<u32, Arc<Companion>>,
    asked: Option<Asked>,
    /// The session whose user agreed last, and when.
    agreed: Option<(u32, Instant)>,
    active: Option<Active>,
    said: VecDeque<String>,
}

type Read = Box<dyn Fn() -> Option<Vec<Desktop>> + Send + Sync>;

pub struct Support {
    read: Read,
    watch: Watch,
    state: Mutex<State>,
    reports: Reports,
    runtime: tokio::runtime::Handle,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Listens for the companions; the folder is the one systemd makes for this service.
pub fn open(runtime: tokio::runtime::Handle) -> io::Result<Arc<Support>> {
    open_at(Path::new(SOCKET), Box::new(desktops::read), runtime)
}

fn open_at(socket: &Path, read: Read, runtime: tokio::runtime::Handle) -> io::Result<Arc<Support>> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::remove_file(socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    // Everybody may connect; who they are is asked of the kernel.
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o666))?;
    let support = Arc::new(Support {
        read,
        watch: Watch::default(),
        state: Mutex::default(),
        reports: Reports::default(),
        runtime,
    });
    let listening = support.clone();
    std::thread::Builder::new()
        .name("desktops".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => listening.clone().welcome(stream),
                    // Too many open files, for instance; it passes.
                    Err(error) => {
                        tracing::warn!(%error, "a companion could not connect");
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        })?;
    Ok(support)
}

impl Support {
    fn desktops(&self) -> Option<Vec<(Desktop, Uuid)>> {
        Some(self.watch.name((self.read)()?))
    }

    /// For the panel: the desktops where somebody could be asked.
    pub fn sessions(&self) -> Option<Vec<OsSession>> {
        let desktops = self.desktops()?;
        let state = lock(&self.state);
        Some(
            desktops
                .iter()
                .filter(|(desktop, generation)| {
                    let companion = state.companions.get(&desktop.session);
                    companion.is_some_and(|one| one.generation == *generation)
                })
                .map(|(desktop, generation)| wire(desktop, *generation))
                .collect(),
        )
    }

    fn welcome(self: Arc<Self>, stream: UnixStream) {
        // Its own thread, so that a silent one holds nobody up.
        let named = std::thread::Builder::new().name("desktop".into());
        let spawned = named.spawn(move || {
            if let Err(error) = self.serve(stream) {
                tracing::debug!(%error, "a companion was turned away or left");
            }
        });
        if let Err(error) = spawned {
            tracing::warn!(%error, "no thread for a companion");
        }
    }

    fn serve(&self, mut stream: UnixStream) -> io::Result<()> {
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let named = self.desktops().ok_or(io::ErrorKind::NotFound)?;
        let known: Vec<Desktop> = named.iter().map(|(desktop, _)| desktop.clone()).collect();
        let desktop = recognise(&mut stream, &known)?;
        let generation = named
            .iter()
            .find(|(one, _)| *one == desktop)
            .map(|(_, generation)| *generation)
            .ok_or(io::ErrorKind::NotFound)?;
        let companion = Arc::new(Companion {
            generation,
            writer: Mutex::new(stream.try_clone()?),
        });
        {
            let mut state = lock(&self.state);
            let taken = state.companions.contains_key(&desktop.session);
            if taken || state.companions.len() >= MOST_COMPANIONS {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            state.companions.insert(desktop.session, companion.clone());
        }
        tracing::info!(session = %desktop.name, "a desktop can be supported");
        let result = loop {
            match receive(&mut stream) {
                Ok((kind, body)) => {
                    if !self.heard(desktop.session, kind, body) {
                        break Err(io::ErrorKind::InvalidData.into());
                    }
                }
                Err(error) => break Err(error),
            }
        };
        let mut state = lock(&self.state);
        state.companions.remove(&desktop.session);
        if state
            .asked
            .as_ref()
            .is_some_and(|asked| asked.session == desktop.session)
        {
            state.asked = None;
        }
        // Without its window the user could not end the session any more.
        if let Some(active) = &state.active
            && active.session == desktop.session
        {
            active.stop.store(true, Ordering::Release);
            active.end.end_locally();
        }
        result
    }

    /// Takes a message of the companion; false for one it may not send.
    fn heard(&self, session: u32, kind: u8, body: Vec<u8>) -> bool {
        let mut state = lock(&self.state);
        let own = |active: &&Active| active.session == session;
        match kind {
            ANSWER => {
                let Ok(reply) = serde_json::from_slice::<Reply>(&body) else {
                    return false;
                };
                // One that comes too late answers nothing.
                if let Some(asked) = &state.asked
                    && (asked.session, asked.request) == (session, reply.request)
                {
                    let _ = asked.reply.send(reply.allowed);
                    state.asked = None;
                }
            }
            SAID => {
                let Ok(text) = String::from_utf8(body) else {
                    return false;
                };
                if state.active.as_ref().filter(own).is_some() && state.said.len() < CHAT_QUEUE {
                    state.said.push_back(text);
                }
            }
            END => {
                if let Some(active) = state.active.as_ref().filter(own) {
                    tracing::info!("the user ended the session");
                    active.stop.store(true, Ordering::Release);
                    active.end.end_locally();
                }
            }
            MEDIA => {
                if body != KEEPALIVE_MESSAGE
                    && let Some(active) = state.active.as_ref().filter(own)
                    && let Some(frames) = &active.frames
                    && frames.try_send(body).is_err()
                {
                    // A missing part would spoil what follows; the next whole picture mends it.
                    active
                        .companion
                        .send(MEDIA, &command_message(&Command::Keyframe));
                }
            }
            _ => return false,
        }
        true
    }

    fn companion(&self, target: Target) -> Result<Arc<Companion>, Error> {
        lock(&self.state)
            .companions
            .get(&target.session)
            .filter(|companion| companion.generation == target.generation)
            .cloned()
            .ok_or(Error::Target)
    }

    fn ask(&self, request: &ConsentRequest, stopped: &dyn Fn() -> bool) -> Result<Consent, Error> {
        let until = Instant::now() + request.timeout;
        let rights = request.rights;
        // There is no separate administrators' desktop here that could be asked for.
        if rights.uac || rights.mode != Mode::Normal {
            tracing::info!("only ordinary support is possible on Linux");
            return Ok(Consent::Unavailable);
        }
        self.observe(request.target)?;
        let companion = self.companion(request.target)?;
        let (reply, answered) = mpsc::channel();
        {
            let mut state = lock(&self.state);
            // While somebody helps, they could answer the window themselves.
            if state.active.is_some() || state.asked.is_some() {
                return Ok(Consent::Unavailable);
            }
            state.agreed = None;
            state.asked = Some(Asked {
                request: request.request,
                session: request.target.session,
                reply,
            });
        }
        let asked = companion.say(
            ASK,
            &Question {
                request: request.request,
                operator: request.operator_name.clone(),
                customer: request.customer_name.clone(),
                clipboard: rights.transfer.clipboard,
                upload: rights.transfer.upload,
                download: rights.transfer.download,
                seconds: request.timeout.as_secs(),
            },
        );
        let consent = loop {
            if !asked {
                break Consent::Unavailable;
            }
            if stopped() {
                break Consent::Cancelled;
            }
            if Instant::now() >= until + ANSWER_GRACE {
                break Consent::Expired;
            }
            match answered.recv_timeout(Duration::from_millis(100)) {
                Ok(Some(true)) => break Consent::Allowed,
                Ok(Some(false)) => break Consent::Declined,
                Ok(None) => break Consent::Expired,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break Consent::Unavailable,
            }
        };
        let mut state = lock(&self.state);
        state.asked = None;
        if consent == Consent::Allowed {
            state.agreed = Some((request.target.session, Instant::now()));
        } else {
            drop(state);
            companion.send(CLOSE, &[]);
        }
        Ok(consent)
    }

    /// Ends with the permission, or at once when the desktop is not the one that agreed.
    async fn supervise(self: Arc<Self>, lease: Lease, companion: Arc<Companion>) {
        let target = lease.target();
        let mut look = tokio::time::interval(LOOK);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = lease.ended() => break,
                _ = look.tick() => {}
            }
            let support = self.clone();
            let observed = tokio::task::spawn_blocking(move || support.observe(target)).await;
            let fits = match observed {
                Ok(Ok(observed)) => lease.capture(observed, Worker::User).is_ok(),
                _ => false,
            };
            if !fits {
                tracing::info!(lease = %lease.id(), "the desktop changed; the session ends");
                lease.cancellation().revoke();
                break;
            }
        }
        let ended = lock(&self.state).active.take();
        if let Some(active) = ended {
            active.stop.store(true, Ordering::Release);
        }
        let _ = tokio::task::spawn_blocking(move || companion.send(CLOSE, &[])).await;
        tracing::info!(lease = %lease.id(), "remote support ended");
    }

    fn connect(self: &Arc<Self>, offer: &str, relays: &[Relay]) -> Option<String> {
        let socket = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).ok()?;
        let allocation = udp_relay(relays).and_then(|relay| {
            allocate(&socket, &relay, Instant::now() + RELAY_WAIT)
                .inspect_err(|error| tracing::warn!(?error, "relay not allocated"))
                .ok()
        });
        let hosts = midas_agent_core::metrics::addresses();
        let hosts: Vec<IpAddr> = hosts.into_iter().filter(IpAddr::is_ipv4).collect();
        let Answered { answer, peer } = answer(
            offer,
            socket,
            &hosts,
            allocation,
            encoders(),
            Instant::now(),
        )
        .inspect_err(|error| tracing::warn!(?error, "the browser's offer was refused"))
        .ok()?;
        let mut transport = Transport::new(peer, Profile::Text, (1920, 1080), Instant::now());
        let (sender, frames) = mpsc::sync_channel(FRAMES);
        let (companion, stop, end) = {
            let mut state = lock(&self.state);
            let active = state.active.as_mut()?;
            if active.frames.is_some() || active.stop.load(Ordering::Acquire) {
                return None;
            }
            transport.allow_transfer(active.transfer);
            active.frames = Some(sender.clone());
            (
                active.companion.clone(),
                active.stop.clone(),
                active.end.clone(),
            )
        };
        let reports = self.reports.clone();
        std::thread::Builder::new()
            .name("support".into())
            .spawn(move || {
                let deliver = |command: Command| {
                    if command == Command::Sas {
                        let _ = sender.try_send(sas_result_message(false).to_vec());
                        return true;
                    }
                    companion.send(MEDIA, &command_message(&command))
                };
                run(transport, &frames, deliver, &stop, &reports);
                end.revoke();
            })
            .ok()?;
        Some(answer)
    }
}

/// The desktop a new connection belongs to. A user can name only a session of their own, and
/// being wrong about it only shows them their own other desktop.
fn recognise(stream: &mut UnixStream, desktops: &[Desktop]) -> io::Result<Desktop> {
    let user = account(stream)?;
    stream.set_read_timeout(Some(HELLO_TIMEOUT))?;
    let (kind, name) = receive(stream)?;
    stream.set_read_timeout(None)?;
    if kind != HELLO || name.len() > MAX_NAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    desktops
        .iter()
        .find(|desktop| desktop.user == user && desktop.name.as_bytes() == name)
        .cloned()
        .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
}

fn encoders() -> Vec<Encoder> {
    vec![Encoder {
        name: "OpenH264".into(),
        kind: Kind::Software,
        profiles: vec![H264::ConstrainedBaseline, H264::Baseline],
        limits: Limits::SOFTWARE,
    }]
}

/// The agent's side of remote support; a type of its own because the work needs the shared one.
pub struct Backend(pub Arc<Support>);

impl Support {
    fn observe(&self, target: Target) -> Result<Observation, Error> {
        let desktops = self.desktops().ok_or(Error::Target)?;
        // A locked desktop, and one behind another user's, belongs to nobody who could agree.
        let shown = desktops.iter().any(|(desktop, generation)| {
            desktop.session == target.session
                && *generation == target.generation
                && desktop.active
                && !desktop.locked
        });
        if !shown {
            return Err(Error::Target);
        }
        Ok(Observation {
            target,
            presence: Presence::Occupied,
            desktop: DesktopKind::User,
            desktop_epoch: target.generation,
        })
    }
}

impl Native for Backend {
    fn observe(&self, target: Target) -> Result<Observation, Error> {
        self.0.observe(target)
    }

    fn consent(&self, request: &ConsentRequest, stopped: &dyn Fn() -> bool) -> Consent {
        let answer = self.0.ask(request, stopped).unwrap_or(Consent::Unavailable);
        tracing::info!(request = %request.request, ?answer, "local consent answered");
        answer
    }

    fn activate(&self, lease: Lease) -> Result<(), Error> {
        let target = lease.target();
        lease.capture(self.0.observe(target)?, Worker::User)?;
        let companion = self.0.companion(target)?;
        {
            let mut state = lock(&self.0.state);
            let agreed = state.agreed.take().is_some_and(|(session, at)| {
                session == target.session && at.elapsed() < START_WAIT
            });
            if state.active.is_some() || !agreed || !lease.attended() {
                return Err(Error::Target);
            }
            state.said.clear();
            state.active = Some(Active {
                session: target.session,
                companion: companion.clone(),
                end: lease.cancellation(),
                transfer: lease.rights().transfer,
                stop: Arc::default(),
                frames: None,
            });
        }
        if !companion.send(BEGIN, &[]) {
            lock(&self.0.state).active = None;
            return Err(Error::Target);
        }
        tracing::info!(lease = %lease.id(), "remote support started");
        self.0
            .runtime
            .spawn(self.0.clone().supervise(lease, companion));
        Ok(())
    }

    fn media(&self, offer: &str, relays: &[Relay]) -> Result<String, Error> {
        self.0.connect(offer, relays).ok_or(Error::Target)
    }

    fn transfers(&self) -> Vec<Report> {
        lock(&self.0.reports).drain(..).collect()
    }

    fn chat(&self, text: &str) {
        let companion = lock(&self.0.state)
            .active
            .as_ref()
            .map(|active| active.companion.clone());
        if let Some(companion) = companion {
            companion.send(CHAT, text.as_bytes());
        }
    }

    fn chats(&self) -> Vec<String> {
        lock(&self.0.state).said.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use midas_agent_core::companion::introduce;

    use super::*;

    fn desktop(name: &str, user: u32) -> Desktop {
        Desktop {
            session: 2,
            name: name.into(),
            user,
            account: "anna".into(),
            display: ":0".into(),
            seat: "seat0".into(),
            since: "x".into(),
            active: true,
            locked: false,
        }
    }

    /// A yes, a no, a companion that leaves, and what is refused without asking anybody.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_user_of_the_desktop_decides() {
        let own = rustix::process::getuid().as_raw();
        let socket = std::env::temp_dir().join(format!("midas-{}.sock", Uuid::new_v4()));
        let locked = Arc::new(AtomicBool::new(false));
        let shown = locked.clone();
        let read = move || {
            Some(vec![Desktop {
                locked: shown.load(Ordering::Acquire),
                ..desktop("2", own)
            }])
        };
        let runtime = tokio::runtime::Handle::current();
        let support = open_at(&socket, Box::new(read), runtime).unwrap();
        let backend = Arc::new(Backend(support.clone()));
        assert!(
            support.sessions().unwrap().is_empty(),
            "nobody can be asked yet"
        );

        let mut companion = UnixStream::connect(&socket).unwrap();
        introduce(&mut companion, "2").unwrap();
        let session = loop {
            if let Some(session) = support.sessions().unwrap().pop() {
                break session;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let request = move |uac: bool| ConsentRequest {
            request: Uuid::new_v4(),
            target: Target {
                connection: midas_remote_auth::Connection {
                    tenant: Uuid::new_v4(),
                    device: Uuid::new_v4(),
                    id: Uuid::new_v4(),
                },
                session: session.id,
                generation: Uuid::from_slice(&session.generation).unwrap(),
            },
            operator: Uuid::new_v4(),
            operator_name: "Technician".into(),
            customer_name: "Customer".into(),
            rights: midas_remote_auth::Rights {
                mode: Mode::Normal,
                uac,
                transfer: Transfer::NONE,
            },
            timeout: Duration::from_secs(20),
        };
        let ask = |uac: bool| {
            let (backend, request) = (backend.clone(), request(uac));
            tokio::task::spawn_blocking(move || backend.consent(&request, &|| false))
        };
        let question = |companion: &mut UnixStream| {
            let (kind, body) = receive(companion).unwrap();
            assert_eq!(kind, ASK);
            serde_json::from_slice::<Question>(&body).unwrap()
        };
        let answer = |companion: &mut UnixStream, request: Uuid, allowed: Option<bool>| {
            let body = serde_json::to_vec(&Reply { request, allowed }).unwrap();
            send(companion, ANSWER, &body).unwrap();
        };

        let asked = ask(false);
        let shown = question(&mut companion);
        assert_eq!(
            (shown.operator.as_str(), shown.customer.as_str()),
            ("Technician", "Customer")
        );
        answer(&mut companion, Uuid::new_v4(), Some(true)); // Another question's yes counts for nothing.
        answer(&mut companion, shown.request, Some(false));
        assert_eq!(asked.await.unwrap(), Consent::Declined);
        assert_eq!(receive(&mut companion).unwrap().0, CLOSE);

        let asked = ask(false);
        let shown = question(&mut companion);
        answer(&mut companion, shown.request, Some(true));
        assert_eq!(asked.await.unwrap(), Consent::Allowed);

        assert_eq!(
            ask(true).await.unwrap(),
            Consent::Unavailable,
            "no administrators' desktop"
        );
        locked.store(true, Ordering::Release);
        assert_eq!(
            ask(false).await.unwrap(),
            Consent::Unavailable,
            "a locked desktop"
        );
        locked.store(false, Ordering::Release);

        let asked = ask(false);
        question(&mut companion);
        drop(companion);
        assert_eq!(
            asked.await.unwrap(),
            Consent::Unavailable,
            "the window is gone"
        );
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn a_companion_is_taken_only_for_a_session_of_its_own_user() {
        let own = rustix::process::getuid().as_raw();
        let ask = |name: &str, desktops: &[Desktop]| {
            let (mut service, mut companion) = UnixStream::pair().unwrap();
            introduce(&mut companion, name).unwrap();
            recognise(&mut service, desktops)
        };
        let desktops = [desktop("2", own), desktop("3", own + 1)];
        assert_eq!(ask("2", &desktops).unwrap(), desktops[0]);
        for name in ["3", "4", ""] {
            let error = ask(name, &desktops).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{name}");
        }
        assert!(ask(&"2".repeat(40), &desktops).is_err());
    }
}
