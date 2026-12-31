//! Support without installation: one program, one window with a code, and the user's own rights.
//! Everything it knows lives in its memory. Closing the window ends the session and takes back
//! what the server gave it.

use std::{
    collections::VecDeque,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc as blocking,
    },
    time::{Duration, Instant},
};

use midas_agent_core::{
    connection::{Settings, run as connect},
    enrollment::{Identity, Server, device_identity},
    media::{
        adapt::{Limits, Profile},
        capture::Rect,
        codec::{Encoder, Kind, Profile as H264Profile},
        input::Held,
        link::{Command, sas_result_message, sound_message, transfer_reply_message},
        peer::{Answered, answer},
        run::{Reports, run as serve_browser},
        session::Transport,
        transfer::Report,
        turn::{allocate, udp_relay},
    },
    quick,
    remote::{
        Cancellation, Consent, ConsentRequest, DesktopKind, Lease, Observation, Presence, Worker,
        transport::{Backend, Native, Relay},
    },
};
use midas_protocol::{
    enrollment::PollAnswer,
    quick::{Agents, Started, server_of},
    sessions::{OsSession, Presence as WirePresence},
};
use midas_remote_auth::{Error, Mode, Target, Transfer};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, S_OK, WPARAM},
    Globalization::GetUserDefaultUILanguage,
    System::{RemoteDesktop::ProcessIdToSessionId, Threading::GetCurrentProcessId},
    UI::{
        Controls::{
            TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TD_INFORMATION_ICON, TDE_CONTENT,
            TDE_MAIN_INSTRUCTION, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER,
            TDF_CAN_BE_MINIMIZED, TDM_SET_ELEMENT_TEXT, TDN_TIMER, TaskDialogIndirect,
        },
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::SendMessageW,
    },
};

use super::{
    consent::{self, Controls},
    indicator, network,
    remote_ipc::media::{capture, inject, release, transfers},
    wide,
};
use crate::consent::{Answer, Question};

const TIMEOUT: Duration = Duration::from_secs(15);
const ASK_EVERY: Duration = Duration::from_secs(2);
/// Between the user's yes and the session it was for.
const START_WAIT: Duration = Duration::from_secs(30);
const RELAY_WAIT: Duration = Duration::from_secs(3);
const LANG_HUNGARIAN: u16 = 0x0e;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

struct Active {
    end: Cancellation,
    stop: Arc<AtomicBool>,
    window: Arc<AtomicIsize>,
    transfer: Transfer,
    served: bool,
}

/// This process as the device: it asks, shows, types and stops by itself.
struct Desk {
    session: u32,
    generation: Uuid,
    runtime: tokio::runtime::Handle,
    /// The question answered with yes last, and when.
    agreed: Mutex<Option<(Question, Instant)>>,
    active: Mutex<Option<Active>>,
    reports: Reports,
    said: Mutex<VecDeque<String>>,
    /// The program is being closed.
    closing: Arc<AtomicBool>,
}

fn own_session() -> io::Result<u32> {
    let mut session = 0;
    // SAFETY: asks about this process; the output is valid.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(session)
}

impl Desk {
    fn new(runtime: tokio::runtime::Handle) -> io::Result<Self> {
        Ok(Self {
            session: own_session()?,
            generation: Uuid::new_v4(),
            runtime,
            agreed: Mutex::default(),
            active: Mutex::default(),
            reports: Reports::default(),
            said: Mutex::default(),
            closing: Arc::default(),
        })
    }

    fn listed(&self) -> OsSession {
        OsSession {
            id: self.session,
            generation: self.generation.as_bytes().to_vec(),
            presence: WirePresence::Occupied as i32,
            station: "Console".into(),
            account: std::env::var("USERNAME").unwrap_or_default(),
            console: true,
            locked: None,
        }
    }

    fn stop(&self) {
        self.closing.store(true, Ordering::Release);
        if let Some(active) = &*lock(&self.active) {
            active.stop.store(true, Ordering::Release);
            active.end.end_locally();
        }
    }
}

/// A type of its own, because the work needs the shared one.
struct Program(Arc<Desk>);

impl Native for Program {
    fn observe(&self, target: Target) -> Result<Observation, Error> {
        let desk = &self.0;
        if target.session != desk.session
            || target.generation != desk.generation
            || desk.closing.load(Ordering::Acquire)
        {
            return Err(Error::Target);
        }
        Ok(Observation {
            target,
            presence: Presence::Occupied,
            desktop: DesktopKind::User,
            desktop_epoch: desk.generation,
        })
    }

