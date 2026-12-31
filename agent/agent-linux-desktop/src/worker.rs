//! One session: pictures out, input in, from the service's word to begin until its word to stop.

use std::{
    io,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use midas_agent_core::{
    companion::{END, MEDIA, send},
    media::{
        adapt::Settings,
        capture::{Rect, Selection, view},
        encoding::{Encoding, keep_attached, report},
        input::Held,
        link::{Command, Input, KEEPALIVE_MESSAGE, monitors_message, read_command},
    },
};

use crate::{
    encode::Encoder,
    portal,
    screen::{Eyes, Hands},
    x11::Screen,
};

pub type Writer = Arc<Mutex<UnixStream>>;

/// Before trying again after the screen changed under a capture.
const RETRY: Duration = Duration::from_millis(500);
/// How often the monitors are looked at again.
const LOOK: Duration = Duration::from_secs(2);
const KEEPALIVE: Duration = Duration::from_secs(1);

fn failed(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn write(writer: &Writer, kind: u8, body: &[u8]) -> io::Result<()> {
    send(
        &mut *writer.lock().unwrap_or_else(|e| e.into_inner()),
        kind,
        body,
    )
}

/// Ends when it is dropped: nothing is seen or typed after that.
pub struct Session {
    /// Not there yet while a Wayland desktop still asks its user what to share.
    hands: Arc<Mutex<Option<Box<dyn Hands>>>>,
    stop: Arc<AtomicBool>,
    held: Held,
    /// What the technician sees now; input for anything else has no place to go.
    shown: Arc<Mutex<Option<Rect>>>,
    commands: Option<Sender<Command>>,
    capture: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn begin(writer: Writer, wayland: bool) -> io::Result<Self> {
        let hands: Arc<Mutex<Option<Box<dyn Hands>>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (offered, stopped) = (hands.clone(), stop.clone());
        let (commands, received) = mpsc::channel();
        let shown: Arc<Mutex<Option<Rect>>> = Arc::default();
        let place = shown.clone();
        let capture = std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                let result = show(wayland, &offered, &stopped, &received, &writer, &place);
                *offered.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if let Err(error) = result {
                    eprintln!("the picture stopped: {error}");
                    // Without a picture there is no session either.
                    let _ = write(&writer, END, &[]);
                }
            })?;
        Ok(Self {
            hands,
            stop,
            held: Held::default(),
            shown,
            commands: Some(commands),
            capture: Some(capture),
        })
    }

    /// A message of the media link; false for one that is not known.
    pub fn take(&mut self, message: &[u8]) -> bool {
        let Some(command) = read_command(message) else {
            return message == KEEPALIVE_MESSAGE;
        };
        match command {
            Command::Input(input) => self.input(input),
            Command::Release => self.release(),
            // Nothing here opens files or the clipboard to the technician yet.
            Command::Sas | Command::Transfer(_) | Command::Listen(_) | Command::Watch => {}
            command => {
                if let Some(commands) = &self.commands {
                    let _ = commands.send(command);
                }
            }
        }
        true
    }

    fn input(&mut self, input: Input) {
        let Some(view) = *self.shown.lock().unwrap_or_else(|e| e.into_inner()) else {
            return;
        };
        let events = match input {
            Input::Pointer {
                x,
                y,
                buttons,
                modifiers,
            } => {
                let place = (view.x, view.y, view.width, view.height);
                self.held.pointer(x, y, buttons, modifiers, place)
            }
            Input::Wheel { dx, dy } => vec![self.held.wheel(dx, dy)],
            Input::Key { code, down } => self.held.key(&code, down).into_iter().collect(),
            Input::Text { text } => self.held.text(&text),
        };
        let mut hands = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hands) = hands.as_mut()
            && let Err(error) = hands.act(&events)
        {
            eprintln!("input was not typed: {error}");
        }
    }

    fn release(&mut self) {
        let _ = self.held.release();
        if let Some(hands) = self
            .hands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = hands.release();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.release();
        self.commands = None;
        if let Some(capture) = self.capture.take() {
            let _ = capture.join();
        }
    }
}

fn select(chosen: Option<String>) -> Selection {
    chosen.map_or(Selection::Combined, Selection::Monitor)
}

fn show(
    wayland: bool,
    offered: &Mutex<Option<Box<dyn Hands>>>,
    stop: &AtomicBool,
    commands: &Receiver<Command>,
    writer: &Writer,
    shown: &Mutex<Option<Rect>>,
) -> io::Result<()> {
    let offer = |hands: Box<dyn Hands>| {
        *offered.lock().unwrap_or_else(|e| e.into_inner()) = Some(hands);
    };
    if wayland {
        let (mut eyes, hands) = portal::open(stop).map_err(failed)?;
        offer(Box::new(hands));
        stream(&mut eyes, commands, writer, shown)
    } else {
        let mut eyes = Screen::open().map_err(failed)?;
        offer(Box::new(Screen::open().map_err(failed)?));
        stream(&mut eyes, commands, writer, shown)
    }
}

