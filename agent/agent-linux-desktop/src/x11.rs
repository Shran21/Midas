//! The picture and the input of an X11 screen, with nothing but the rights of its user.

use std::collections::BTreeSet;

use midas_agent_core::media::{
    capture::{Frame, Monitor, Rect, Rotation},
    input::{Button, Event, Scan},
};
use x11rb::{
    connection::{Connection, RequestConnection},
    errors::ReplyOrIdError,
    protocol::{
        randr::ConnectionExt as _,
        xfixes::ConnectionExt as _,
        xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Window},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::screen::{Eyes, Hands, Result};

const PRESS: u8 = x11rb::protocol::xproto::KEY_PRESS_EVENT;
const RELEASE: u8 = x11rb::protocol::xproto::KEY_RELEASE_EVENT;
const BUTTON_PRESS: u8 = x11rb::protocol::xproto::BUTTON_PRESS_EVENT;
const BUTTON_RELEASE: u8 = x11rb::protocol::xproto::BUTTON_RELEASE_EVENT;
const MOTION: u8 = x11rb::protocol::xproto::MOTION_NOTIFY_EVENT;
/// One step of a wheel as Windows and the browser count it.
pub const NOTCH: i32 = 120;

pub struct Screen {
    connection: RustConnection,
    root: Window,
    /// Of the wheel, not yet a whole step.
    vertical: i32,
    horizontal: i32,
    /// A key without a meaning of its own, lent to characters the layout does not have.
    spare: Option<u8>,
    /// Keys and buttons this side holds down.
    held: BTreeSet<(bool, u8)>,
}

/// The key of a set 1 scan code, as the kernel numbers keys, moved by eight as X does.
pub fn keycode(scan: Scan) -> Option<u8> {
    let key = match (scan.extended, scan.code) {
        (false, code @ 1..=0x58) => code as u8,
        (true, 0x1c) => 96,
        (true, 0x1d) => 97,
        (true, 0x35) => 98,
        (true, 0x38) => 100,
        (true, 0x47) => 102,
        (true, 0x48) => 103,
        (true, 0x49) => 104,
        (true, 0x4b) => 105,
        (true, 0x4d) => 106,
        (true, 0x4f) => 107,
        (true, 0x50) => 108,
        (true, 0x51) => 109,
        (true, 0x52) => 110,
        (true, 0x53) => 111,
        (true, 0x5b) => 125,
        (true, 0x5c) => 126,
        (true, 0x5d) => 127,
        _ => return None,
    };
    Some(key + 8)
}

fn button(button: Button) -> u8 {
    match button {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
        Button::Back => 8,
        Button::Forward => 9,
    }
}

/// X names characters by themselves in Latin-1, others by their number in Unicode.
pub fn keysym(character: char) -> u32 {
    match character {
        '\r' | '\n' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => character as u32,
        _ => 0x0100_0000 | character as u32,
    }
}

/// The typed characters among the events, put together from their halves.
pub fn characters(events: &[Event]) -> Vec<char> {
    let units = events.iter().filter_map(|event| match event {
        Event::Unicode { unit, down: true } => Some(*unit),
        _ => None,
    });
    char::decode_utf16(units)
        .filter_map(|one| one.ok())
        .collect()
}

impl Screen {
    pub fn open() -> Result<Self> {
        let (connection, number) = x11rb::connect(None)?;
        let setup = connection.setup();
        let screen = &setup.roots[number];
        // Every desktop since the nineties; anything else would show wrong colours.
        if setup.image_byte_order != ImageOrder::LSB_FIRST || !matches!(screen.root_depth, 24 | 32)
        {
            return Err("only screens with 24-bit colours can be shown".into());
        }
        let root = screen.root;
        connection.xtest_get_version(2, 2)?.reply()?;
        connection.randr_query_version(1, 5)?.reply()?;
        connection.xfixes_query_version(4, 0)?.reply()?;
        connection.prefetch_maximum_request_bytes();
        let spare = spare_key(&connection)?;
        Ok(Self {
            connection,
            root,
            vertical: 0,
            horizontal: 0,
            spare,
            held: BTreeSet::new(),
        })
    }

    fn monitors_now(&self) -> Result<Vec<Monitor>> {
        let reply = self
            .connection
            .randr_get_monitors(self.root, true)?
            .reply()?;
        let mut monitors = Vec::new();
        for monitor in reply.monitors {
            let name = self.connection.get_atom_name(monitor.name)?.reply()?.name;
            monitors.push(Monitor {
                id: String::from_utf8_lossy(&name).into_owned(),
                bounds: Rect {
                    x: monitor.x.into(),
                    y: monitor.y.into(),
                    width: monitor.width.into(),
                    height: monitor.height.into(),
                },
                primary: monitor.primary,
                // X hands out the picture as it is seen.
                rotation: Rotation::Identity,
            });
        }
        Ok(monitors)
    }

    /// What `view` shows now, with the pointer.
    fn capture_now(&self, view: Rect) -> Result<Frame> {
        let image = self
            .connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                view.x.try_into()?,
                view.y.try_into()?,
                view.width.try_into()?,
                view.height.try_into()?,
                !0,
            )?
            .reply()?;
        let mut frame = Frame {
            width: view.width,
            height: view.height,
            bgra: image.data,
        };
        if frame.bgra.len() != view.width as usize * view.height as usize * 4 {
            return Err("the screen's picture has an unknown form".into());
        }
        self.draw_pointer(view, &mut frame)?;
        Ok(frame)
    }

    fn draw_pointer(&self, view: Rect, frame: &mut Frame) -> Result<()> {
        let pointer = self.connection.xfixes_get_cursor_image()?.reply()?;
        let left = i32::from(pointer.x) - i32::from(pointer.xhot) - view.x;
        let top = i32::from(pointer.y) - i32::from(pointer.yhot) - view.y;
        for (at, argb) in pointer.cursor_image.iter().enumerate() {
            let width = usize::from(pointer.width.max(1));
            let (x, y) = (left + (at % width) as i32, top + (at / width) as i32);
            let inside =
                (0..frame.width as i32).contains(&x) && (0..frame.height as i32).contains(&y);
            let [blue, green, red, alpha] = argb.to_le_bytes();
            if !inside || alpha == 0 {
                continue;
            }
            let start = (y as usize * frame.width as usize + x as usize) * 4;
            // The pointer's colours come already multiplied by how solid they are.
            for (under, over) in frame.bgra[start..start + 3]
                .iter_mut()
                .zip([blue, green, red])
            {
                let rest = u16::from(*under) * u16::from(255 - alpha) / 255;
                *under = (rest + u16::from(over)).min(255) as u8;
            }
        }
        Ok(())
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.connection
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)?;
        Ok(())
    }

    fn hold(&mut self, is_button: bool, detail: u8, down: bool) -> Result<()> {
        if down {
            self.held.insert((is_button, detail));
        } else {
            self.held.remove(&(is_button, detail));
        }
        let kind = match (is_button, down) {
            (true, true) => BUTTON_PRESS,
            (true, false) => BUTTON_RELEASE,
            (false, true) => PRESS,
            (false, false) => RELEASE,
        };
        self.fake(kind, detail, 0, 0)
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<()> {
        self.vertical += vertical;
        self.horizontal += horizontal;
        for (left, up, down) in [(&mut self.vertical, 4, 5), (&mut self.horizontal, 7, 6)] {
            let steps = *left / NOTCH;
            *left -= steps * NOTCH;
            let detail = if steps > 0 { up } else { down };
            // A page that sends more has no wheel in mind.
            for _ in 0..steps.unsigned_abs().min(20) {
                for kind in [BUTTON_PRESS, BUTTON_RELEASE] {
                    self.connection
                        .xtest_fake_input(kind, detail, 0, self.root, 0, 0, 0)?;
                }
            }
        }
        Ok(())
    }

    /// Types a character whatever the layout is: a key without a meaning gets this one for a
    /// moment.
    fn character(&self, character: char) -> Result<()> {
        let key = self.spare.ok_or("no key is free for a character")?;
        let symbol = keysym(character);
        self.connection
            .change_keyboard_mapping(1, key, 2, &[symbol, symbol])?;
        // Programs have to learn the new meaning before they see the key.
        self.connection.sync()?;
        self.fake(PRESS, key, 0, 0)?;
        self.fake(RELEASE, key, 0, 0)?;
        self.connection.sync()?;
        std::thread::sleep(std::time::Duration::from_millis(10));
        Ok(())
    }

    fn act_now(&mut self, events: &[Event]) -> Result<()> {
        for event in events {
            match *event {
                Event::Move { x, y } => {
                    self.fake(MOTION, 0, x.try_into()?, y.try_into()?)?;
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
                        self.hold(false, key, down)?;
                    }
                }
                Event::Unicode { .. } => {}
            }
        }
        for character in characters(events) {
            self.character(character)?;
        }
        self.connection.flush()?;
        Ok(())
    }

    /// Lets go of whatever this side still holds, and of the borrowed key.
    fn release_now(&mut self) -> Result<()> {
        for (is_button, detail) in std::mem::take(&mut self.held) {
            self.hold(is_button, detail, false)?;
        }
        if let Some(key) = self.spare {
            self.connection.change_keyboard_mapping(1, key, 1, &[0])?;
        }
        self.connection.sync()?;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.release_now();
    }
}

