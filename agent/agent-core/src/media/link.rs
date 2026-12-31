//! Messages between the capture worker and the protected transport. The worker sends encoded
//! frames, split to fit local control frames, and a keepalive while the desktop is unchanged; the
//! transport sends encoder settings, keyframe requests, input and the stop. Everything the worker
//! sends is untrusted and bounded here.

use serde::{Deserialize, Serialize};

use super::adapt::Settings;

/// Payload bytes per frame chunk; the local control channel carries at most 64 KiB per message.
pub const CHUNK: usize = 60 * 1024;
/// The largest encoded frame accepted, so a misbehaving worker cannot exhaust memory.
pub const MAX_FRAME: usize = 8 * 1024 * 1024;
const MAX_CHUNKS: usize = MAX_FRAME.div_ceil(CHUNK);

const FRAME: u8 = 1;
const SETTINGS: u8 = 2;
const KEYFRAME: u8 = 3;
const STOP: u8 = 4;
const KEEPALIVE: u8 = 5;
const INPUT: u8 = 6;
const DESKTOP: u8 = 7;
const RELEASE: u8 = 8;
const SAS: u8 = 9;
const SAS_RESULT: u8 = 10;
const TRANSFER: u8 = 11;
const TRANSFER_REPLY: u8 = 12;
const ENCODER: u8 = 13;
const MONITOR: u8 = 14;
const MONITORS: u8 = 15;
const LISTEN: u8 = 16;
const SOUND: u8 = 17;
const WATCH: u8 = 18;
const GUARD: u8 = 19;
const RECORDING: u8 = 20;
/// Bytes of one Opus packet of 20 ms; far above what the encoder is set to.
const SOUND_LIMIT: usize = 1275;
/// Bytes of a monitor's device name, such as `\\.\DISPLAY1`.
const MONITOR_NAME: usize = 32;
const MONITOR_COUNT: usize = 16;
/// Characters of a reported encoder name.
const ENCODER_NAME: usize = 64;
const TEXT: u8 = 4;
/// Characters of one text message; longer text arrives in several.
const TEXT_LIMIT: usize = 64;
const POINTER: u8 = 1;
const WHEEL: u8 = 2;
const KEY: u8 = 3;
/// Key codes are the browser's `KeyboardEvent.code` names, such as `KeyA` or `ArrowLeft`.
const CODE_LIMIT: usize = 32;

/// The worker sends this when there was nothing to send for a while, so the link stays open.
pub const KEEPALIVE_MESSAGE: [u8; 1] = [KEEPALIVE];

/// Pointer and keyboard input in video coordinates (0..=1), as the browser sends it. A pointer
/// event carries the modifier keys held with it (Ctrl 1, Shift 2, Alt 4, Windows 8); text is
/// typed as characters, whatever the remote keyboard layout.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Pointer {
        x: f64,
        y: f64,
        buttons: u8,
        #[serde(default)]
        modifiers: u8,
    },
    Wheel {
        dx: i16,
        dy: i16,
    },
    Key {
        code: String,
        down: bool,
    },
    Text {
        text: String,
    },
}

impl Input {
    pub fn valid(&self) -> bool {
        match self {
            Self::Pointer {
                x,
                y,
                buttons,
                modifiers,
            } => {
                (0.0..=1.0).contains(x)
                    && (0.0..=1.0).contains(y)
                    && *buttons < 32
                    && *modifiers < 16
            }
            Self::Text { text } => {
                !text.is_empty()
                    && text.chars().count() <= TEXT_LIMIT
                    && text
                        .chars()
                        .all(|c| !c.is_control() || c == '\n' || c == '\t')
            }
            Self::Wheel { .. } => true,
            Self::Key { code, .. } => {
                !code.is_empty()
                    && code.len() <= CODE_LIMIT
                    && code.bytes().all(|b| b.is_ascii_alphanumeric())
            }
        }
    }
}

