//! The picture and the input of a Wayland desktop. No program can take them there: the desktop's
//! portal asks the user what to share, in a window of its own, and can end it at any time. The
//! permission is asked for anew in every session and never kept.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    os::fd::{AsRawFd, OwnedFd},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use gtk4::{
    gio::{self, prelude::UnixFDListExtManual as _},
    glib::{self, Variant, VariantDict, variant::ObjectPath},
};
use midas_agent_core::media::{
    capture::{Frame, Monitor, Rect, Rotation, compose},
    input::{Button, Event},
};

use crate::{
    screen::{Eyes, Hands, Result},
    x11::{NOTCH, characters, keycode, keysym},
};

const BUS: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";
/// The user has to read, choose and press.
const CHOICE: Duration = Duration::from_secs(60);
const CALL: i32 = 10_000;
const KEYBOARD: u32 = 1;
const POINTER: u32 = 2;
const MONITOR: u32 = 1;
const POINTER_IN_PICTURE: u32 = 2;

/// One monitor the user chose to share.
struct Stream {
    node: u32,
    place: Rect,
    pipeline: gst::Pipeline,
    sink: AppSink,
    last: Option<Frame>,
    /// The pictures' way here, open as long as they come.
    _remote: OwnedFd,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[derive(Clone)]
struct Session {
    bus: gio::DBusConnection,
    path: String,
}

impl Session {
    fn call(&self, interface: &str, method: &str, parameters: &Variant) -> Result<Variant> {
        Ok(self.bus.call_sync(
            Some(BUS),
            OBJECT,
            interface,
            method,
            Some(parameters),
            None,
            gio::DBusCallFlags::NONE,
            CALL,
            gio::Cancellable::NONE,
        )?)
    }

    fn object(&self) -> Result<ObjectPath> {
        Ok(ObjectPath::try_from(self.path.clone())?)
    }

    fn close(&self) {
        let _ = self.bus.call_sync(
            Some(BUS),
            &self.path,
            "org.freedesktop.portal.Session",
            "Close",
            None,
            None,
            gio::DBusCallFlags::NONE,
            CALL,
            gio::Cancellable::NONE,
        );
    }
}

pub struct Watched {
    context: glib::MainContext,
    session: Session,
    streams: Vec<Stream>,
    closed: Rc<Cell<bool>>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.streams.clear();
        self.session.close();
    }
}

pub struct Typing {
    session: Session,
    places: Vec<(u32, Rect)>,
    vertical: i32,
    horizontal: i32,
    held: BTreeSet<(bool, i32)>,
}

fn token() -> String {
    format!("midas{}", uuid::Uuid::new_v4().simple())
}

/// A question to the portal: the answer comes as a signal on an object named in advance.
fn ask(
    bus: &gio::DBusConnection,
    context: &glib::MainContext,
    interface: &str,
    method: &str,
    parameters: impl FnOnce(&str) -> Variant,
    stop: &AtomicBool,
) -> Result<VariantDict> {
    let token = token();
    let sender = bus.unique_name().ok_or("no name on the bus")?;
    let sender = sender.trim_start_matches(':').replace('.', "_");
    let request = format!("{OBJECT}/request/{sender}/{token}");
    let answer: Rc<RefCell<Option<Variant>>> = Rc::default();
    let heard = answer.clone();
    #[allow(deprecated)]
    let subscription = bus.signal_subscribe(
        Some(BUS),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&request),
        None,
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, parameters| {
            heard.replace(Some(parameters.clone()));
        },
    );
    let asked = bus.call_sync(
        Some(BUS),
        OBJECT,
        interface,
        method,
        Some(&parameters(&token)),
        None,
        gio::DBusCallFlags::NONE,
        CALL,
        gio::Cancellable::NONE,
    );
    let until = Instant::now() + CHOICE;
    let given = loop {
        if asked.is_err() || stop.load(Ordering::Acquire) || Instant::now() >= until {
            break None;
        }
        if let Some(given) = answer.take() {
            break Some(given);
        }
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(20));
    };
    #[allow(deprecated)]
    bus.signal_unsubscribe(subscription);
    asked?;
    let Some(given) = given else {
        // Its window has no business any more.
        let _ = bus.call_sync(
            Some(BUS),
            &request,
            "org.freedesktop.portal.Request",
            "Close",
            None,
            None,
            gio::DBusCallFlags::NONE,
            CALL,
            gio::Cancellable::NONE,
        );
        return Err(format!("{method}: nobody answered").into());
    };
    if given.child_value(0).get::<u32>() != Some(0) {
        return Err(format!("{method}: the user or the desktop refused").into());
    }
    Ok(VariantDict::new(Some(&given.child_value(1))))
}

