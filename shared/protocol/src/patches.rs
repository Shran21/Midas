//! Updates of the operating system and of applications. The agent reports what is missing; the server delivers a
//! signed grant naming exactly the approved updates, and the agent installs those and no others.
//! An installation goes on when the connection breaks, so the server asks for its result later.

use prost::Message;

pub const CAPABILITY: &str = "patches.install";
/// The agent installs packages from the customer's library.
pub const PACKAGES_CAPABILITY: &str = "packages.install";
/// Updates in one report message; a longer list continues in the next one.
pub const REPORTED: usize = 40;
pub const MAX_MISSING: usize = 500;
/// Updates one grant may name.
pub const MAX_ITEMS: usize = 500;
pub const MAX_TITLE: usize = 300;
pub const MAX_ARTICLES: usize = 8;
pub const MAX_PACKAGE: usize = 255;
pub const MAX_VERSION: usize = 128;

/// One exact revision of an update.
#[derive(Clone, PartialEq, Eq, Message)]
pub struct Item {
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
    #[prost(int32, tag = "2")]
    pub revision: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Missing {
    #[prost(message, optional, tag = "1")]
    pub item: Option<Item>,
    #[prost(string, tag = "2")]
    pub title: String,
    /// Knowledge base numbers, digits only.
    #[prost(string, repeated, tag = "3")]
    pub articles: Vec<String>,
    /// Microsoft's severity in lower case, or empty.
    #[prost(string, tag = "4")]
    pub severity: String,
    #[prost(uint64, tag = "5")]
    pub bytes: u64,
    #[prost(enumeration = "Restart", tag = "6")]
    pub restart: i32,
    /// Its licence terms are not accepted yet; the agent never accepts them by itself.
    #[prost(bool, tag = "7")]
    pub terms: bool,
    /// It may ask questions while installing, so it cannot be installed unattended.
    #[prost(bool, tag = "8")]
    pub interactive: bool,
    #[prost(enumeration = "Kind", tag = "9")]
    pub kind: i32,
    /// For an application: its package, the version installed now and the one offered. The item's
    /// id is derived from kind, package and offered version, so a grant names all three.
    #[prost(string, tag = "10")]
    pub package: String,
    #[prost(string, tag = "11")]
    pub installed: String,
    #[prost(string, tag = "12")]
    pub version: String,
}

/// Where an update comes from and in whose name it is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum Kind {
    Windows = 0,
    /// A machine-wide application, with the service's account.
    Machine = 1,
    /// An application of the signed-in user, in their session.
    User = 2,
    /// A package of a Linux device's own repositories.
    Linux = 3,
    /// An installer from the customer's package library.
    Package = 4,
}

