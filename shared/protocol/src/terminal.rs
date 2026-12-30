//! One interactive terminal on one device. The agent answers the announcement with a single-use
//! challenge and what can be opened; the shell starts from the grant signed for both. The agent
//! sends no more than a window of output ahead of what the operator's browser has taken.

use prost::Message;

/// Offered only by an agent whose configuration turns the terminal on.
pub const CAPABILITY: &str = "terminal.open";
/// Text per message, in either direction.
pub const PIECE: usize = 8 * 1024;
/// Output on its way that the server has not acknowledged yet.
pub const WINDOW: usize = 256 * 1024;
/// Input waiting for a shell that does not read it.
pub const MAX_WAITING_INPUT: usize = 1024 * 1024;
pub const MAX_CHOICES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

impl Size {
    /// `None` outside what a console can have.
    pub fn new(columns: u32, rows: u32) -> Option<Self> {
        ((2..=500).contains(&columns) && (1..=300).contains(&rows)).then_some(Self {
            columns: columns as u16,
            rows: rows as u16,
        })
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Prepare {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    /// Asks for the tools of `tools.rs` instead of a shell; one of each can be open.
    #[prost(bool, tag = "2")]
    pub tools: bool,
}

/// A shell and an account it can run as.
#[derive(Clone, PartialEq, Message)]
pub struct Choice {
    /// A shell, or `tools.` with the letters of a scope.
    #[prost(string, tag = "1")]
    pub shell: String,
    /// `service`, `user` or `root`.
    #[prost(string, tag = "2")]
    pub run_as: String,
    /// The account's name, such as `NT AUTHORITY\SYSTEM`.
    #[prost(string, tag = "3")]
    pub identity: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Challenge {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    /// Empty when another terminal is open on the device.
    #[prost(bytes = "vec", tag = "2")]
    pub challenge: Vec<u8>,
    #[prost(message, repeated, tag = "3")]
    pub choices: Vec<Choice>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Open {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    /// The encoded signed grant.
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
    #[prost(uint32, tag = "3")]
    pub columns: u32,
    #[prost(uint32, tag = "4")]
    pub rows: u32,
}

/// The shell has started, or why it has not.
#[derive(Clone, PartialEq, Message)]
pub struct Opened {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    #[prost(enumeration = "Refusal", tag = "2")]
    pub refusal: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Refusal {
    /// Not refused.
    None = 0,
    /// The grant is not valid for this terminal, device or connection.
    Grant = 1,
    Expired = 2,
    /// The shell or the account is not available on the device any more.
    Unavailable = 3,
    Failed = 4,
}

/// What was typed or printed. It may hold a password, so it never appears in debug output.
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct Data {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Data")
            .field("bytes", &self.data.len())
            .finish_non_exhaustive()
    }
}

/// The browser took this many bytes more.
#[derive(Clone, PartialEq, Message)]
pub struct Taken {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    #[prost(uint32, tag = "2")]
    pub bytes: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Resize {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    #[prost(uint32, tag = "2")]
    pub columns: u32,
    #[prost(uint32, tag = "3")]
    pub rows: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Close {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Ending {
    Unspecified = 0,
    /// The shell ended by itself; `exit_code` says how.
    Exited = 1,
    Closed = 2,
    /// Nothing was typed for too long.
    Idle = 3,
    /// Open for as long as the grant allowed.
    TimedOut = 4,
    Failed = 5,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ended {
    #[prost(bytes = "vec", tag = "1")]
    pub terminal: Vec<u8>,
    #[prost(enumeration = "Ending", tag = "2")]
    pub ending: i32,
    #[prost(int32, optional, tag = "3")]
    pub exit_code: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_stays_out_of_debug_output() {
        let data = Data {
            terminal: vec![1; 16],
            data: b"hunter2".to_vec(),
        };
        assert_eq!(format!("{data:?}"), "Data { bytes: 7, .. }");
    }

    #[test]
    fn a_size_has_bounds() {
        assert!(Size::new(120, 30).is_some());
        for (columns, rows) in [(1, 30), (120, 0), (501, 30), (120, 301), (u32::MAX, 30)] {
            assert_eq!(Size::new(columns, rows), None);
        }
    }
}