fn options(entries: &[(&str, Variant)]) -> Variant {
    let options = VariantDict::new(None);
    for (name, value) in entries {
        options.insert_value(name, value);
    }
    options.end()
}

fn pair(value: Option<Variant>) -> Option<(i32, i32)> {
    value.and_then(|value| value.get::<(i32, i32)>())
}

fn show(remote: &OwnedFd, node: u32, size: Option<(i32, i32)>) -> Result<(gst::Pipeline, AppSink)> {
    // The desktop's own measure: a finer picture is made as large as the places of the pointer.
    let size = size.map_or(String::new(), |(width, height)| {
        format!(",width={width},height={height}")
    });
    let description = format!(
        "pipewiresrc fd={} path={node} always-copy=true do-timestamp=true \
         ! videoconvert ! videoscale ! video/x-raw,format=BGRx{size} \
         ! appsink name=sink sync=false max-buffers=1 drop=true",
        remote.as_raw_fd()
    );
    let pipeline = gst::parse::launch(&description)?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "not a pipeline")?;
    let sink = pipeline
        .by_name("sink")
        .and_then(|sink| sink.downcast::<AppSink>().ok())
        .ok_or("no end of the pipeline")?;
    pipeline.set_state(gst::State::Playing)?;
    Ok((pipeline, sink))
}

/// The picture a sample holds, without the padding of its rows.
fn frame(sample: &gst::Sample) -> Result<Frame> {
    let caps = sample.caps().ok_or("a picture without a form")?;
    let info = gstreamer_video::VideoInfo::from_caps(caps)?;
    let buffer = sample.buffer().ok_or("a picture without content")?;
    let map = buffer.map_readable()?;
    let (width, height) = (info.width() as usize, info.height() as usize);
    let stride = usize::try_from(info.stride()[0])?;
    let mut bgra = Vec::with_capacity(width * height * 4);
    for row in map.chunks(stride).take(height) {
        bgra.extend_from_slice(row.get(..width * 4).ok_or("a picture cut short")?);
    }
    if bgra.len() != width * height * 4 {
        return Err("a picture cut short".into());
    }
    Ok(Frame {
        width: info.width(),
        height: info.height(),
        bgra,
    })
}

/// Asks the user through the portal. It takes as long as they take, at most a minute a question;
/// `stop` ends the waiting.
pub fn open(stop: &AtomicBool) -> Result<(Watched, Typing)> {
    gst::init()?;
    let context = glib::MainContext::new();
    let _guard = context.acquire()?;
    context.with_thread_default(|| open_here(&context, stop))?
}

fn open_here(context: &glib::MainContext, stop: &AtomicBool) -> Result<(Watched, Typing)> {
    let address =
        gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let bus = gio::DBusConnection::for_address_sync(
        &address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )?;
    let created = ask(
        &bus,
        context,
        REMOTE,
        "CreateSession",
        |token| {
            let named = [
                ("handle_token", token.to_variant()),
                ("session_handle_token", self::token().to_variant()),
            ];
            Variant::tuple_from_iter([options(&named)])
        },
        stop,
    )?;
    let path = created
        .lookup::<String>("session_handle")?
        .ok_or("the portal named no session")?;
    let session = Session {
        bus: bus.clone(),
        path,
    };
    let prepared = choose(&bus, context, &session, stop);
    prepared.inspect_err(|_| session.close())
}

