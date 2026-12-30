//! The agent's own updates. The server passes on a release exactly as its publisher signed it;
//! whether it is good is for the agent to decide.

use prost::Message;

pub const CAPABILITY: &str = "agent.update";

#[derive(Clone, PartialEq, Message)]
pub struct Offer {
    /// The signed text and its signature, see the crate `midas-release`.
    #[prost(string, tag = "1")]
    pub release: String,
    #[prost(string, tag = "2")]
    pub signature: String,
    /// The same of the version that runs now, for the way back.
    #[prost(string, tag = "3")]
    pub current_release: String,
    #[prost(string, tag = "4")]
    pub current_signature: String,
}

/// Agent to server. That an update succeeded shows in the version of the next hello.
#[derive(Clone, PartialEq, Message)]
pub struct Report {
    #[prost(string, tag = "1")]
    pub version: String,
    #[prost(enumeration = "Outcome", tag = "2")]
    pub outcome: i32,
    /// A short name for the cause, such as `signature`.
    #[prost(string, tag = "3")]
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Outcome {
    Unspecified = 0,
    /// The agent did not accept the release or its package; nothing changed.
    Refused = 1,
    /// Handed over to the installer; this connection is about to end.
    Installing = 2,
    /// The new version did not prove itself, and the device went back to the one before.
    Returned = 3,
    /// The installer failed, and the version before stayed.
    Failed = 4,
}
