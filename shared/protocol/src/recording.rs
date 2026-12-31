//! How a recording that waits on the agent reaches the server. The agent offers it after the
//! session, and the server asks for every piece, so nothing is sent that nobody expects.

use prost::Message;

/// Bytes of film in one piece.
pub const PIECE: usize = 32 * 1024;
pub const MAX_PARTS: usize = 500;
/// The largest part: the recorder ends one well before, at the next whole picture.
pub const MAX_PART: u64 = 512 * 1024 * 1024;

#[derive(Clone, PartialEq, Message)]
pub struct Part {
    /// Its place in the session, in milliseconds.
    #[prost(uint64, tag = "1")]
    pub after: u64,
    /// Unknown when the recording was cut off.
    #[prost(uint64, optional, tag = "2")]
    pub length: Option<u64>,
    #[prost(uint32, tag = "3")]
    pub width: u32,
    #[prost(uint32, tag = "4")]
    pub height: u32,
    #[prost(uint64, tag = "5")]
    pub bytes: u64,
    #[prost(bytes = "vec", tag = "6")]
    pub sha256: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Offer {
    /// The request of the session.
    #[prost(bytes = "vec", tag = "1")]
    pub recording: Vec<u8>,
    #[prost(message, repeated, tag = "2")]
    pub parts: Vec<Part>,
    /// False when the recording was cut off.
    #[prost(bool, tag = "3")]
    pub done: bool,
}

impl Offer {
    pub fn valid(&self) -> bool {
        self.recording.len() == 16
            && self.parts.len() <= MAX_PARTS
            && self.parts.iter().all(|part| {
                part.sha256.len() == 32
                    && part.bytes <= MAX_PART
                    && part.after <= 1 << 40
                    && part.length.is_none_or(|length| length <= 1 << 40)
                    && (1..=16_384).contains(&part.width)
                    && (1..=16_384).contains(&part.height)
            })
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Want {
    #[prost(bytes = "vec", tag = "1")]
    pub recording: Vec<u8>,
    #[prost(uint32, tag = "2")]
    pub part: u32,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Piece {
    #[prost(bytes = "vec", tag = "1")]
    pub recording: Vec<u8>,
    #[prost(uint32, tag = "2")]
    pub part: u32,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(bytes = "vec", tag = "4")]
    pub data: Vec<u8>,
}

/// The agent can delete its copy: the server has the recording, or does not want it.
#[derive(Clone, PartialEq, Message)]
pub struct Settled {
    #[prost(bytes = "vec", tag = "1")]
    pub recording: Vec<u8>,
}