impl Eyes for Screen {
    fn monitors(&mut self) -> Result<Vec<Monitor>> {
        self.monitors_now()
    }

    fn capture(&mut self, view: Rect) -> Result<Frame> {
        self.capture_now(view)
    }
}

impl Hands for Screen {
    fn act(&mut self, events: &[Event]) -> Result<()> {
        self.act_now(events)
    }

    fn release(&mut self) -> Result<()> {
        self.release_now()
    }
}

/// Asks the window manager to keep a window above the others, on every workspace.
pub fn keep_above(window: Window) -> Result<()> {
    use x11rb::protocol::xproto::{ClientMessageEvent, EventMask};
    let (connection, number) = x11rb::connect(None)?;
    let root = connection.setup().roots[number].root;
    let atom = |name: &str| -> Result<u32> {
        Ok(connection
            .intern_atom(false, name.as_bytes())?
            .reply()?
            .atom)
    };
    let state = atom("_NET_WM_STATE")?;
    const ADD: u32 = 1;
    let states = [
        ADD,
        atom("_NET_WM_STATE_ABOVE")?,
        atom("_NET_WM_STATE_STICKY")?,
        1,
        0,
    ];
    connection.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ClientMessageEvent::new(32, window, state, states),
    )?;
    connection.sync()?;
    Ok(())
}

