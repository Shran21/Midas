//! Started with a user's desktop and with nothing but that user's rights. It waits for the
//! agent's service to ask; the user decides, and can end everything at any moment.

#[cfg(unix)]
mod encode;
#[cfg(unix)]
mod portal;
#[cfg(unix)]
mod screen;
#[cfg(unix)]
mod window;
#[cfg(unix)]
mod worker;
#[cfg(unix)]
mod x11;

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    unix::main()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("this program is for Linux desktops");
}

#[cfg(unix)]
mod unix {
    use std::{
        io,
        os::unix::net::UnixStream,
        path::Path,
        process::ExitCode,
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    use midas_agent_core::companion::{
        ANSWER, ASK, BEGIN, CHAT, CLOSE, END, FOLDER, MEDIA, Reply, SAID, SOCKET, introduce,
        is_service, receive,
    };

    use crate::{
        encode,
        window::{self, Deed, Notice},
        worker::{Session, Writer, write},
    };

    /// The service may start later than the desktop, or start again.
    const AGAIN: Duration = Duration::from_secs(10);

    pub fn main() -> ExitCode {
        if std::env::args().any(|argument| argument == "--version") {
            println!("midas-agent-desktop {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        let Ok(session) = std::env::var("XDG_SESSION_ID") else {
            eprintln!("this has to be started with a desktop session");
            return ExitCode::FAILURE;
        };
        if !encode::available(wayland()) {
            eprintln!(
                "GStreamer lacks an H.264 encoder or PipeWire here, so this desktop cannot be supported"
            );
            return ExitCode::FAILURE;
        }
        let (notices, shown) = mpsc::channel();
        let (deeds, done) = mpsc::channel();
        let done = Arc::new(Mutex::new(done));
        std::thread::spawn(move || {
            loop {
                if let Err(error) = serve(&session, &notices, &done)
                    && error.kind() != io::ErrorKind::NotFound
                {
                    eprintln!("no connection to the agent: {error}");
                }
                // Whatever was asked or allowed belonged to the connection that is gone.
                if notices.send(Notice::Close).is_err() {
                    return;
                }
                std::thread::sleep(AGAIN);
            }
        });
        match window::run(shown, deeds) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("no windows can be shown: {error}");
                ExitCode::FAILURE
            }
        }
    }

    fn wayland() -> bool {
        std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland")
    }

    fn serve(
        session: &str,
        notices: &mpsc::Sender<Notice>,
        done: &Arc<Mutex<mpsc::Receiver<Deed>>>,
    ) -> io::Result<()> {
        let mut stream = UnixStream::connect(SOCKET)?;
        if !is_service(&stream, Path::new(FOLDER))? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        introduce(&mut stream, session)?;
        let writer: Writer = Arc::new(Mutex::new(stream.try_clone()?));
        let (stop, stopped) = mpsc::channel::<()>();
        let (told, waiting) = (writer.clone(), done.clone());
        let deeds = std::thread::spawn(move || {
            let done = waiting.lock().unwrap_or_else(|e| e.into_inner());
            while let Err(mpsc::TryRecvError::Empty) = stopped.try_recv() {
                let sent = match done.recv_timeout(Duration::from_millis(200)) {
                    Ok(Deed::Answer(request, allowed)) => {
                        serde_json::to_vec(&Reply { request, allowed })
                            .map_err(io::Error::other)
                            .and_then(|body| write(&told, ANSWER, &body))
                    }
                    Ok(Deed::Said(text)) => write(&told, SAID, text.as_bytes()),
                    Ok(Deed::End) => write(&told, END, &[]),
                    Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                };
                if sent.is_err() {
                    return;
                }
            }
        });
        let result = listen(&mut stream, &writer, notices);
        drop(stop);
        let _ = deeds.join();
        result
    }

    fn listen(
        stream: &mut UnixStream,
        writer: &Writer,
        notices: &mpsc::Sender<Notice>,
    ) -> io::Result<()> {
        let mut session: Option<Session> = None;
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        loop {
            let (kind, body) = receive(stream)?;
            let notice = match kind {
                ASK => Notice::Ask(serde_json::from_slice(&body)?),
                BEGIN => {
                    session = Some(Session::begin(writer.clone(), wayland())?);
                    Notice::Begin
                }
                CHAT => Notice::Chat(String::from_utf8(body).map_err(|_| invalid())?),
                CLOSE => {
                    session = None;
                    Notice::Close
                }
                MEDIA => {
                    // What was still on its way when the session ended means nothing.
                    if let Some(session) = &mut session
                        && !session.take(&body)
                    {
                        return Err(invalid());
                    }
                    continue;
                }
                _ => return Err(invalid()),
            };
            if notices.send(notice).is_err() {
                return Ok(());
            }
        }
    }
}