fn stream(
    screen: &mut dyn Eyes,
    commands: &Receiver<Command>,
    writer: &Writer,
    shown: &Mutex<Option<Rect>>,
) -> io::Result<()> {
    let show = |view| *shown.lock().unwrap_or_else(|e| e.into_inner()) = view;
    let mut selection = Selection::Combined;
    let settings: Settings = loop {
        match commands.recv() {
            Ok(Command::Settings(settings)) => break settings,
            Ok(Command::Monitor(chosen)) => selection = select(chosen),
            Ok(Command::Stop) | Err(_) => return Ok(()),
            Ok(_) => {}
        }
    };
    let mut encoding = Encoding::<Encoder>::new(settings);
    let mut told = None;
    let mut looked: Option<Instant> = None;
    let mut area: Option<Rect> = None;
    let mut last = None;
    let mut sent = Instant::now();
    loop {
        let started = Instant::now();
        loop {
            match commands.try_recv() {
                Ok(Command::Monitor(chosen)) => {
                    selection = select(chosen);
                    show(None);
                    (looked, last) = (None, None);
                }
                Ok(command) => {
                    if !encoding.command(command)? {
                        return Ok(());
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if looked.is_none_or(|at| at.elapsed() >= LOOK) {
            looked = Some(started);
            let monitors = screen.monitors().map_err(failed)?;
            keep_attached(&mut selection, &monitors);
            let now = view(&monitors, &selection).ok();
            if now != area {
                (area, last) = (now, None);
                encoding.request_keyframe();
            }
            let list = monitors_message(&report(&selection, &monitors));
            if told.as_ref() != Some(&list) {
                write(writer, MEDIA, &list)?;
                told = Some(list);
            }
        }
        // A screen that is just changing its size gives no picture for a moment.
        let frame = area.and_then(|area| Some((area, screen.capture(area).ok()?)));
        let Some((area, frame)) = frame else {
            show(None);
            looked = None;
            match commands.recv_timeout(RETRY) {
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(Command::Monitor(chosen)) => selection = select(chosen),
                Ok(command) => {
                    if !encoding.command(command)? {
                        return Ok(());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            continue;
        };
        if encoding.keyframe_pending() || last.as_ref() != Some(&frame) {
            if let Some(messages) = encoding.encode(&frame, started)? {
                for message in messages {
                    write(writer, MEDIA, &message)?;
                }
                sent = Instant::now();
            }
            last = Some(frame);
            show(Some(area));
        } else if sent.elapsed() >= KEEPALIVE {
            write(writer, MEDIA, &KEEPALIVE_MESSAGE)?;
            sent = Instant::now();
        }
        std::thread::sleep(encoding.interval().saturating_sub(started.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use midas_agent_core::{
        companion::receive,
        media::{
            adapt::Profile,
            link::command_message,
            run::run,
            session::Transport,
            testing::{connect, software},
        },
    };
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};

    use super::*;

    /// From a browser's connection to the screen and back, with everything between them but the
    /// question, which the service's own trial asks.
    #[test]
    fn a_browser_sees_the_screen_and_moves_its_pointer() {
        let _alone = crate::x11::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        if Screen::open().is_err() || !crate::encode::available(false) {
            assert!(
                std::env::var_os("MIDAS_TEST_X11").is_none(),
                "nothing to show"
            );
            println!("skipped: no X server or no encoder");
            return;
        }
        let (service, desktop) = UnixStream::pair().unwrap();
        let writer: Writer = Arc::new(Mutex::new(desktop.try_clone().unwrap()));
        let mut heard = desktop;
        let mut session = Session::begin(writer, false).unwrap();
        let companion = std::thread::spawn(move || {
            while let Ok((MEDIA, body)) = receive(&mut heard) {
                assert!(session.take(&body));
            }
            // The session ends here, with the connection.
        });

        let (mut browser, peer, _) = connect(software());
        let transport = Transport::new(peer, Profile::Text, (1280, 800), Instant::now());
        let (sender, frames) = mpsc::sync_channel(64);
        let mut incoming = service.try_clone().unwrap();
        std::thread::spawn(move || {
            while let Ok((MEDIA, body)) = receive(&mut incoming) {
                if body != KEEPALIVE_MESSAGE && sender.send(body).is_err() {
                    return;
                }
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, mut outgoing) = (stop.clone(), service.try_clone().unwrap());
        let running = std::thread::spawn(move || {
            let deliver =
                |command: Command| send(&mut outgoing, MEDIA, &command_message(&command)).is_ok();
            run(transport, &frames, deliver, &stopped, &Arc::default());
        });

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

        let (watcher, number) = x11rb::connect(None).unwrap();
        let screen = &watcher.setup().roots[number];
        let (width, height) = (screen.width_in_pixels, screen.height_in_pixels);
        let place = || {
            let pointer = watcher.query_pointer(screen.root).unwrap().reply().unwrap();
            (pointer.root_x, pointer.root_y)
        };
        let wanted = ((width - 1) as i16, (height - 1) as i16);
        while place() != wanted {
            assert!(
                Instant::now() < until,
                "the pointer stayed at {:?}",
                place()
            );
            browser.send(br#"{"type":"pointer","x":1.0,"y":1.0,"buttons":0}"#);
            browser.step();
        }

        stop.store(true, Ordering::Release);
        running.join().unwrap();
        service.shutdown(std::net::Shutdown::Both).unwrap();
        companion.join().unwrap();
    }
}