/// One encoded frame as the worker reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoded {
    pub sequence: u32,
    /// Capture time in microseconds since the stream started.
    pub captured: u64,
    pub width: u16,
    pub height: u16,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

/// Splits a frame into control messages: the first carries the header, each at most `CHUNK`
/// payload bytes. Frames above `MAX_FRAME` are not sent.
pub fn frame_messages(frame: &Encoded) -> Option<Vec<Vec<u8>>> {
    if frame.data.is_empty() || frame.data.len() > MAX_FRAME {
        return None;
    }
    let chunks: Vec<_> = frame.data.chunks(CHUNK).collect();
    let count = chunks.len() as u16;
    Some(
        chunks
            .into_iter()
            .enumerate()
            .map(|(index, chunk)| {
                let mut message = Vec::with_capacity(chunk.len() + 26);
                message.push(FRAME);
                message.extend_from_slice(&frame.sequence.to_le_bytes());
                message.extend_from_slice(&(index as u16).to_le_bytes());
                message.extend_from_slice(&count.to_le_bytes());
                if index == 0 {
                    message.extend_from_slice(&frame.captured.to_le_bytes());
                    message.extend_from_slice(&frame.width.to_le_bytes());
                    message.extend_from_slice(&frame.height.to_le_bytes());
                    message.push(u8::from(frame.keyframe));
                    message.extend_from_slice(&(frame.data.len() as u32).to_le_bytes());
                }
                message.extend_from_slice(chunk);
                message
            })
            .collect(),
    )
}

/// What the transport tells the worker. `Release` lets go of every key and button the worker
/// still holds, when input moves to the other worker of the session.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Settings(Settings),
    Keyframe,
    Input(Input),
    Release,
    Stop,
    /// Ctrl+Alt+Del for the session; only the transport side may act on it.
    Sas,
    /// A checked clipboard or file transfer message for the user worker.
    Transfer(Vec<u8>),
    /// Shows one monitor by its device name, or every monitor together.
    Monitor(Option<String>),
    /// Whether what the device plays is captured and sent.
    Listen(bool),
    /// Watches the desktop for sign-in surfaces; only the side that records asks for it.
    Watch,
}

/// An attached monitor as the technician can choose it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorInfo {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// The attached monitors and the shown one; without a selection all of them show together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monitors {
    pub selected: Option<String>,
    pub list: Vec<MonitorInfo>,
}

pub fn monitor_name_valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= MONITOR_NAME && name.bytes().all(|b| b.is_ascii_graphic())
}

pub fn monitors_message(monitors: &Monitors) -> Vec<u8> {
    let mut message = vec![MONITORS];
    message.extend(serde_json::to_vec(monitors).unwrap_or_default());
    message
}

/// Whether `message` reports monitors, whatever it says about them.
pub fn is_monitors(message: &[u8]) -> bool {
    message.first() == Some(&MONITORS)
}

pub fn read_monitors(message: &[u8]) -> Option<Monitors> {
    let [MONITORS, body @ ..] = message else {
        return None;
    };
    let monitors: Monitors = serde_json::from_slice(body).ok()?;
    let known = |id: &String| monitors.list.iter().any(|monitor| &monitor.id == id);
    (monitors.list.len() <= MONITOR_COUNT
        && monitors
            .list
            .iter()
            .all(|m| monitor_name_valid(&m.id) && m.width > 0 && m.height > 0)
        && monitors.selected.as_ref().is_none_or(known))
    .then_some(monitors)
}

/// Which encoder a worker uses and how long a frame takes through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncoderReport {
    pub hardware: bool,
    /// `intel`, `nvidia`, `amd`, `other`, or empty for the software encoder.
    pub vendor: String,
    pub name: String,
    /// From a frame's input to its output, when measured.
    pub latency_ms: Option<u16>,
}

const VENDORS: [&str; 5] = ["", "intel", "nvidia", "amd", "other"];