/// Whether a kind of update could be searched for, and what is missing when not.
#[derive(Clone, PartialEq, Message)]
pub struct Source {
    #[prost(enumeration = "Kind", tag = "1")]
    pub kind: i32,
    #[prost(enumeration = "Access", tag = "2")]
    pub access: i32,
    /// The system's error with `Failed`.
    #[prost(int32, tag = "3")]
    pub code: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Access {
    Failed = 0,
    Available = 1,
    /// WinGet's module needs PowerShell 7 with the service's account.
    NoPowershell7 = 2,
    NoModule = 3,
    /// App Installer is missing or not registered.
    NoWinget = 4,
    UnsupportedWindows = 5,
    Policy = 6,
    /// Nobody is signed in.
    NoUser = 7,
    /// The helper that may install packages is not there.
    NoHelper = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Restart {
    Unknown = 0,
    Never = 1,
    Possible = 2,
    Always = 3,
}

/// Agent to server: part of the latest search. The list is complete with `last`.
#[derive(Clone, PartialEq, Message)]
pub struct Report {
    /// The same for every part of one search, and different for every search.
    #[prost(uint64, tag = "1")]
    pub search: u64,
    #[prost(bool, tag = "2")]
    pub last: bool,
    /// Seconds since the search ended.
    #[prost(uint64, tag = "3")]
    pub age_seconds: u64,
    /// The kinds this device handles. The list says nothing about one that was not available.
    #[prost(message, repeated, tag = "4")]
    pub sources: Vec<Source>,
    #[prost(message, repeated, tag = "5")]
    pub missing: Vec<Missing>,
    /// Only about the sources named here; the others stay as they were.
    #[prost(bool, tag = "6")]
    pub partial: bool,
    /// The last installation that ended before this search began, if any did since the agent
    /// started; the search therefore tells what that one achieved.
    #[prost(bytes = "vec", tag = "7")]
    pub after: Vec<u8>,
}

/// Packages one device may have assigned, and how many one message carries.
pub const MAX_PACKAGES: usize = 200;
pub const PACKAGES_SENT: usize = 25;
/// Where a device fetches a package file by its digest in lower-case hexadecimal.
pub const PACKAGE_PATH: &str = "/agent/packages/";

/// An installer and everything that decides what happens with it. The id in a grant is derived
/// from this whole message, so no part of it can change under an approval.
#[derive(Clone, PartialEq, Message)]
pub struct Package {
    #[prost(bytes = "vec", tag = "1")]
    pub sha256: Vec<u8>,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(string, tag = "4")]
    pub version: String,
    #[prost(enumeration = "Format", tag = "5")]
    pub format: i32,
    /// The subject name its signature must carry; empty when an unsigned file was allowed.
    #[prost(string, tag = "6")]
    pub signer: String,
    #[prost(string, repeated, tag = "7")]
    pub arguments: Vec<String>,
    /// Exit codes that mean success besides those Windows Installer defines.
    #[prost(int32, repeated, tag = "8")]
    pub success_codes: Vec<i32>,
    /// An MSI is installed when its product is; an exe when the list of installed programs has
    /// this name and version.
    #[prost(string, tag = "9")]
    pub product_code: String,
    #[prost(string, tag = "10")]
    pub detect_name: String,
    #[prost(string, tag = "11")]
    pub detect_version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Format {
    Unspecified = 0,
    Msi = 1,
    Exe = 2,
}

/// Server to agent: the packages approved for this device, in one or more parts.
#[derive(Clone, PartialEq, Message)]
pub struct Assignment {
    #[prost(bool, tag = "1")]
    pub first: bool,
    #[prost(bool, tag = "2")]
    pub last: bool,
    #[prost(message, repeated, tag = "3")]
    pub packages: Vec<Package>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Prepare {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

/// An empty challenge means that the agent cannot take the installation now.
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
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
    #[prost(message, repeated, tag = "3")]
    pub items: Vec<Item>,
}

/// Server to agent: what became of this installation?
#[derive(Clone, PartialEq, Message)]
pub struct Query {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

/// Agent to server, as an installation proceeds and in answer to a query.
#[derive(Clone, PartialEq, Message)]
pub struct Progress {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Phase", tag = "2")]
    pub phase: i32,
    #[prost(message, repeated, tag = "3")]
    pub results: Vec<ItemResult>,
    /// The device must restart to finish.
    #[prost(bool, tag = "4")]
    pub restart: bool,
    /// The operating system's error when the whole installation failed.
    #[prost(int32, optional, tag = "5")]
    pub error: Option<i32>,
    /// With `Finished`: seconds since then, so a search that followed it can be told apart.
    #[prost(uint64, tag = "6")]
    pub age_seconds: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Phase {
    /// The agent never started this installation.
    Unknown = 0,
    /// The grant did not match or came too late.
    Refused = 1,
    Installing = 2,
    Finished = 3,
    /// It started, and its end is not known; only a new search tells what is installed.
    Interrupted = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct ItemResult {
    #[prost(message, optional, tag = "1")]
    pub item: Option<Item>,
    #[prost(enumeration = "Outcome", tag = "2")]
    pub outcome: i32,
    #[prost(int32, tag = "3")]
    pub code: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Outcome {
    Unspecified = 0,
    Installed = 1,
    Failed = 2,
    /// Not offered to this device any more, for example because it is installed or replaced.
    NotOffered = 3,
    /// Its licence terms need a person's consent.
    Terms = 4,
    /// It cannot be installed without somebody at the device.
    Interactive = 5,
    /// The device has to restart before anything can be installed.
    RestartFirst = 6,
    /// It belongs to a user, and nobody is signed in.
    NoUser = 7,
    /// Something that was not approved would have to be installed or removed with it.
    NeedsMore = 8,
    /// The file did not arrive, or is not the one that was approved.
    NoFile = 9,
    /// Its signature is missing, broken or somebody else's.
    Signature = 10,
    /// Another installation was running; it can be tried again.
    Busy = 11,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, MAX_MESSAGE_BYTES, decode, encode};

    #[test]
    fn the_largest_messages_fit() {
        let item = Item {
            id: vec![7; 16],
            revision: i32::MAX,
        };
        let missing = Missing {
            item: Some(item.clone()),
            title: "ő".repeat(MAX_TITLE),
            articles: vec!["1234567890".into(); MAX_ARTICLES],
            severity: "important".into(),
            bytes: u64::MAX,
            restart: Restart::Always as i32,
            terms: true,
            interactive: true,
            kind: Kind::User as i32,
            package: "p".repeat(MAX_PACKAGE),
            installed: "1".repeat(MAX_VERSION),
            version: "2".repeat(MAX_VERSION),
        };
        let result = ItemResult {
            item: Some(item.clone()),
            outcome: Outcome::Failed as i32,
            code: i32::MIN,
        };
        for message in [
            Body::PatchReport(Report {
                search: u64::MAX,
                last: true,
                age_seconds: u64::MAX,
                sources: vec![Source::default(); 3],
                missing: vec![missing; REPORTED],
                partial: true,
                after: vec![1; 16],
            }),
            Body::PatchDeliver(Deliver {
                run: vec![1; 16],
                grant: vec![1; 592],
                items: vec![item; MAX_ITEMS],
            }),
            Body::PatchProgress(Progress {
                run: vec![1; 16],
                phase: Phase::Finished as i32,
                results: vec![result; MAX_ITEMS],
                restart: true,
                error: Some(-1),
                age_seconds: u64::MAX,
            }),
        ] {
            let encoded = encode(message.clone());
            assert!(encoded.len() <= MAX_MESSAGE_BYTES);
            assert_eq!(decode(&encoded).unwrap(), Some(message));
        }
    }
}
