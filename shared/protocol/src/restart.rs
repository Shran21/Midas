//! A confirmed restart of one device. The server announces it, the agent answers with a
//! single-use challenge, and the signed grant follows. The agent warns whoever is signed in and
//! reports each step. That the device really restarted shows in the uptime of its next hello.

use prost::Message;

pub const CAPABILITY: &str = "restarts.run";

#[derive(Clone, PartialEq, Message)]
pub struct Prepare {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

/// Agent to server; an empty challenge means that the agent cannot take the restart now.
#[derive(Clone, PartialEq, Message)]
pub struct Challenge {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub challenge: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Deliver {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    /// An encoded [`SignedGrant`](../../midas_remote_auth/struct.SignedGrant.html).
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Progress {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Step", tag = "2")]
    pub step: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Step {
    Unspecified = 0,
    /// The grant is accepted and the notice period began.
    Warning = 1,
    /// A signed-in user asked for later; nothing was restarted.
    Postponed = 2,
    /// The operating system is asked to restart now.
    Restarting = 3,
    /// The grant did not match or came too late.
    Refused = 4,
    /// The operating system did not accept the restart, or it could not be written down.
    Failed = 5,
    /// The server withdrew it, or the connection broke, during the notice period.
    Cancelled = 6,
}

#[derive(Clone, PartialEq, Message)]
pub struct Cancel {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}