pub fn encoder_message(report: &EncoderReport) -> Vec<u8> {
    let vendor = VENDORS
        .iter()
        .position(|vendor| *vendor == report.vendor)
        .unwrap_or(4) as u8;
    let name: String = report.name.chars().take(ENCODER_NAME).collect();
    let mut message = vec![ENCODER, u8::from(report.hardware), vendor];
    message.extend_from_slice(&report.latency_ms.unwrap_or(u16::MAX).to_le_bytes());
    message.extend_from_slice(name.as_bytes());
    message
}

pub fn read_encoder(message: &[u8]) -> Option<EncoderReport> {
    let [ENCODER, hardware @ (0 | 1), vendor, low, high, name @ ..] = message else {
        return None;
    };
    let name = std::str::from_utf8(name).ok()?;
    let vendor = VENDORS.get(usize::from(*vendor))?;
    let latency = u16::from_le_bytes([*low, *high]);
    (!name.is_empty()
        && name.chars().count() <= ENCODER_NAME
        && !name.chars().any(char::is_control)
        && (*hardware == 1) != vendor.is_empty())
    .then(|| EncoderReport {
        hardware: *hardware == 1,
        vendor: (*vendor).to_owned(),
        name: name.to_owned(),
        latency_ms: (latency != u16::MAX).then_some(latency),
    })
}

/// One Opus packet with 20 ms of what the device plays.
pub fn sound_message(packet: &[u8]) -> Vec<u8> {
    [&[SOUND], packet].concat()
}

/// Whether `message` carries sound, whatever is in it.
pub fn is_sound(message: &[u8]) -> bool {
    message.first() == Some(&SOUND)
}

pub fn read_sound(message: &[u8]) -> Option<&[u8]> {
    match message {
        [SOUND, packet @ ..] if (1..=SOUND_LIMIT).contains(&packet.len()) => Some(packet),
        _ => None,
    }
}

/// The guard has looked at the desktop: whether nothing on it asks for a password.
pub fn guard_message(clean: bool) -> [u8; 2] {
    [GUARD, u8::from(clean)]
}

pub fn read_guard(message: &[u8]) -> Option<bool> {
    match message {
        [GUARD, clean @ (0 | 1)] => Some(*clean == 1),
        _ => None,
    }
}

/// Whether pictures are being kept now; for the technician.
pub fn recording_message(on: bool) -> [u8; 2] {
    [RECORDING, u8::from(on)]
}

pub fn read_recording(message: &[u8]) -> Option<bool> {
    match message {
        [RECORDING, on @ (0 | 1)] => Some(*on == 1),
        _ => None,
    }
}

/// Whether `message` is a piece of an encoded frame.
pub fn is_frame(message: &[u8]) -> bool {
    message.first() == Some(&FRAME)
}

/// The user worker's answer to a transfer message; the transport checks it again.
pub fn transfer_reply_message(reply: &[u8]) -> Vec<u8> {
    [&[TRANSFER_REPLY], reply].concat()
}

pub fn read_transfer_reply(message: &[u8]) -> Option<&[u8]> {
    match message {
        [TRANSFER_REPLY, reply @ ..] if !reply.is_empty() => Some(reply),
        _ => None,
    }
}

/// The transport side's answer to a Ctrl+Alt+Del request.
pub fn sas_result_message(sent: bool) -> [u8; 2] {
    [SAS_RESULT, u8::from(!sent)]
}

pub fn read_sas_result(message: &[u8]) -> Option<bool> {
    match message {
        [SAS_RESULT, 0] => Some(true),
        [SAS_RESULT, 1] => Some(false),
        _ => None,
    }
}

/// The desktop the session's privileged component sees: the user's ordinary work, an elevated
/// window in the foreground, or the secure desktop, such as a UAC prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    User,
    Elevated,
    Secure,
}

pub fn desktop_message(desktop: Desktop) -> [u8; 2] {
    [
        DESKTOP,
        match desktop {
            Desktop::User => 0,
            Desktop::Elevated => 1,
            Desktop::Secure => 2,
        },
    ]
}