/// The last key that means nothing in the user's layout.
fn spare_key(connection: &RustConnection) -> std::result::Result<Option<u8>, ReplyOrIdError> {
    let setup = connection.setup();
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let count = last - first + 1;
    let mapping = connection.get_keyboard_mapping(first, count)?.reply()?;
    let width = usize::from(mapping.keysyms_per_keycode).max(1);
    let free = mapping
        .keysyms
        .chunks(width)
        .rposition(|symbols| symbols.iter().all(|symbol| *symbol == 0));
    Ok(free.map(|at| first + at as u8))
}

/// There is one pointer and one keyboard, so the trials take turns.
#[cfg(test)]
pub static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use midas_agent_core::media::{
        capture::{Selection, view},
        input::{Held, scan},
    };
    use x11rb::protocol::{
        Event as XEvent,
        xproto::{CreateWindowAux, EventMask, InputFocus, WindowClass},
    };

    use super::*;

    #[test]
    fn keys_are_numbered_as_the_kernel_does() {
        let code = |name: &str| keycode(scan(name).unwrap());
        // As `xev` shows them on a PC keyboard.
        for (name, key) in [
            ("Escape", 9),
            ("KeyA", 38),
            ("Enter", 36),
            ("IntlBackslash", 94),
            ("F12", 96),
            ("ArrowLeft", 113),
            ("AltRight", 108),
            ("Delete", 119),
            ("MetaLeft", 133),
            ("NumpadEnter", 104),
        ] {
            assert_eq!(code(name), Some(key), "{name}");
        }
        assert_eq!(keysym('ő'), 0x0100_0151);
        assert_eq!((keysym('á'), keysym('\r')), (0xe1, 0xff0d));
    }

    /// On a real X server, as CI starts one; without any it has nothing to try.
    #[test]
    fn a_window_is_seen_and_gets_what_is_typed() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut screen) = Screen::open() else {
            assert!(std::env::var_os("MIDAS_TEST_X11").is_none(), "no X server");
            println!("skipped: no X server");
            return;
        };
        let (watcher, number) = x11rb::connect(None).unwrap();
        let root = watcher.setup().roots[number].root;
        let window = watcher.generate_id().unwrap();
        let look = CreateWindowAux::new()
            .background_pixel(0x0020_4060)
            .override_redirect(1)
            .event_mask(EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::EXPOSURE);
        watcher
            .create_window(
                24,
                window,
                root,
                100,
                80,
                200,
                150,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &look,
            )
            .unwrap();
        watcher.map_window(window).unwrap();
        watcher.flush().unwrap();
        while !matches!(watcher.wait_for_event().unwrap(), XEvent::Expose(_)) {}
        watcher
            .set_input_focus(InputFocus::POINTER_ROOT, window, 0u32)
            .unwrap();
        watcher.sync().unwrap();

        let monitors = screen.monitors().unwrap();
        let area = view(&monitors, &Selection::Combined).unwrap();
        let mut held = Held::default();
        let at = |x: i32, start: i32, size: u32| f64::from(x - start) / f64::from(size - 1);
        let place = (area.x, area.y, area.width, area.height);
        let (x, y) = (at(150, area.x, area.width), at(120, area.y, area.height));
        screen.act(&held.pointer(x, y, 0, 0, place)).unwrap();
        let frame = screen.capture(area).unwrap();
        let pixel = |x: i32, y: i32| {
            let start = ((y - area.y) as usize * frame.width as usize + (x - area.x) as usize) * 4;
            frame.bgra[start..start + 3].to_vec()
        };
        assert_eq!(pixel(280, 210), [0x60, 0x40, 0x20], "the window's colour");

        screen.act(&held.pointer(x, y, 1, 0, place)).unwrap();
        screen.act(&held.pointer(x, y, 0, 0, place)).unwrap();
        screen.act(&[held.wheel(0, 120)]).unwrap();
        let key: Vec<_> = held.key("KeyA", true).into_iter().collect();
        screen.act(&key).unwrap();
        screen.act(&held.text("ő")).unwrap();
        screen.release().unwrap();
        let (mut buttons, mut keys, mut letter) = (Vec::new(), Vec::new(), None);
        while keys.len() < 2 {
            match watcher.wait_for_event().unwrap() {
                XEvent::ButtonPress(event) => {
                    assert_eq!((event.root_x, event.root_y), (150, 120));
                    buttons.push(event.detail);
                }
                XEvent::KeyPress(event) => {
                    keys.push(event.detail);
                    letter = Some(event.detail);
                }
                _ => {}
            }
        }
        assert_eq!(buttons, [1, 5], "a click, then the wheel towards the user");
        assert_eq!(keys[0], 38);
        assert_eq!(letter, screen.spare);
    }
}
