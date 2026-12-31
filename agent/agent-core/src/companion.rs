//! What the Linux agent's service and its companion in a user's desktop say to each other. The
//! service has no rights in the desktop, and the companion none beyond its user's. The kernel
//! tells each side whose process the other one is; nothing either says about itself is believed.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A frame of the agent's media link and its kind.
pub const MAX_MESSAGE: usize = 64 * 1024 + 1;
/// The companion's first word.
pub const HELLO: u8 = 1;
pub const FOLDER: &str = "/run/midas-agent";
pub const SOCKET: &str = "/run/midas-agent/desktop.sock";

/// From the service.
pub const ASK: u8 = 2;
pub const BEGIN: u8 = 3;
pub const CHAT: u8 = 4;
/// The question or the session is over; whatever is shown about it closes.
pub const CLOSE: u8 = 5;
/// From the companion.
pub const ANSWER: u8 = 6;
pub const SAID: u8 = 7;
/// The user pressed End.
pub const END: u8 = 8;
/// Either way: a message of the media link.
pub const MEDIA: u8 = 9;

/// What the window says; the names come checked from the server.
#[derive(Debug, Serialize, Deserialize)]
pub struct Question {
    pub request: Uuid,
    pub operator: String,
    pub customer: String,
    pub clipboard: bool,
    pub upload: bool,
    pub download: bool,
    pub seconds: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub request: Uuid,
    /// Nothing when nobody answered in time.
    pub allowed: Option<bool>,
}

pub fn send(stream: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    let length = body.len() + 1;
    if length > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // In one write, so that two threads never mix their messages.
    let mut message = Vec::with_capacity(4 + length);
    message.extend((length as u32).to_le_bytes());
    message.push(kind);
    message.extend(body);
    stream.write_all(&message)
}

pub fn receive(stream: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if !(1..=MAX_MESSAGE).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    let kind = body.remove(0);
    Ok((kind, body))
}

/// The account at the other end when the connection was made.
pub fn account(stream: &UnixStream) -> io::Result<u32> {
    Ok(rustix::net::sockopt::socket_peercred(stream)?.uid.as_raw())
}

/// The companion's first words: which of its user's sessions it runs in.
pub fn introduce(stream: &mut UnixStream, session: &str) -> io::Result<()> {
    send(stream, HELLO, session.as_bytes())
}

/// Whether the service itself listens there, for the companion: only its account and root can
/// place a socket in the folder systemd made for it.
pub fn is_service(stream: &UnixStream, folder: &std::path::Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::symlink_metadata(folder)?;
    Ok(metadata.is_dir()
        && metadata.mode() & 0o022 == 0
        && account(stream)? == metadata.uid()
        && metadata.uid() != rustix::process::getuid().as_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_arrive_whole_or_not_at_all() {
        let (mut one, mut other) = UnixStream::pair().unwrap();
        send(&mut one, 7, b"body").unwrap();
        assert_eq!(receive(&mut other).unwrap(), (7, b"body".to_vec()));
        assert!(send(&mut one, 7, &vec![0; MAX_MESSAGE]).is_err());
        for length in [0, MAX_MESSAGE as u32 + 1, u32::MAX] {
            one.write_all(&length.to_le_bytes()).unwrap();
            assert!(receive(&mut other).is_err(), "{length}");
        }
        one.write_all(&[5, 0, 0, 0, 7]).unwrap();
        drop(one);
        assert!(receive(&mut other).is_err(), "cut short");
    }

    #[test]
    fn a_folder_of_the_companions_own_user_is_not_the_service() {
        let (one, _other) = UnixStream::pair().unwrap();
        let folder = std::env::temp_dir().join(format!("midas-link-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!is_service(&one, &folder).unwrap());
        std::fs::remove_dir(folder).unwrap();
    }
}