pub fn read_desktop(message: &[u8]) -> Option<Desktop> {
    match message {
        [DESKTOP, 0] => Some(Desktop::User),
        [DESKTOP, 1] => Some(Desktop::Elevated),
        [DESKTOP, 2] => Some(Desktop::Secure),
        _ => None,
    }
}

pub fn command_message(command: &Command) -> Vec<u8> {
    match command {
        Command::Settings(settings) => {
            let mut message = vec![SETTINGS];
            message.extend_from_slice(&settings.bitrate.to_le_bytes());
            message.extend_from_slice(&settings.scale.to_le_bytes());
            message.extend_from_slice(&settings.fps.to_le_bytes());
            message
        }
        Command::Keyframe => vec![KEYFRAME],
        Command::Release => vec![RELEASE],
        Command::Sas => vec![SAS],
        Command::Stop => vec![STOP],
        Command::Listen(on) => vec![LISTEN, u8::from(*on)],
        Command::Watch => vec![WATCH],
        Command::Transfer(request) => [&[TRANSFER], request.as_slice()].concat(),
        Command::Monitor(name) => {
            [&[MONITOR], name.as_deref().unwrap_or_default().as_bytes()].concat()
        }
        Command::Input(Input::Pointer {
            x,
            y,
            buttons,
            modifiers,
        }) => {
            let scale =
                |value: f64| ((value.clamp(0.0, 1.0) * 65_535.0).round() as u16).to_le_bytes();
            let mut message = vec![INPUT, POINTER];
            message.extend_from_slice(&scale(*x));
            message.extend_from_slice(&scale(*y));
            message.push(*buttons);
            message.push(*modifiers);
            message
        }
        Command::Input(Input::Text { text }) => {
            let mut message = vec![INPUT, TEXT];
            message.extend_from_slice(text.as_bytes());
            message
        }
        Command::Input(Input::Wheel { dx, dy }) => {
            let mut message = vec![INPUT, WHEEL];
            message.extend_from_slice(&dx.to_le_bytes());
            message.extend_from_slice(&dy.to_le_bytes());
            message
        }
        Command::Input(Input::Key { code, down }) => {
            let mut message = vec![INPUT, KEY, u8::from(*down)];
            message.extend_from_slice(code.as_bytes());
            message
        }
    }
}