fn choose(
    bus: &gio::DBusConnection,
    context: &glib::MainContext,
    session: &Session,
    stop: &AtomicBool,
) -> Result<(Watched, Typing)> {
    let object = session.object()?.to_variant();
    let with = |object: &Variant, entries: &[(&str, Variant)]| {
        Variant::tuple_from_iter([object.clone(), options(entries)])
    };
    ask(
        bus,
        context,
        REMOTE,
        "SelectDevices",
        |token| {
            let wanted = [
                ("handle_token", token.to_variant()),
                ("types", (KEYBOARD | POINTER).to_variant()),
            ];
            with(&object, &wanted)
        },
        stop,
    )?;
    ask(
        bus,
        context,
        CAST,
        "SelectSources",
        |token| {
            let wanted = [
                ("handle_token", token.to_variant()),
                ("types", MONITOR.to_variant()),
                ("multiple", true.to_variant()),
                ("cursor_mode", POINTER_IN_PICTURE.to_variant()),
            ];
            with(&object, &wanted)
        },
        stop,
    )?;
    let closed = Rc::new(Cell::new(false));
    let ended = closed.clone();
    #[allow(deprecated)]
    bus.signal_subscribe(
        Some(BUS),
        Some("org.freedesktop.portal.Session"),
        Some("Closed"),
        Some(&session.path),
        None,
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, _| ended.set(true),
    );
    let started = ask(
        bus,
        context,
        REMOTE,
        "Start",
        |token| {
            let named = options(&[("handle_token", token.to_variant())]);
            Variant::tuple_from_iter([object.clone(), "".to_variant(), named])
        },
        stop,
    )?;
    let devices = started.lookup::<u32>("devices")?.unwrap_or(0);
    if devices & POINTER == 0 || devices & KEYBOARD == 0 {
        return Err("the user shared the picture without the mouse and the keyboard".into());
    }
    let shared = started
        .lookup_value("streams", None)
        .ok_or("the user shared no screen")?;

    let (_, fds) = bus.call_with_unix_fd_list_sync(
        Some(BUS),
        OBJECT,
        CAST,
        "OpenPipeWireRemote",
        Some(&with(&object, &[])),
        None,
        gio::DBusCallFlags::NONE,
        CALL,
        gio::UnixFDList::NONE,
        gio::Cancellable::NONE,
    )?;
    let remote = fds.ok_or("no way to the pictures")?.get(0)?;
    let mut streams = Vec::new();
    for shared in shared.iter() {
        let node = shared
            .child_value(0)
            .get::<u32>()
            .ok_or("a nameless screen")?;
        let about = VariantDict::new(Some(&shared.child_value(1)));
        let (x, y) = pair(about.lookup_value("position", None)).unwrap_or((0, 0));
        let size = pair(about.lookup_value("size", None)).filter(|size| size.0 > 0 && size.1 > 0);
        let remote = remote.try_clone()?;
        let (pipeline, sink) = show(&remote, node, size)?;
        let first = sink
            .try_pull_sample(gst::ClockTime::from_seconds(10))
            .ok_or("no picture came")?;
        let first = frame(&first)?;
        streams.push(Stream {
            node,
            place: Rect {
                x,
                y,
                width: first.width,
                height: first.height,
            },
            pipeline,
            sink,
            last: Some(first),
            _remote: remote,
        });
    }
    if streams.is_empty() {
        return Err("the user shared no screen".into());
    }
    let typing = Typing {
        session: session.clone(),
        places: streams.iter().map(|one| (one.node, one.place)).collect(),
        vertical: 0,
        horizontal: 0,
        held: BTreeSet::new(),
    };
    let watched = Watched {
        context: context.clone(),
        session: session.clone(),
        streams,
        closed,
    };
    Ok((watched, typing))
}

