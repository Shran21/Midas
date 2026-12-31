//! One session: pictures out, input in, from the service's word to begin until its word to stop.

use std::{
    io,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use midas_agent_core::{
    companion::{MEDIA, send},
    media::{
        adapt::Settings,
        capture::{Rect, Selection, view},
        encoding::{Encoding, keep_attached, report},
        input::Held,
        link::{Command, Input, KEEPALIVE_MESSAGE, monitors_message, read_command},
    },
};

use crate::{encode::Encoder, x11::Screen};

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
    screen: Screen,
    held: Held,
    /// What the technician sees now; input for anything else has no place to go.
    shown: Arc<Mutex<Option<Rect>>>,
    commands: Option<Sender<Command>>,
    capture: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn begin(writer: Writer) -> io::Result<Self> {
        let screen = Screen::open().map_err(failed)?;
        let picture = Screen::open().map_err(failed)?;
        let (commands, received) = mpsc::channel();
        let shown: Arc<Mutex<Option<Rect>>> = Arc::default();
        let place = shown.clone();
        let capture = std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                if let Err(error) = stream(&picture, &received, &writer, &place) {
                    eprintln!("the picture stopped: {error}");
                }
            })?;
        Ok(Self {
            screen,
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
            Command::Sas | Command::Transfer(_) => {}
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
        if let Err(error) = self.screen.act(&events) {
            eprintln!("input was not typed: {error}");
        }
    }

    fn release(&mut self) {
        let _ = self.held.release();
        let _ = self.screen.release();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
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

fn stream(
    screen: &Screen,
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
