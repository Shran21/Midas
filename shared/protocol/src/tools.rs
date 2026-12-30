//! Files, processes and services of a device, carried by a terminal channel of its own. The
//! browser, the server and the agent speak the same messages: JSON objects with a `type`, and
//! file data as binary `[kind][request: u32 LE][offset: u64 LE][bytes]`, kind 1 to the device and
//! 2 from it. Between server and agent each message is preceded by its length.

use serde::{Deserialize, Serialize};

pub const CAPABILITY: &str = "tools.open";
/// File bytes in one data message.
pub const CHUNK: usize = 16 * 1024;
/// File bytes a sender may have ahead of what the other side has stored.
pub const WINDOW: u64 = 512 * 1024;
pub const MAX_MESSAGE: usize = 56 * 1024;
pub const MAX_FILE: u64 = 16 * 1024 * 1024 * 1024;
pub const MAX_PATH: usize = 4096;
/// Entries of one listing; the rest of a larger one is left out and said so.
pub const MAX_ENTRIES: usize = 5000;
const TO_DEVICE: u8 = 1;
const FROM_DEVICE: u8 = 2;
const HEADER: usize = 1 + 4 + 8;

/// What a session may do; the grant names it and the agent holds itself to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub read: bool,
    pub write: bool,
    pub system: bool,
}

impl Scope {
    pub const ALL: Self = Self {
        read: true,
        write: true,
        system: true,
    };
    pub const fn any(self) -> bool {
        self.read || self.write || self.system
    }
    /// Whether everything `other` allows is allowed here too.
    pub const fn covers(self, other: Self) -> bool {
        (self.read || !other.read) && (self.write || !other.write) && (self.system || !other.system)
    }
    /// Such as `rws`; the letters always come in this order.
    pub fn letters(self) -> String {
        [(self.read, 'r'), (self.write, 'w'), (self.system, 's')]
            .into_iter()
            .filter_map(|(on, letter)| on.then_some(letter))
            .collect()
    }
    pub fn parse(letters: &str) -> Option<Self> {
        let scope = Self {
            read: letters.contains('r'),
            write: letters.contains('w'),
            system: letters.contains('s'),
        };
        (scope.any() && scope.letters() == letters).then_some(scope)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Stop,
    Restart,
}

/// What the operator asks; `id` pairs the answers with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// A folder; without a path the device's volumes.
    List {
        id: u32,
        path: Option<String>,
    },
    Download {
        id: u32,
        path: String,
    },
    /// The browser has stored a download up to this offset.
    Ack {
        id: u32,
        offset: u64,
    },
    /// A file into a folder; its data follows once the device is ready.
    Upload {
        id: u32,
        folder: String,
        name: String,
        size: u64,
        overwrite: bool,
    },
    UploadEnd {
        id: u32,
    },
    Cancel {
        id: u32,
    },
    MakeFolder {
        id: u32,
        path: String,
    },
    /// A new name in the same folder.
    Rename {
        id: u32,
        path: String,
        name: String,
    },
    /// A folder with content only when asked for; a link itself, never what it points to.
    Remove {
        id: u32,
        path: String,
        recursive: bool,
    },
    Processes {
        id: u32,
    },
    /// The start time makes sure that a reused number does not hit another process.
    EndProcess {
        id: u32,
        pid: u32,
        started: u64,
    },
    Services {
        id: u32,
    },
    Service {
        id: u32,
        name: String,
        action: Action,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Folder,
    File,
    Link,
    /// A device, a pipe or a socket.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    /// Unix seconds.
    pub modified: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    /// `None` when this account may not know it.
    pub user: Option<String>,
    pub memory: u64,
    pub cpu_seconds: u64,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub name: String,
    pub label: String,
    /// `running`, `stopped`, `starting`, `stopping`, `paused` or `failed`.
    pub state: String,
    pub automatic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The chosen account may not do it.
    Denied,
    /// The session's grant does not include it.
    NotGranted,
    NotFound,
    Exists,
    NotEmpty,
    NoSpace,
    TooLarge,
    /// Another program holds it.
    InUse,
    /// Not a local path, or out of order.
    Invalid,
    /// MIDAS itself, the first processes of the system, or a folder at the top of a volume.
    Protected,
    Unavailable,
}

impl Problem {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::NotGranted => "not_granted",
            Self::NotFound => "not_found",
            Self::Exists => "exists",
            Self::NotEmpty => "not_empty",
            Self::NoSpace => "no_space",
            Self::TooLarge => "too_large",
            Self::InUse => "in_use",
            Self::Invalid => "invalid",
            Self::Protected => "protected",
            Self::Unavailable => "unavailable",
        }
    }
}