fn monitors(places: &[(u32, Rect)]) -> Vec<Monitor> {
    let numbered = places.iter().enumerate();
    numbered
        .map(|(at, (_, place))| Monitor {
            // The portal gives no names; the order is the user's.
            id: format!("Screen {}", at + 1),
            bounds: *place,
            primary: at == 0,
            rotation: Rotation::Identity,
        })
        .collect()
}

impl Eyes for Watched {
    fn monitors(&mut self) -> Result<Vec<Monitor>> {
        while self.context.iteration(false) {}
        if self.closed.get() {
            return Err("the user or the desktop ended the sharing".into());
        }
        let places: Vec<_> = self
            .streams
            .iter()
            .map(|one| (one.node, one.place))
            .collect();
        Ok(monitors(&places))
    }

    fn capture(&mut self, area: Rect) -> Result<Frame> {
        for stream in &mut self.streams {
            // Nothing comes while nothing changes.
            if let Some(sample) = stream.sink.try_pull_sample(gst::ClockTime::ZERO) {
                stream.last = Some(frame(&sample)?);
            } else if stream.sink.is_eos() {
                return Err("a screen is no longer shared".into());
            }
        }
        let places: Vec<_> = self
            .streams
            .iter()
            .map(|one| (one.node, one.place))
            .collect();
        let shown = monitors(&places);
        if let [only] = self.streams.as_slice()
            && only.place == area
            && let Some(frame) = &only.last
        {
            return Ok(frame.clone());
        }
        let mut whole = Frame::blank(area.width, area.height);
        for (monitor, stream) in shown.iter().zip(&self.streams) {
            if let Some(frame) = &stream.last {
                compose(area, monitor, frame, &mut whole)
                    .map_err(|_| "a screen changed its size")?;
            }
        }
        Ok(whole)
    }
}

impl Typing {
    fn notify(&self, method: &str, values: impl IntoIterator<Item = Variant>) -> Result<()> {
        let head = [self.session.object()?.to_variant(), options(&[])];
        let parameters = Variant::tuple_from_iter(head.into_iter().chain(values));
        self.session.call(REMOTE, method, &parameters).map(|_| ())
    }

    fn hold(&mut self, is_button: bool, code: i32, down: bool) -> Result<()> {
        if down {
            self.held.insert((is_button, code));
        } else {
            self.held.remove(&(is_button, code));
        }
        let method = if is_button {
            "NotifyPointerButton"
        } else {
            "NotifyKeyboardKeycode"
        };
        self.notify(method, [code.to_variant(), u32::from(down).to_variant()])
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<()> {
        self.vertical += vertical;
        self.horizontal += horizontal;
        let (up, right) = (self.vertical / NOTCH, self.horizontal / NOTCH);
        self.vertical -= up * NOTCH;
        self.horizontal -= right * NOTCH;
        // The portal counts down and right.
        for (axis, steps) in [(0u32, -up), (1, right)] {
            if steps != 0 {
                let steps = steps.clamp(-20, 20);
                self.notify(
                    "NotifyPointerAxisDiscrete",
                    [axis.to_variant(), steps.to_variant()],
                )?;
            }
        }
        Ok(())
    }
}

/// The kernel's names of the buttons.
fn button(button: Button) -> i32 {
    match button {
        Button::Left => 0x110,
        Button::Right => 0x111,
        Button::Middle => 0x112,
        Button::Back => 0x113,
        Button::Forward => 0x114,
    }
}

/// The shared screen a point of the whole desktop lies on, and where on it.
fn on(places: &[(u32, Rect)], x: i32, y: i32) -> Option<(u32, f64, f64)> {
    places.iter().find_map(|(node, place)| {
        let (left, top) = (x - place.x, y - place.y);
        let inside =
            (0..place.width as i32).contains(&left) && (0..place.height as i32).contains(&top);
        inside.then_some((*node, f64::from(left), f64::from(top)))
    })
}

impl Hands for Typing {
    fn act(&mut self, events: &[Event]) -> Result<()> {
        for event in events {
            match *event {
                Event::Move { x, y } => {
                    // Between two screens of different size there is nothing to point at.
                    if let Some((node, x, y)) = on(&self.places, x, y) {
                        let place = [node.to_variant(), x.to_variant(), y.to_variant()];
                        self.notify("NotifyPointerMotionAbsolute", place)?;
                    }
                }
                Event::Button {
                    button: which,
                    down,
                } => self.hold(true, button(which), down)?,
                Event::Wheel {
                    vertical,
                    horizontal,
                } => self.wheel(vertical, horizontal)?,
                Event::Key { scan, down } => {
                    if let Some(key) = keycode(scan) {
                        self.hold(false, i32::from(key) - 8, down)?;
                    }
                }
                Event::Unicode { .. } => {}
            }
        }
        for character in characters(events) {
            let symbol = i32::try_from(keysym(character))?;
            for state in [1u32, 0] {
                self.notify(
                    "NotifyKeyboardKeysym",
                    [symbol.to_variant(), state.to_variant()],
                )?;
            }
        }
        Ok(())
    }

