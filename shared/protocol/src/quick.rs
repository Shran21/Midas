//! What the program for support without installation asks of the server, before it is a device.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const START_PATH: &str = "/quick/v1/start";
pub const POLL_PATH: &str = "/quick/v1/poll";
pub const END_PATH: &str = "/quick/v1/end";
/// The program itself, under a name that says which server it belongs to.
pub const PROGRAM_PATH: &str = "/quick/windows";

/// Where a device connects once it was taken in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agents {
    pub host: String,
    pub port: u16,
}

const NAME: &str = "midas-support_";

/// `midas-support_help.example.com.exe`, with the port behind another `_` when it is not 443.
pub fn file_name(host: &str, port: u16) -> String {
    match port {
        443 => format!("{NAME}{host}.exe"),
        port => format!("{NAME}{host}_{port}.exe"),
    }
}

/// The server a downloaded file belongs to. Browsers number repeated downloads: `… (1).exe`.
pub fn server_of(file: &str) -> Option<(String, u16)> {
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))?;
    let rest = stem.strip_prefix(NAME)?;
    let rest = rest.split(' ').next()?.split('(').next()?;
    let (host, port) = match rest.split_once('_') {
        Some((host, port)) => (host, port.parse().ok().filter(|port| *port != 0)?),
        None => (rest, 443),
    };
    let valid = (1..=253).contains(&host.len())
        && host.contains('.')
        && !host.starts_with(['.', '-'])
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    valid.then(|| (host.to_ascii_lowercase(), port))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub csr: String,
    /// Of the computer, for the technician.
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started {
    pub id: Uuid,
    /// Known to this program alone; it collects the certificate and ends everything.
    pub secret: String,
    /// For the user to read out.
    pub code: String,
    pub minutes: u32,
    pub agents: Agents,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    pub id: Uuid,
    pub secret: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_its_server_through_downloads() {
        for (host, port) in [("help.example.com", 443), ("a-b.example", 8443)] {
            let name = file_name(host, port);
            assert_eq!(server_of(&name), Some((host.to_owned(), port)));
            let again = name.replace(".exe", " (2).exe");
            assert_eq!(server_of(&again), Some((host.to_owned(), port)));
        }
        for name in [
            "midas-support.exe",
            "midas-support_.exe",
            "midas-support_localhost.exe",
            "midas-support_a.example_0.exe",
            "midas-support_a.example_x.exe",
            "midas-support_a.example",
            "other_a.example.exe",
            "midas-support_a.example;b.exe",
        ] {
            assert_eq!(server_of(name), None, "{name}");
        }
    }
}