/// A listing comes in several parts; the one with `last` completes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Listing {
        id: u32,
        /// Empty for the list of volumes, whose entries are named by their paths.
        path: String,
        parent: Option<String>,
        entries: Vec<Entry>,
        last: bool,
        truncated: bool,
    },
    Processes {
        id: u32,
        processes: Vec<Process>,
        last: bool,
    },
    Services {
        id: u32,
        services: Vec<Service>,
        last: bool,
    },
    /// The data of a download follows.
    Sending {
        id: u32,
        name: String,
        size: u64,
    },
    Sent {
        id: u32,
        size: u64,
        sha256: String,
    },
    /// Ready for the data of an upload.
    Ready {
        id: u32,
    },
    /// An upload is written up to this offset.
    Taken {
        id: u32,
        offset: u64,
    },
    Stored {
        id: u32,
        path: String,
        size: u64,
        sha256: String,
    },
    Done {
        id: u32,
    },
    Failed {
        id: u32,
        problem: Problem,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    pub id: u32,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message<T> {
    Control(T),
    Data(Data),
}

fn path_valid(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_PATH && !path.chars().any(char::is_control)
}

/// One component of a path.
pub fn name_valid(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 255
        && !name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
        && name != "."
        && name != ".."
}

impl Request {
    pub const fn id(&self) -> u32 {
        match self {
            Self::List { id, .. }
            | Self::Download { id, .. }
            | Self::Ack { id, .. }
            | Self::Upload { id, .. }
            | Self::UploadEnd { id }
            | Self::Cancel { id }
            | Self::MakeFolder { id, .. }
            | Self::Rename { id, .. }
            | Self::Remove { id, .. }
            | Self::Processes { id }
            | Self::EndProcess { id, .. }
            | Self::Services { id }
            | Self::Service { id, .. } => *id,
        }
    }

    /// Whether the scope includes it.
    pub const fn granted(&self, scope: Scope) -> bool {
        match self {
            Self::List { .. } | Self::Download { .. } | Self::Ack { .. } => scope.read,
            Self::Upload { .. }
            | Self::UploadEnd { .. }
            | Self::MakeFolder { .. }
            | Self::Rename { .. }
            | Self::Remove { .. } => scope.write,
            Self::Processes { .. }
            | Self::EndProcess { .. }
            | Self::Services { .. }
            | Self::Service { .. } => scope.system,
            Self::Cancel { .. } => true,
        }
    }

    /// Whether its values are in range.
    pub fn valid(&self) -> bool {
        match self {
            Self::List { path, .. } => path.as_deref().is_none_or(path_valid),
            Self::Download { path, .. }
            | Self::MakeFolder { path, .. }
            | Self::Remove { path, .. } => path_valid(path),
            Self::Rename { path, name, .. } => path_valid(path) && name_valid(name),
            Self::Upload {
                folder, name, size, ..
            } => path_valid(folder) && name_valid(name) && *size <= MAX_FILE,
            Self::Ack { offset, .. } => *offset <= MAX_FILE,
            Self::Service { name, .. } => {
                (1..=256).contains(&name.len()) && !name.chars().any(char::is_control)
            }
            _ => true,
        }
    }
}

impl Reply {
    pub const fn id(&self) -> u32 {
        match self {
            Self::Listing { id, .. }
            | Self::Processes { id, .. }
            | Self::Services { id, .. }
            | Self::Sending { id, .. }
            | Self::Sent { id, .. }
            | Self::Ready { id }
            | Self::Taken { id, .. }
            | Self::Stored { id, .. }
            | Self::Done { id }
            | Self::Failed { id, .. } => *id,
        }
    }
}

fn encode<T: Serialize>(message: &Message<T>, kind: u8) -> Vec<u8> {
    match message {
        Message::Control(control) => serde_json::to_vec(control).unwrap_or_default(),
        Message::Data(data) => {
            let mut message = Vec::with_capacity(HEADER + data.bytes.len());
            message.push(kind);
            message.extend_from_slice(&data.id.to_le_bytes());
            message.extend_from_slice(&data.offset.to_le_bytes());
            message.extend_from_slice(&data.bytes);
            message
        }
    }
}

fn decode<T: for<'de> Deserialize<'de>>(message: &[u8], kind: u8) -> Option<Message<T>> {
    if message.len() > MAX_MESSAGE {
        return None;
    }
    if message.first() == Some(&b'{') {
        return serde_json::from_slice(message).ok().map(Message::Control);
    }
    let (&[found], rest) = message.split_first_chunk::<1>()?;
    let (id, rest) = rest.split_first_chunk::<4>()?;
    let (offset, bytes) = rest.split_first_chunk::<8>()?;
    let offset = u64::from_le_bytes(*offset);
    (found == kind
        && (1..=CHUNK).contains(&bytes.len())
        && offset
            .checked_add(bytes.len() as u64)
            .is_some_and(|end| end <= MAX_FILE))
    .then(|| {
        Message::Data(Data {
            id: u32::from_le_bytes(*id),
            offset,
            bytes: bytes.to_vec(),
        })
    })
}

pub fn request_bytes(message: &Message<Request>) -> Vec<u8> {
    encode(message, TO_DEVICE)
}
/// `None` for anything malformed or out of range.
pub fn read_request(message: &[u8]) -> Option<Message<Request>> {
    decode(message, TO_DEVICE)
        .filter(|message| !matches!(message, Message::Control(request) if !Request::valid(request)))
}
pub fn reply_bytes(message: &Message<Reply>) -> Vec<u8> {
    encode(message, FROM_DEVICE)
}
pub fn read_reply(message: &[u8]) -> Option<Message<Reply>> {
    decode(message, FROM_DEVICE)
}

/// A message with its length in front, as it travels in the byte stream.
pub fn framed(message: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(4 + message.len());
    frame.extend_from_slice(&(message.len() as u32).to_le_bytes());
    frame.extend_from_slice(message);
    frame
}

/// The stream is not one of messages.
#[derive(Debug, PartialEq, Eq)]
pub struct Broken;

/// Puts messages together from a byte stream.
#[derive(Default)]
pub struct Frames(Vec<u8>);

impl Frames {
    pub fn add(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// The next complete message; `Err` when the stream is not one of messages.
    pub fn take(&mut self) -> Result<Option<Vec<u8>>, Broken> {
        let Some((length, rest)) = self.0.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let length = u32::from_le_bytes(*length) as usize;
        if !(1..=MAX_MESSAGE).contains(&length) {
            return Err(Broken);
        }
        if rest.len() < length {
            return Ok(None);
        }
        let message = rest[..length].to_vec();
        self.0.drain(..4 + length);
        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_has_one_spelling() {
        for (letters, valid) in [
            ("rws", true),
            ("r", true),
            ("rs", true),
            ("", false),
            ("wr", false),
            ("rr", false),
            ("x", false),
            ("rx", false),
        ] {
            assert_eq!(Scope::parse(letters).is_some(), valid, "{letters}");
        }
        let read = Scope::parse("r").unwrap();
        assert!(Scope::ALL.covers(read) && !read.covers(Scope::ALL));
    }

    #[test]
    fn messages_survive_any_split_of_the_stream() {
        let first = Message::Control(Request::Rename {
            id: 7,
            path: "C:\\árvíz".into(),
            name: "tűrő".into(),
        });
        let second = Message::Data(Data {
            id: 7,
            offset: 3,
            bytes: vec![b'{'; 100],
        });
        let stream: Vec<u8> = [&first, &second]
            .iter()
            .flat_map(|message| framed(&request_bytes(message)))
            .collect();
        for size in [1, 3, 50, stream.len()] {
            let mut frames = Frames::default();
            let mut read = Vec::new();
            for part in stream.chunks(size) {
                frames.add(part);
                while let Some(message) = frames.take().unwrap() {
                    read.push(read_request(&message).unwrap());
                }
            }
            assert_eq!(read, [first.clone(), second.clone()]);
        }
        let mut frames = Frames::default();
        frames.add(&u32::MAX.to_le_bytes());
        assert!(frames.take().is_err());
    }

    #[test]
    fn out_of_range_requests_are_not_read() {
        for text in [
            r#"{"type":"rename","id":1,"path":"/a","name":"../b"}"#,
            r#"{"type":"download","id":1,"path":""}"#,
            r#"{"type":"download","id":1,"path":"/a\u0000"}"#,
            r#"{"type":"list","id":1,"path":"/a","extra":1}"#,
            r#"{"type":"unknown","id":1}"#,
        ] {
            assert_eq!(read_request(text.as_bytes()), None, "{text}");
        }
        let list = read_request(br#"{"type":"list","id":1,"path":null}"#).unwrap();
        let Message::Control(list) = list else {
            panic!()
        };
        assert!(list.granted(Scope::parse("r").unwrap()));
        assert!(!list.granted(Scope::parse("ws").unwrap()));
    }
}