    fn consent(&self, request: &ConsentRequest, stopped: &dyn Fn() -> bool) -> Consent {
        let desk = &self.0;
        let rights = request.rights;
        // Without installation there are no rights but the user's own.
        if rights.uac
            || rights.mode != Mode::Normal
            || self.observe(request.target).is_err()
            || lock(&desk.active).is_some()
        {
            return Consent::Unavailable;
        }
        let question = Question {
            request: request.request,
            operator: request.operator_name.clone(),
            customer: request.customer_name.clone(),
            administrative: false,
            uac: false,
            transfer: rights.transfer,
            seconds: request.timeout.as_secs() as u32,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (asked, cancelled) = (question.clone(), cancel.clone());
        let window = std::thread::spawn(move || consent::ask_until(&asked, &cancelled));
        while !window.is_finished() {
            if stopped() || desk.closing.load(Ordering::Acquire) {
                cancel.store(true, Ordering::Release);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let given = window.join();
        if cancel.load(Ordering::Acquire) {
            return Consent::Cancelled;
        }
        match given {
            Ok(Ok(Answer::Allow)) => {
                *lock(&desk.agreed) = Some((question, Instant::now()));
                Consent::Allowed
            }
            Ok(Ok(Answer::Decline)) => Consent::Declined,
            Ok(Ok(Answer::Expired)) => Consent::Expired,
            _ => Consent::Unavailable,
        }
    }

    fn activate(&self, lease: Lease) -> Result<(), Error> {
        let desk = self.0.clone();
        lease.capture(self.observe(lease.target())?, Worker::User)?;
        let (question, _) = lock(&desk.agreed)
            .take()
            .filter(|(_, at)| at.elapsed() < START_WAIT)
            .ok_or(Error::ConsentRequired)?;
        let (end, stop) = (lease.cancellation(), Arc::new(AtomicBool::new(false)));
        let window = Arc::new(AtomicIsize::new(0));
        {
            let mut active = lock(&desk.active);
            if active.is_some() || !lease.attended() {
                return Err(Error::Target);
            }
            lock(&desk.said).clear();
            *active = Some(Active {
                end: end.clone(),
                stop: stop.clone(),
                window: window.clone(),
                transfer: lease.rights().transfer,
                served: false,
            });
        }
        let shown = window.clone();
        std::thread::spawn(move || {
            // Nobody may be watched without the window that says so and ends it.
            if !matches!(indicator::indicate(&question, &shown), Ok(false)) {
                stop.store(true, Ordering::Release);
                end.end_locally();
            }
        });
        let runtime = desk.runtime.clone();
        runtime.spawn(async move {
            lease.ended().await;
            if let Some(active) = lock(&desk.active).take() {
                active.stop.store(true, Ordering::Release);
            }
            indicator::dismiss(&window);
        });
        Ok(())
    }

    fn media(&self, offer: &str, relays: &[Relay]) -> Result<String, Error> {
        let desk = &self.0;
        let socket = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .map_err(|_| Error::Target)?;
        let relay = udp_relay(relays)
            .and_then(|relay| allocate(&socket, &relay, Instant::now() + RELAY_WAIT).ok());
        let hosts: Vec<IpAddr> = network::local_addresses()
            .unwrap_or_default()
            .into_iter()
            .filter(IpAddr::is_ipv4)
            .collect();
        let encoders = vec![Encoder {
            name: "Media Foundation H.264".into(),
            kind: Kind::Software,
            profiles: vec![H264Profile::ConstrainedBaseline, H264Profile::Baseline],
            limits: Limits::SOFTWARE,
        }];
        let Answered { answer, peer } =
            answer(offer, socket, &hosts, relay, encoders, Instant::now())
                .map_err(|_| Error::Target)?;
        let mut transport = Transport::new(peer, Profile::Text, (1920, 1080), Instant::now());
        let (stop, end) = {
            let mut active = lock(&desk.active);
            let active = active.as_mut().ok_or(Error::Target)?;
            if active.served || active.stop.load(Ordering::Acquire) {
                return Err(Error::Target);
            }
            active.served = true;
            transport.allow_transfer(active.transfer);
            (active.stop.clone(), active.end.clone())
        };
        let reports = desk.reports.clone();
        std::thread::spawn(move || {
            serve(transport, &stop, &reports);
            end.revoke();
        });
        Ok(answer)
    }

    fn audio(&self) -> bool {
        true
    }

    fn transfers(&self) -> Vec<Report> {
        lock(&self.0.reports).drain(..).collect()
    }

    fn chat(&self, text: &str) {
        if let Some(active) = &*lock(&self.0.active) {
            indicator::deliver(&active.window, text.to_owned());
        }
    }

    fn chats(&self) -> Vec<String> {
        lock(&self.0.said).extend(indicator::said());
        lock(&self.0.said).drain(..).collect()
    }
}

/// The browser on one side, this desktop on the other, until `stop` or the browser's end.
fn serve(transport: Transport, stop: &AtomicBool, reports: &Reports) {
    let (sender, frames) = blocking::sync_channel::<Vec<u8>>(64);
    let (commands, received) = blocking::channel();
    let (pictures, mut taken) = mpsc::channel::<Vec<Vec<u8>>>(2);
    let view: Arc<Mutex<Option<Rect>>> = Arc::default();
    let shown = view.clone();
    let capturing = std::thread::spawn(move || {
        if let Err(error) = capture(received, pictures, shown) {
            tracing::warn!(%error, "the picture stopped");
        }
    });
    let forward = sender.clone();
    std::thread::spawn(move || {
        while let Some(messages) = taken.blocking_recv() {
            for message in messages {
                if forward.send(message).is_err() {
                    return;
                }
            }
        }
    });
    let mut held = Held::default();
    let mut files: Option<blocking::Sender<Vec<u8>>> = None;
    let mut sound: Option<super::audio::Listening> = None;
    let deliver = |command: Command| {
        match command {
            Command::Input(input) => inject(&mut held, input, &view),
            Command::Release => release(&mut held),
            Command::Transfer(request) => {
                let files = files.get_or_insert_with(|| {
                    let (replies, mut given) = mpsc::channel::<Vec<u8>>(64);
                    let forward = sender.clone();
                    std::thread::spawn(move || {
                        while let Some(reply) = given.blocking_recv() {
                            if forward.send(transfer_reply_message(&reply)).is_err() {
                                return;
                            }
                        }
                    });
                    transfers(replies)
                });
                let _ = files.send(request);
            }
            Command::Listen(on) => {
                sound = on.then(|| {
                    let (packets, mut played) = mpsc::channel::<Vec<u8>>(16);
                    let forward = sender.clone();
                    std::thread::spawn(move || {
                        while let Some(packet) = played.blocking_recv() {
                            if forward.send(sound_message(&packet)).is_err() {
                                return;
                            }
                        }
                    });
                    super::audio::listen(packets)
                });
            }
            Command::Sas => {
                let _ = sender.try_send(sas_result_message(false).to_vec());
            }
            command => return commands.send(command).is_ok(),
        }
        true
    };
    serve_browser(transport, &frames, deliver, stop, reports);
    release(&mut held);
    let _ = commands.send(Command::Stop);
    drop((commands, frames));
    let _ = capturing.join();
}

/// What the window says, in the user's language.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Asking,
    Code { code: String, minutes: u32 },
    TakenIn,
    Failed(Trouble),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    /// The file's name does not say which server it belongs to.
    Name,
    Unreachable,
    /// The server does not offer this, or has too many asking.
    Refused,
    Expired,
}

fn words(step: &Step, server: &str, hungarian: bool) -> (String, String) {
    let place = if hungarian {
        format!("Szerver: {server}")
    } else {
        format!("Server: {server}")
    };
    let (head, body) = match (step, hungarian) {
        (Step::Asking, true) => (
            "Kapcsolódás…".to_owned(),
            "A program kódot kér a szervertől.",
        ),
        (Step::Asking, false) => (
            "Connecting…".to_owned(),
            "The program asks the server for a code.",
        ),
        (Step::Code { code, .. }, _) => {
            let spaced = [&code[..3], &code[3..6], &code[6..]].join(" ");
            let body = if hungarian {
                "Ezt a kódot mondd el a technikusnak. Csak annak add meg, akit te hívtál fel, vagy akit ismersz. A kód tíz percig érvényes."
            } else {
                "Tell this code to the technician. Give it only to somebody you called or know. The code is valid for ten minutes."
            };
            (spaced, body)
        }
        (Step::TakenIn, true) => (
            "A technikus megkapta a kódot".to_owned(),
            "Mielőtt bármit látna, egy ablak megkérdez téged. A Windows rendszergazdai engedélykéréseit a technikus nem látja és nem kezelheti. Ha ezt az ablakot bezárod, a kapcsolat azonnal megszűnik.",
        ),
        (Step::TakenIn, false) => (
            "The technician has the code".to_owned(),
            "A window will ask you before they can see anything. The technician can neither see nor handle Windows administrator prompts. Closing this window ends the connection at once.",
        ),
        (Step::Failed(Trouble::Name), true) => (
            "Ezt a programot újra le kell tölteni".to_owned(),
            "A fájl nevéből derül ki, melyik szerverhez tartozik. Töltsd le újra a technikustól kapott címről, és ne nevezd át.",
        ),
        (Step::Failed(Trouble::Name), false) => (
            "This program has to be downloaded again".to_owned(),
            "The name of the file says which server it belongs to. Download it again from the address the technician gave you, and do not rename it.",
        ),
        (Step::Failed(Trouble::Unreachable), true) => (
            "A szerver nem érhető el".to_owned(),
            "Ellenőrizd az internetkapcsolatot, majd indítsd el újra a programot.",
        ),
        (Step::Failed(Trouble::Unreachable), false) => (
            "The server cannot be reached".to_owned(),
            "Check the internet connection, then start the program again.",
        ),
        (Step::Failed(Trouble::Refused), true) => (
            "A szerver most nem ad kódot".to_owned(),
            "Próbáld újra néhány perc múlva, vagy szólj a technikusnak.",
        ),
        (Step::Failed(Trouble::Refused), false) => (
            "The server gives no code now".to_owned(),
            "Try again in a few minutes, or tell the technician.",
        ),
        (Step::Failed(Trouble::Expired), true) => (
            "A segítségnyújtás véget ért".to_owned(),
            "A kód lejárt, vagy a technikus lezárta a kapcsolatot. Új kódhoz indítsd el újra a programot.",
        ),
        (Step::Failed(Trouble::Expired), false) => (
            "The support has ended".to_owned(),
            "The code has expired, or the technician closed the connection. Start the program again for a new code.",
        ),
    };
    (head, format!("{body}\n\n{place}"))
}

struct Shown {
    steps: watch::Receiver<Step>,
    server: String,
    hungarian: bool,
}

unsafe extern "system" fn callback(
    window: HWND,
    message: u32,
    _: WPARAM,
    _: LPARAM,
    data: isize,
) -> i32 {
    // SAFETY: `data` is the `Shown` that `show` owns for the whole call, and the dialog calls back
    // only on that thread.
    let shown = unsafe { &mut *(data as *mut Shown) };
    if message as i32 == TDN_TIMER && shown.steps.has_changed().unwrap_or(false) {
        let (head, body) = words(
            &shown.steps.borrow_and_update(),
            &shown.server,
            shown.hungarian,
        );
        for (element, text) in [(TDE_MAIN_INSTRUCTION, head), (TDE_CONTENT, body)] {
            let text = wide(&text);
            // SAFETY: the live dialog copies the text during the call.
            unsafe {
                SendMessageW(
                    window,
                    TDM_SET_ELEMENT_TEXT as u32,
                    element as usize,
                    text.as_ptr() as isize,
                )
            };
        }
    }
    S_OK
}

/// The program's window, until the user closes it.
fn show(steps: watch::Receiver<Step>, server: String) -> io::Result<()> {
    // SAFETY: changes the DPI awareness of the calling thread only.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let _controls = Controls::activate()?;
    // SAFETY: a plain query of the user's interface language.
    let hungarian = unsafe { GetUserDefaultUILanguage() } & 0x3ff == LANG_HUNGARIAN;
    let mut shown = Shown {
        steps,
        server,
        hungarian,
    };
    let (head, body) = words(&shown.steps.borrow_and_update(), &shown.server, hungarian);
    let title = wide(if hungarian {
        "MIDAS gyorssegítség"
    } else {
        "MIDAS quick support"
    });
    let (head, body) = (wide(&head), wide(&body));
    let leave = wide(if hungarian { "Kilépés" } else { "Exit" });
    let buttons = [TASKDIALOG_BUTTON {
        nButtonID: consent::DECLINE,
        pszButtonText: leave.as_ptr(),
    }];
    let mut config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER | TDF_CAN_BE_MINIMIZED,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: head.as_ptr(),
        pszContent: body.as_ptr(),
        cButtons: 1,
        pButtons: buttons.as_ptr(),
        pfCallback: Some(callback),
        ..Default::default()
    };
    config.Anonymous1.pszMainIcon = TD_INFORMATION_ICON;
    config.lpCallbackData = &raw mut shown as isize;
    // SAFETY: every text, the button and the state outlive this modal call; the callback only
    // touches the state on this thread.
    let result = unsafe {
        TaskDialogIndirect(
            &config,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    match result {
        0.. => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

/// From the first question to the end of the connection; `closed` turns true with the window.
async fn work(
    server: Server,
    roots: rustls::RootCertStore,
    desk: Arc<Desk>,
    steps: watch::Sender<Step>,
    mut closed: watch::Receiver<bool>,
) {
    let fail = |trouble| {
        steps.send_replace(Step::Failed(trouble));
    };
    let Ok(identity) = Identity::generate() else {
        return fail(Trouble::Refused);
    };
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".into());
    use midas_agent_core::enrollment::EnrollError;
    let started = match quick::start(&server, &identity, &computer).await {
        Ok(started) => started,
        Err(EnrollError::Unreachable) => return fail(Trouble::Unreachable),
        Err(_) => return fail(Trouble::Refused),
    };
    steps.send_replace(Step::Code {
        code: started.code.clone(),
        minutes: started.minutes,
    });
    tokio::select! {
        () = helped(&server, roots, &identity, &started, desk, &steps, closed.clone()) => {
            fail(Trouble::Expired);
        }
        _ = closed.wait_for(|closed| *closed) => {}
    }
    // Whatever happened, the server forgets this program.
    let _ = quick::end(&server, &started).await;
}

async fn helped(
    server: &Server,
    roots: rustls::RootCertStore,
    identity: &Identity,
    started: &Started,
    desk: Arc<Desk>,
    steps: &watch::Sender<Step>,
    closed: watch::Receiver<bool>,
) {
    use midas_agent_core::enrollment::EnrollError;
    let certificate = loop {
        tokio::time::sleep(ASK_EVERY).await;
        match quick::poll(server, started).await {
            Ok(PollAnswer::Issued(issued)) => break issued.certificate,
            Ok(PollAnswer::Pending) | Err(EnrollError::Unreachable | EnrollError::Unavailable) => {}
            Err(_) => return,
        }
    };
    let Some((tenant, device)) = device_identity(&certificate) else {
        return;
    };
    let (Ok(tls), Ok(backend)) = (
        identity.client_config(roots, &certificate),
        Backend::new(tenant, device, Arc::new(Program(desk.clone()))),
    ) else {
        return;
    };
    steps.send_replace(Step::TakenIn);
    let Agents { host, port } = started.agents.clone();
    let settings = Settings {
        remote: Some(backend),
        sessions: Some(midas_agent_core::sessions::Probe::new(Arc::new(
            move || Some(vec![desk.listed()]),
        ))),
        capabilities: vec![midas_protocol::sessions::CAPABILITY.into()],
        ..Settings::new(host, port, tls, "windows")
    };
    let (status, _) =
        watch::channel(midas_agent_core::connection::Status::Connecting { attempt: 0 });
    let connected = connect(settings, status, closed);
    // The server ends it by taking the certificate back; only asking shows that.
    let taken_back = async {
        loop {
            tokio::time::sleep(ASK_EVERY * 5).await;
            if matches!(
                quick::poll(server, started).await,
                Err(EnrollError::Rejected)
            ) {
                return;
            }
        }
    };
    tokio::select! {
        () = connected => {}
        () = taken_back => {}
    }
}

/// The program from start to end; `ca` is for a server whose certificate has a private root.
pub fn run(ca: Option<&Path>) -> io::Result<()> {
    let file = std::env::current_exe()?;
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    run_as(&name, ca)
}

fn run_as(name: &str, ca: Option<&Path>) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let (steps, seen) = watch::channel(Step::Asking);
    let (close, closed) = watch::channel(false);
    let desk = Arc::new(Desk::new(runtime.handle().clone())?);
    let Some((host, port)) = server_of(name) else {
        steps.send_replace(Step::Failed(Trouble::Name));
        return show(seen, "–".into());
    };
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(ca) = ca {
        use rustls::pki_types::{CertificateDer, pem::PemObject};
        let certificate = CertificateDer::from_pem_file(ca).map_err(io::Error::other)?;
        roots.add(certificate).map_err(io::Error::other)?;
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_root_certificates(roots.clone())
        .with_no_client_auth();
    let server = Server {
        host: host.clone(),
        port,
        tls: Arc::new(tls),
        timeout: TIMEOUT,
    };
    let working = runtime.spawn(work(server, roots, desk.clone(), steps, closed));
    let result = show(seen, host);
    desk.stop();
    close.send_replace(true);
    // Time to tell the server; without it the server notices by itself.
    runtime.block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(5), working).await;
    });
    runtime.shutdown_timeout(Duration::from_secs(2));
    result
}

#[cfg(test)]
mod tests {
    use midas_agent_core::media::testing::{connect as browse, software};
    use midas_remote_auth::{Connection, Rights};

    use super::*;
    use crate::win::capture::Duplicator;
    use midas_agent_core::media::capture::Selection;

    #[test]
    fn the_window_names_the_server_in_every_step() {
        let steps = [
            Step::Asking,
            Step::Code {
                code: "123456789".into(),
                minutes: 10,
            },
            Step::TakenIn,
            Step::Failed(Trouble::Name),
            Step::Failed(Trouble::Unreachable),
            Step::Failed(Trouble::Refused),
            Step::Failed(Trouble::Expired),
        ];
        for hungarian in [true, false] {
            for step in &steps {
                let (head, body) = words(step, "help.example.com", hungarian);
                assert!(
                    !head.is_empty() && body.contains("help.example.com"),
                    "{step:?}"
                );
            }
        }
        assert_eq!(words(&steps[1], "", true).0, "123 456 789");
    }

    #[tokio::test]
    async fn only_this_programs_own_desktop_and_ordinary_help_are_offered() {
        let desk = Arc::new(Desk::new(tokio::runtime::Handle::current()).unwrap());
        let program = Program(desk.clone());
        let target = Target {
            connection: Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            },
            session: desk.session,
            generation: desk.generation,
        };
        assert!(midas_protocol::sessions::valid_sessions(&[desk.listed()]));
        assert!(program.observe(target).is_ok());
        let other = Target {
            generation: Uuid::new_v4(),
            ..target
        };
        assert!(program.observe(other).is_err());
        for (mode, uac) in [(Mode::Administrative, false), (Mode::Normal, true)] {
            let request = ConsentRequest {
                request: Uuid::new_v4(),
                target,
                operator: Uuid::new_v4(),
                operator_name: "Technician".into(),
                customer_name: "Customer".into(),
                rights: Rights {
                    mode,
                    uac,
                    transfer: Transfer::NONE,
                },
                timeout: Duration::from_secs(10),
            };
            assert_eq!(program.consent(&request, &|| false), Consent::Unavailable);
        }
        desk.stop();
        assert!(
            program.observe(target).is_err(),
            "nothing starts while it closes"
        );
    }

    /// The whole way of the picture inside this one process. The files and the input take the
    /// same way back as with the installed agent, whose tests cover them.
    #[test]
    fn a_browser_sees_the_screen_until_the_program_stops() {
        // Remote and service sessions often have no desktop that can be duplicated.
        let shown = Duplicator::open(&Selection::Combined)
            .and_then(|mut screen| Ok(screen.capture(Duration::from_secs(2))?.is_some()));
        if !matches!(shown, Ok(true)) {
            eprintln!("skipped: no picture of this desktop: {shown:?}");
            return;
        }
        let (mut browser, peer, _) = browse(software());
        let transport = Transport::new(peer, Profile::Text, (1280, 800), Instant::now());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let running = std::thread::spawn(move || serve(transport, &stopped, &Reports::default()));
        let until = Instant::now() + Duration::from_secs(20);
        while browser.frames.is_empty() {
            assert!(Instant::now() < until, "no picture: {:?}", browser.messages);
            browser.step();
        }
        let picture = &browser.frames[0];
        let holds = |part: u8| {
            picture
                .windows(4)
                .any(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 0x1f == part)
        };
        assert!(holds(7) && holds(5), "the first picture stands by itself");
        stop.store(true, Ordering::Release);
        running.join().unwrap();
    }
}
