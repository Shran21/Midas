//! Looking before a device joins a domain. The device tells about itself and what it reaches of
//! the domain; the customer's connector tells about the organizational unit and the account that
//! would create the computer there. Neither changes anything.

use prost::Message;

/// Offered by a Windows agent whose configuration allows joining a domain.
pub const CHECK_CAPABILITY: &str = "domain.check";
/// Offered by an agent that holds an account for joining, apart from the one that only reads.
pub const UNITS_CAPABILITY: &str = "domain.units";
/// Offered by a connector that can also create the computer in the directory.
pub const PROVISION_CAPABILITY: &str = "domain.provision";
/// Units in one answer.
pub const MAX_UNITS: usize = 500;
/// What the listed names may take together, well below the message limit.
pub const MAX_UNITS_BYTES: usize = 48 * 1024;

#[derive(Clone, PartialEq, Message)]
pub struct Check {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(string, tag = "2")]
    pub domain: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Membership {
    Unknown = 0,
    Workgroup = 1,
    /// `Checked::domain` names it.
    Domain = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct Checked {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(string, tag = "2")]
    pub host_name: String,
    #[prost(string, tag = "3")]
    pub edition: String,
    /// Whether this edition can join a domain at all.
    #[prost(bool, tag = "4")]
    pub joinable: bool,
    #[prost(enumeration = "Membership", tag = "5")]
    pub membership: i32,
    #[prost(string, tag = "6")]
    pub domain: String,
    #[prost(bool, tag = "7")]
    pub restart_pending: bool,
    /// The domain controller found through DNS; empty when there is none.
    #[prost(string, tag = "8")]
    pub controller: String,
    /// The Windows error of the search for one.
    #[prost(uint32, tag = "9")]
    pub controller_error: u32,
    /// How far this device's clock is ahead of the controller's.
    #[prost(sint64, optional, tag = "10")]
    pub clock_ahead: Option<i64>,
    /// Ports of the controller joining needs and this device does not reach.
    #[prost(uint32, repeated, tag = "11")]
    pub closed_ports: Vec<u32>,
}

/// About one unit, or without one, which there are.
#[derive(Clone, PartialEq, Message)]
pub struct Units {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(message, optional, tag = "2")]
    pub directory: Option<crate::DirectoryAssignment>,
    #[prost(string, tag = "3")]
    pub unit: String,
    /// The computer's name in the domain.
    #[prost(string, tag = "4")]
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Existing {
    Unknown = 0,
    None = 1,
    /// An account of this name is in the chosen unit.
    Here = 2,
    Elsewhere = 3,
}

#[derive(Clone, PartialEq, Message)]
pub struct UnitsFound {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    /// Stable error code such as `bind` or `boundary`; never directory content.
    #[prost(string, tag = "2")]
    pub error: String,
    #[prost(string, repeated, tag = "3")]
    pub units: Vec<String>,
    #[prost(bool, tag = "4")]
    pub truncated: bool,
    #[prost(bool, tag = "5")]
    pub found: bool,
    /// Whether the joining account may create computers in the unit.
    #[prost(bool, tag = "6")]
    pub may_create: bool,
    #[prost(enumeration = "Existing", tag = "7")]
    pub existing: i32,
}

/// Announces a join to the connector, or with `apply` to the device that joins.
#[derive(Clone, PartialEq, Message)]
pub struct Prepare {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bool, tag = "2")]
    pub apply: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ready {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub challenge: Vec<u8>,
    /// The joining device's public key for this one package; it stays the same for a join until
    /// the agent restarts.
    #[prost(bytes = "vec", tag = "3")]
    pub key: Vec<u8>,
}

/// What joins where, as the grant's digest covers it.
#[derive(Clone, PartialEq, Message)]
pub struct Details {
    #[prost(string, tag = "1")]
    pub domain: String,
    #[prost(string, tag = "2")]
    pub unit: String,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(bool, tag = "4")]
    pub reuse: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Provision {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    /// The encoded signed grant.
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
    #[prost(message, optional, tag = "3")]
    pub details: Option<Details>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Outcome {
    Unspecified = 0,
    Done = 1,
    /// The grant is not valid here, or came too late; nothing was done.
    Refused = 2,
    /// Windows said no; `error` holds its code.
    Failed = 3,
    /// The package could not be opened; nothing was done.
    Unreadable = 4,
    /// It began, and how it ended is not known; it must not be repeated by itself.
    Interrupted = 5,
}

#[derive(Clone, PartialEq, Message)]
pub struct Provisioned {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Outcome", tag = "2")]
    pub outcome: i32,
    #[prost(uint32, tag = "3")]
    pub error: u32,
    /// Readable only by the device that joins.
    #[prost(bytes = "vec", tag = "4")]
    pub sealed: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Apply {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
    #[prost(message, optional, tag = "3")]
    pub details: Option<Details>,
    #[prost(bytes = "vec", tag = "4")]
    pub sealed: Vec<u8>,
}

/// Also the answer to the announcement of a join this device already knows.
#[derive(Clone, PartialEq, Message)]
pub struct Applied {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Outcome", tag = "2")]
    pub outcome: i32,
    #[prost(uint32, tag = "3")]
    pub error: u32,
}

/// Asks a device what it is a member of now; it changes nothing.
#[derive(Clone, PartialEq, Message)]
pub struct Verify {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(string, tag = "2")]
    pub domain: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Verified {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Membership", tag = "2")]
    pub membership: i32,
    #[prost(string, tag = "3")]
    pub domain: String,
    /// The name the device runs under.
    #[prost(string, tag = "4")]
    pub host_name: String,
    /// Whether a domain controller accepts the computer's account.
    #[prost(bool, tag = "5")]
    pub trusted: bool,
    /// The Windows error when it does not.
    #[prost(uint32, tag = "6")]
    pub trust_error: u32,
    /// Seconds since the operating system started.
    #[prost(uint64, optional, tag = "7")]
    pub uptime_seconds: Option<u64>,
}

/// A computer name Windows and Active Directory both take.
pub fn valid_computer_name(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computer_names_fit_both_worlds() {
        for name in ["PC-01", "a", "SRV2026-DC-0001"] {
            assert!(valid_computer_name(name), "{name}");
        }
        for name in [
            "",
            "-pc",
            "pc-",
            "12345",
            "pc_1",
            "pc 1",
            "árvíz",
            "SRV2026-DC-00012",
            "a)(cn=*",
        ] {
            assert!(!valid_computer_name(name), "{name}");
        }
    }
}