pub fn read_command(message: &[u8]) -> Option<Command> {
    match message {
        [KEYFRAME] => Some(Command::Keyframe),
        [RELEASE] => Some(Command::Release),
        [SAS] => Some(Command::Sas),
        [STOP] => Some(Command::Stop),
        [LISTEN, on @ (0 | 1)] => Some(Command::Listen(*on == 1)),
        [WATCH] => Some(Command::Watch),
        [MONITOR] => Some(Command::Monitor(None)),
        [MONITOR, name @ ..] => {
            let name = std::str::from_utf8(name).ok()?;
            monitor_name_valid(name).then(|| Command::Monitor(Some(name.to_owned())))
        }
        [TRANSFER, request @ ..]
            if !request.is_empty() && request.len() <= super::transfer::MESSAGE_LIMIT =>
        {
            Some(Command::Transfer(request.to_vec()))
        }
        [INPUT, POINTER, x0, x1, y0, y1, buttons, modifiers] => {
            let unit = |low: u8, high: u8| f64::from(u16::from_le_bytes([low, high])) / 65_535.0;
            let input = Input::Pointer {
                x: unit(*x0, *x1),
                y: unit(*y0, *y1),
                buttons: *buttons,
                modifiers: *modifiers,
            };
            input.valid().then_some(Command::Input(input))
        }
        [INPUT, TEXT, text @ ..] => {
            let input = Input::Text {
                text: String::from_utf8(text.to_vec()).ok()?,
            };
            input.valid().then_some(Command::Input(input))
        }
        [INPUT, WHEEL, x0, x1, y0, y1] => Some(Command::Input(Input::Wheel {
            dx: i16::from_le_bytes([*x0, *x1]),
            dy: i16::from_le_bytes([*y0, *y1]),
        })),
        [INPUT, KEY, down @ (0 | 1), code @ ..] => {
            let input = Input::Key {
                code: String::from_utf8(code.to_vec()).ok()?,
                down: *down == 1,
            };
            input.valid().then_some(Command::Input(input))
        }
        [SETTINGS, rest @ ..] if rest.len() == 20 => {
            let bitrate = u64::from_le_bytes(rest[..8].try_into().ok()?);
            let scale = f64::from_le_bytes(rest[8..16].try_into().ok()?);
            let fps = u32::from_le_bytes(rest[16..20].try_into().ok()?);
            (scale.is_finite() && scale > 0.0 && scale <= 1.0 && (1..=120).contains(&fps))
                .then_some(Command::Settings(Settings {
                    bitrate,
                    scale,
                    fps,
                }))
        }
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkError {
    /// A malformed or inconsistent message; the worker is misbehaving.
    Invalid,
}

struct Partial {
    header: Encoded,
    size: usize,
    count: u16,
    next: u16,
}

/// Rebuilds frames from chunks in order. A new sequence drops an unfinished frame: a late frame
/// is worth less than the next one.
#[derive(Default)]
pub struct Assembler {
    partial: Option<Partial>,
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*head)
}

impl Assembler {
    pub fn push(&mut self, message: &[u8]) -> Result<Option<Encoded>, LinkError> {
        if message == KEEPALIVE_MESSAGE {
            return Ok(None);
        }
        let mut rest = message;
        let parse = |rest: &mut &[u8]| -> Option<(u32, u16, u16)> {
            let [kind] = take::<1>(rest)?;
            (kind == FRAME).then_some(())?;
            Some((
                u32::from_le_bytes(take(rest)?),
                u16::from_le_bytes(take(rest)?),
                u16::from_le_bytes(take(rest)?),
            ))
        };
        let (sequence, index, count) = parse(&mut rest).ok_or(LinkError::Invalid)?;
        if count == 0 || usize::from(count) > MAX_CHUNKS || index >= count {
            return Err(LinkError::Invalid);
        }
        if index == 0 {
            let header = (|| {
                let captured = u64::from_le_bytes(take(&mut rest)?);
                let width = u16::from_le_bytes(take(&mut rest)?);
                let height = u16::from_le_bytes(take(&mut rest)?);
                let [keyframe] = take::<1>(&mut rest)?;
                let size = u32::from_le_bytes(take(&mut rest)?) as usize;
                Some((captured, width, height, keyframe, size))
            })();
            let (captured, width, height, keyframe, size) = header.ok_or(LinkError::Invalid)?;
            if keyframe > 1
                || size == 0
                || size > MAX_FRAME
                || size.div_ceil(CHUNK) != usize::from(count)
                || width == 0
                || height == 0
            {
                return Err(LinkError::Invalid);
            }
            let mut data = Vec::with_capacity(size);
            data.extend_from_slice(rest);
            self.partial = Some(Partial {
                header: Encoded {
                    sequence,
                    captured,
                    width,
                    height,
                    keyframe: keyframe == 1,
                    data,
                },
                size,
                count,
                next: 1,
            });
        } else {
            let Some(partial) = self
                .partial
                .as_mut()
                .filter(|p| p.header.sequence == sequence && p.count == count && p.next == index)
            else {
                // A chunk of a frame we already dropped, or out of order: skip that frame.
                self.partial = None;
                return Ok(None);
            };
            partial.header.data.extend_from_slice(rest);
            partial.next += 1;
        }
        let partial = self.partial.as_ref().ok_or(LinkError::Invalid)?;
        let complete = partial.next == partial.count;
        let expected = if complete {
            partial.size
        } else {
            usize::from(partial.next) * CHUNK
        };
        if partial.header.data.len() != expected {
            self.partial = None;
            return Err(LinkError::Invalid);
        }
        Ok(complete
            .then(|| self.partial.take().map(|p| p.header))
            .flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_reports_round_trip_and_reject_anything_else() {
        let report = EncoderReport {
            hardware: true,
            vendor: "intel".into(),
            name: "Intel® Quick Sync Video H.264 Encoder MFT".into(),
            latency_ms: Some(7),
        };
        let message = encoder_message(&report);
        assert_eq!(read_encoder(&message), Some(report.clone()));
        let software = EncoderReport {
            hardware: false,
            vendor: String::new(),
            name: "Media Foundation H.264".into(),
            latency_ms: None,
        };
        assert_eq!(read_encoder(&encoder_message(&software)), Some(software));
        // A hardware report needs a vendor and a software one none.
        let mut mixed = message.clone();
        mixed[1] = 0;
        assert_eq!(read_encoder(&mixed), None);
        let mut control = message.clone();
        control.push(7);
        assert_eq!(read_encoder(&control), None);
        assert_eq!(read_encoder(&message[..5]), None);
        assert!(!is_frame(&message));
    }

    #[test]
    fn monitor_choices_and_reports_round_trip_and_reject_anything_else() {
        let name = r"\\.\DISPLAY2".to_owned();
        for choice in [None, Some(name.clone())] {
            let command = Command::Monitor(choice);
            assert_eq!(read_command(&command_message(&command)), Some(command));
        }
        assert_eq!(read_command(&[MONITOR, b' ']), None);
        assert_eq!(read_command(&[&[MONITOR][..], &[b'x'; 33]].concat()), None);
        let monitors = Monitors {
            selected: Some(name.clone()),
            list: vec![MonitorInfo {
                id: name,
                width: 1920,
                height: 1080,
                primary: true,
            }],
        };
        let message = monitors_message(&monitors);
        assert_eq!(read_monitors(&message), Some(monitors.clone()));
        let unknown = Monitors {
            selected: Some("other".into()),
            ..monitors.clone()
        };
        assert_eq!(read_monitors(&monitors_message(&unknown)), None);
        let many = Monitors {
            selected: None,
            list: vec![monitors.list[0].clone(); MONITOR_COUNT + 1],
        };
        assert_eq!(read_monitors(&monitors_message(&many)), None);
        assert!(is_monitors(&message) && !is_frame(&message));
        assert_eq!(read_monitors(&[MONITORS]), None);
    }

    fn frame(size: usize, sequence: u32) -> Encoded {
        Encoded {
            sequence,
            captured: 123_456,
            width: 1920,
            height: 1080,
            keyframe: sequence == 0,
            data: (0..size).map(|i| (i % 251) as u8).collect(),
        }
    }

    #[test]
    fn frames_of_any_size_round_trip_in_bounded_messages() {
        for size in [1, CHUNK - 1, CHUNK, CHUNK + 1, 5 * CHUNK + 17] {
            let original = frame(size, 0);
            let messages = frame_messages(&original).unwrap();
            assert!(messages.iter().all(|m| m.len() <= CHUNK + 26));
            let mut assembler = Assembler::default();
            let mut result = None;
            for (index, message) in messages.iter().enumerate() {
                let done = assembler.push(message).unwrap();
                assert_eq!(done.is_some(), index + 1 == messages.len());
                result = done.or(result);
            }
            assert_eq!(result.unwrap(), original);
        }
        assert!(frame_messages(&frame(0, 1)).is_none());
        assert!(frame_messages(&frame(MAX_FRAME + 1, 1)).is_none());
    }

    #[test]
    fn a_new_frame_drops_the_unfinished_one_and_bad_input_is_refused() {
        let first = frame_messages(&frame(3 * CHUNK, 1)).unwrap();
        let second = frame_messages(&frame(10, 2)).unwrap();
        let mut assembler = Assembler::default();
        assert_eq!(assembler.push(&first[0]).unwrap(), None);
        assert_eq!(assembler.push(&second[0]).unwrap().unwrap().sequence, 2);
        assert_eq!(
            assembler.push(&first[1]).unwrap(),
            None,
            "stale chunk ignored"
        );
        assert_eq!(assembler.push(&first[2]).unwrap(), None);

        let mut assembler = Assembler::default();
        for bad in [
            vec![],
            vec![9, 0, 0],
            {
                let mut m = first[0].clone();
                m[7] = 0;
                m[8] = 0;
                m
            },
            {
                let mut m = second[0].clone();
                m.push(0);
                m
            },
            {
                let mut m = second[0].clone();
                m[21] = 2;
                m
            },
        ] {
            assert_eq!(assembler.push(&bad), Err(LinkError::Invalid), "{bad:?}");
        }
    }

    #[test]
    fn commands_round_trip_and_out_of_range_settings_are_refused() {
        let settings = Settings {
            bitrate: 2_000_000,
            scale: 0.75,
            fps: 30,
        };
        for command in [
            Command::Settings(settings),
            Command::Keyframe,
            Command::Release,
            Command::Stop,
            Command::Input(Input::Pointer {
                x: 0.0,
                y: 1.0,
                buttons: 3,
                modifiers: 5,
            }),
            Command::Input(Input::Text {
                text: "árvíztűrő\tfúrógép\n".into(),
            }),
            Command::Sas,
            Command::Input(Input::Wheel { dx: -120, dy: 5 }),
            Command::Input(Input::Key {
                code: "KeyA".into(),
                down: true,
            }),
        ] {
            assert_eq!(read_command(&command_message(&command)), Some(command));
        }
        let half = read_command(&command_message(&Command::Input(Input::Pointer {
            x: 0.5,
            y: 0.25,
            buttons: 0,
            modifiers: 0,
        })));
        let Some(Command::Input(Input::Pointer { x, y, .. })) = half else {
            panic!("pointer");
        };
        assert!((x - 0.5).abs() < 1e-4 && (y - 0.25).abs() < 1e-4);
        for (scale, fps) in [(0.0, 30), (1.5, 30), (f64::NAN, 30), (0.5, 0), (0.5, 500)] {
            let message = command_message(&Command::Settings(Settings {
                scale,
                fps,
                ..settings
            }));
            assert_eq!(read_command(&message), None);
        }
        for bad in [
            vec![INPUT, POINTER, 0, 0, 0, 0, 64, 0],
            vec![INPUT, POINTER, 0, 0, 0, 0, 0, 16],
            vec![INPUT, POINTER, 0, 0, 0, 0, 0],
            vec![INPUT, TEXT],
            vec![INPUT, TEXT, 0x1b],
            [vec![INPUT, TEXT], "x".repeat(65).into_bytes()].concat(),
            vec![INPUT, TEXT, 0xff],
            vec![INPUT, KEY, 2, b'A'],
            vec![INPUT, KEY, 1],
            vec![INPUT, KEY, 1, b' '],
            vec![INPUT, 9],
        ] {
            assert_eq!(read_command(&bad), None, "{bad:?}");
        }
        assert_eq!(Assembler::default().push(&KEEPALIVE_MESSAGE), Ok(None));
        assert_eq!(read_command(&[SETTINGS, 1, 2]), None);
        assert_eq!(read_command(&[FRAME]), None);
        assert_eq!(read_sas_result(&sas_result_message(true)), Some(true));
        assert_eq!(read_sas_result(&sas_result_message(false)), Some(false));
        assert_eq!(read_sas_result(&[SAS_RESULT, 2]), None);
    }

    #[test]
    fn desktop_states_round_trip_and_unknown_ones_are_refused() {
        for desktop in [Desktop::User, Desktop::Elevated, Desktop::Secure] {
            assert_eq!(read_desktop(&desktop_message(desktop)), Some(desktop));
            assert_eq!(read_command(&desktop_message(desktop)), None);
        }
        assert_eq!(read_desktop(&[DESKTOP, 3]), None);
        assert_eq!(read_desktop(&[DESKTOP]), None);
        assert_eq!(read_desktop(&[DESKTOP, 0, 0]), None);
        assert_eq!(read_desktop(&[KEYFRAME]), None);
    }
}
