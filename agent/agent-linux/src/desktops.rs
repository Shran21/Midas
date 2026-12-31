//! Who works at a graphical desktop of this machine, as systemd's logind tells it. Text
//! consoles and sign-ins from afar are left out: nobody there could be asked.

use std::{collections::HashMap, sync::Mutex};

use midas_protocol::sessions::{MAX_SESSIONS, OsSession, Presence};
use uuid::Uuid;

#[cfg(unix)]
const LOGINCTL: &str = "/usr/bin/loginctl";
#[cfg(unix)]
const PROPERTIES: &str =
    "Id,User,Name,Timestamp,Seat,Display,Remote,Type,Class,Active,State,LockedHint";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    pub session: u32,
    /// Logind's own name of the session, which may be like `c2`.
    pub name: String,
    pub user: u32,
    pub account: String,
    /// Like `X11 :0`, for the technician.
    pub display: String,
    pub seat: String,
    pub since: String,
    /// The one its seat shows now.
    pub active: bool,
    pub locked: bool,
}

/// Logind counts sessions of the audit system, and names all others `c1`, `c2`, …
fn number(name: &str) -> Option<u32> {
    const OWN: u32 = 1 << 31;
    match name.strip_prefix('c') {
        Some(rest) => rest
            .parse()
            .ok()
            .filter(|n| *n < OWN - 1)
            .map(|n: u32| n | OWN),
        None => name.parse().ok().filter(|n| (1..OWN).contains(n)),
    }
}

/// The answer of `loginctl show-session`: lines like `Id=2`, with an empty one between sessions.
fn parse(text: &str) -> Vec<Desktop> {
    text.split("\n\n")
        .filter_map(|block| {
            let fields: HashMap<&str, &str> = block
                .lines()
                .filter_map(|line| line.split_once('='))
                .collect();
            let field = |name: &str| fields.get(name).copied().unwrap_or_default();
            let wayland = field("Type") == "wayland";
            let shown = (wayland || field("Type") == "x11" && !field("Display").is_empty())
                && field("Class") == "user"
                && field("Remote") == "no"
                && matches!(field("State"), "active" | "online");
            shown.then(|| {
                Some(Desktop {
                    session: number(field("Id"))?,
                    name: field("Id").to_owned(),
                    user: field("User").parse().ok()?,
                    account: field("Name").to_owned(),
                    display: if wayland {
                        "Wayland".to_owned()
                    } else {
                        format!("X11 {}", field("Display"))
                    },
                    seat: field("Seat").to_owned(),
                    since: field("Timestamp").to_owned(),
                    active: field("Active") == "yes",
                    locked: field("LockedHint") == "yes",
                })
            })?
        })
        .take(MAX_SESSIONS)
        .collect()
}

#[cfg(unix)]
fn loginctl(arguments: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let output = Command::new(LOGINCTL)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Nothing when logind does not answer; an empty list when nobody works at a desktop.
#[cfg(unix)]
pub fn read() -> Option<Vec<Desktop>> {
    let listed = loginctl(&["list-sessions", "--no-legend", "--no-pager"])?;
    let names: Vec<&str> = listed
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| number(name).is_some())
        .collect();
    if names.is_empty() {
        return Some(Vec::new());
    }
    let property = format!("--property={PROPERTIES}");
    let mut arguments = vec!["show-session", "--no-pager", &property];
    arguments.extend(&names);
    // One may have ended since; the next look finds the others.
    loginctl(&arguments).map(|text| parse(&text))
}

/// Gives every sign-in a number of its own, so permission for one never fits a later one that
/// got the same session number, and none that changed hands.
#[derive(Default)]
pub struct Watch {
    known: Mutex<HashMap<(String, u32, String), Uuid>>,
}