    fn release(&mut self) -> Result<()> {
        for (is_button, code) in std::mem::take(&mut self.held) {
            self.hold(is_button, code, false)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use midas_agent_core::media::capture::{Selection, sources, view};

    use super::*;

    /// Needs the stand-in of `check-wayland-portal.py`, which also looks at what was typed.
    #[test]
    #[ignore = "needs a portal"]
    fn a_shared_screen_is_seen_and_typed_into_until_the_user_ends_it() {
        use midas_agent_core::media::input::{Held, scan};
        let (mut eyes, mut hands) = open(&AtomicBool::new(false)).unwrap();
        let shown = eyes.monitors().unwrap();
        let area = view(&shown, &Selection::Combined).unwrap();
        assert_eq!((area.width, area.height), (640, 360));
        let frame = eyes.capture(area).unwrap();
        for (seen, sent) in frame.bgra.iter().zip([0x40u8, 0x60, 0x20]) {
            assert!(seen.abs_diff(sent) <= 3, "{:?}", &frame.bgra[..4]);
        }
        let held = Held::default();
        let key = |down| Event::Key {
            scan: scan("KeyA").unwrap(),
            down,
        };
        let press = |down| Event::Button {
            button: Button::Left,
            down,
        };
        let events = [
            Event::Move { x: 10, y: 20 },
            press(true),
            press(false),
            held.wheel(0, 120),
            key(true),
        ];
        hands.act(&events).unwrap();
        hands.release().unwrap();
        hands.act(&held.text("ő")).unwrap();
        // The stand-in ends the sharing at this letter, as the desktop's own button does.
        let until = Instant::now() + Duration::from_secs(10);
        while eyes.monitors().is_ok() {
            assert!(Instant::now() < until, "the end went unnoticed");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    #[ignore = "needs a portal"]
    fn a_refusal_in_the_desktops_window_is_one() {
        let error = open(&AtomicBool::new(false)).err().unwrap().to_string();
        assert!(error.contains("refused"), "{error}");
    }

    #[test]
    fn a_point_belongs_to_the_screen_it_lies_on() {
        let place = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let places = [
            (41, place(0, 0, 1920, 1080)),
            (42, place(1920, 0, 1280, 1024)),
        ];
        assert_eq!(on(&places, 10, 20), Some((41, 10.0, 20.0)));
        assert_eq!(on(&places, 1920, 0), Some((42, 0.0, 0.0)));
        assert_eq!(on(&places, 2000, 1050), None, "below the smaller screen");
        assert_eq!(on(&places, -1, 0), None);
        let shown = monitors(&places);
        let whole = view(&shown, &Selection::Combined).unwrap();
        assert_eq!((whole.width, whole.height), (3200, 1080));
        assert_eq!(
            sources(&shown, &Selection::Monitor("Screen 2".into())).len(),
            1
        );
    }
}