impl Watch {
    pub fn name(&self, desktops: Vec<Desktop>) -> Vec<(Desktop, Uuid)> {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let earlier = std::mem::take(&mut *known);
        desktops
            .into_iter()
            .map(|desktop| {
                let key = (desktop.name.clone(), desktop.user, desktop.since.clone());
                let generation = earlier.get(&key).copied().unwrap_or_else(Uuid::new_v4);
                known.insert(key, generation);
                (desktop, generation)
            })
            .collect()
    }
}

pub fn wire(desktop: &Desktop, generation: Uuid) -> OsSession {
    OsSession {
        id: desktop.session,
        generation: generation.as_bytes().to_vec(),
        presence: Presence::Occupied as i32,
        station: desktop.display.clone(),
        account: desktop.account.clone(),
        console: desktop.active && desktop.seat == "seat0",
        locked: Some(desktop.locked),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use midas_protocol::sessions::valid_sessions;

    const ANSWER: &str = "Id=2\nUser=1000\nName=anna\nTimestamp=Thu 2026-12-31 08:00:00 CET\nSeat=seat0\nDisplay=:0\nRemote=no\nType=x11\nClass=user\nActive=yes\nState=active\nLockedHint=no\n
Id=c3\nUser=1001\nName=bela\nTimestamp=Thu 2026-12-31 09:00:00 CET\nSeat=seat0\nDisplay=:1\nRemote=no\nType=x11\nClass=user\nActive=no\nState=online\nLockedHint=yes\n
Id=4\nUser=1000\nName=anna\nTimestamp=x\nSeat=\nDisplay=\nRemote=yes\nType=tty\nClass=user\nActive=yes\nState=active\nLockedHint=no\n
Id=5\nUser=1000\nName=anna\nTimestamp=x\nSeat=seat0\nDisplay=\nRemote=no\nType=wayland\nClass=user\nActive=yes\nState=active\nLockedHint=no\n
Id=c1\nUser=120\nName=gdm\nTimestamp=x\nSeat=seat0\nDisplay=:9\nRemote=no\nType=x11\nClass=greeter\nActive=no\nState=online\nLockedHint=no\n
Id=7\nUser=1002\nName=zita\nTimestamp=x\nSeat=seat0\nDisplay=:2\nRemote=no\nType=x11\nClass=user\nActive=no\nState=closing\nLockedHint=no\n";

    #[test]
    fn only_desktops_somebody_works_at_are_offered() {
        let desktops = parse(ANSWER);
        let names: Vec<_> = desktops.iter().map(|one| one.account.as_str()).collect();
        assert_eq!(names, ["anna", "bela", "anna"]);
        let sessions: Vec<_> = Watch::default()
            .name(desktops)
            .iter()
            .map(|(desktop, generation)| wire(desktop, *generation))
            .collect();
        assert!(valid_sessions(&sessions));
        assert!(sessions[0].console && !sessions[1].console);
        assert_eq!(
            (sessions[0].locked, sessions[1].locked),
            (Some(false), Some(true))
        );
        let stations: Vec<_> = sessions.iter().map(|one| one.station.as_str()).collect();
        assert_eq!(stations, ["X11 :0", "X11 :1", "Wayland"]);
        assert!(parse("").is_empty());
    }

    #[test]
    fn numbers_of_both_kinds_never_meet() {
        assert_eq!(number("3"), Some(3));
        assert_eq!(number("c3"), Some(3 | 1 << 31));
        for name in ["0", "", "c", "x", "-1", "2147483648", "c2147483647", "2 3"] {
            assert_eq!(number(name), None, "{name}");
        }
    }

    #[test]
    fn a_later_sign_in_is_another_one() {
        let watch = Watch::default();
        let first = watch.name(parse(ANSWER));
        assert_eq!(watch.name(parse(ANSWER)), first);
        let later = watch.name(parse(&ANSWER.replace("08:00:00", "10:00:00")));
        assert_ne!(later[0].1, first[0].1);
        assert_eq!(later[1], first[1]);
        assert!(watch.name(Vec::new()).is_empty());
        assert_ne!(watch.name(parse(ANSWER))[1].1, first[1].1);
    }
}
