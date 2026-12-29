//! Applications WinGet can update on this device, seen from two places: the service's own account
//! for machine-wide installations, and the signed-in user's session for their own. Both go
//! through Microsoft's WinGet module, because the command line does not run as the system account
//! and has no output for programs. What keeps WinGet from working is a result of its own.

use serde::Deserialize;

/// Reads installed applications with an update from the `winget` source. It starts no
/// installation, installs no missing part and answers with one marked line of JSON.
pub const LIST: &str = include_str!("applications/list.ps1");
/// The answer's line starts with this; everything else a script prints is ignored.
const MARK: &str = "MIDAS-APPLICATIONS:";
pub const MAX_APPLICATIONS: usize = 300;
const MAX_ID: usize = 255;
const MAX_NAME: usize = 200;
const MAX_VERSION: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Machine,
    User,
}

/// Whether WinGet can be used from a context, and what is missing when it cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    Available,
    /// The module does not run as the system account in Windows PowerShell.
    NoPowershell7,
    NoModule,
    /// App Installer is not installed or not registered for this account.
    NoWinget,
    UnsupportedWindows,
    Policy,
    /// Nobody is signed in, so there is no user context.
    NoUser,
    Failed(i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub installed: String,
    pub available: String,
}

#[derive(Deserialize)]
struct Answer {
    access: String,
    #[serde(default)]
    code: i32,
    #[serde(default)]
    applications: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    id: String,
    name: String,
    installed: String,
    available: String,
}

/// A package identifier as WinGet's own manifests allow it; it later selects what is installed.
pub fn valid_id(id: &str) -> bool {
    let parts = id.split('.').count();
    (2..=8).contains(&parts)
        && id.len() <= MAX_ID
        && id.split('.').all(|part| !part.is_empty())
        && !id
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "\\/:*?\"<>|'`$;&(){}".contains(c))
}

pub fn valid_version(version: &str) -> bool {
    (1..=MAX_VERSION).contains(&version.len())
        && !version
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|'`$;&{}".contains(c))
}

impl Row {
    fn checked(self) -> Option<Application> {
        let name: String = self
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME)
            .collect();
        // An unknown installed version cannot confirm an update later.
        let known = valid_version(&self.installed) && self.installed != "Unknown";
        (valid_id(&self.id) && known && valid_version(&self.available)).then_some(Application {
            id: self.id,
            name,
            installed: self.installed,
            available: self.available,
        })
    }
}

/// The answer among what the script printed. Without one the script failed.
pub fn read(output: &str) -> (Access, Vec<Application>) {
    let answer = output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(MARK))
        .and_then(|json| serde_json::from_str::<Answer>(json).ok());
    let Some(answer) = answer else {
        return (Access::Failed(0), Vec::new());
    };
    let access = match answer.access.as_str() {
        "available" => Access::Available,
        "no_powershell7" => Access::NoPowershell7,
        "no_module" => Access::NoModule,
        "no_winget" => Access::NoWinget,
        "unsupported_windows" => Access::UnsupportedWindows,
        "policy" => Access::Policy,
        _ => Access::Failed(answer.code),
    };
    let mut applications = Vec::new();
    if access == Access::Available {
        applications = answer
            .applications
            .into_iter()
            .filter_map(Row::checked)
            .take(MAX_APPLICATIONS)
            .collect();
    }
    (access, applications)
}

/// The user's own applications: the user also sees every machine-wide one, and an application
/// both contexts know is left to the machine.
pub fn own(user: Vec<Application>, machine: &[Application]) -> Vec<Application> {
    user.into_iter()
        .filter(|application| {
            !machine
                .iter()
                .any(|known| known.id.eq_ignore_ascii_case(&application.id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn application(id: &str) -> Application {
        Application {
            id: id.into(),
            name: "Név".into(),
            installed: "1.0".into(),
            available: "1.1".into(),
        }
    }

    #[test]
    fn the_marked_line_is_read_and_odd_rows_are_left_out() {
        let output = format!(
            "WARNING: agreements\r\n{MARK}{}\r\n",
            r#"{"access":"available","applications":[
                {"id":"Mozilla.Firefox","name":"Név","installed":"1.0","available":"1.1"},
                {"id":"Bad Id","name":"x","installed":"1","available":"2"},
                {"id":"A.B;rm","name":"x","installed":"1","available":"2"},
                {"id":"Some.App","name":"x","installed":"Unknown","available":"2"},
                {"id":"Some.App","name":"x","installed":"1","available":""}]}"#
                .replace('\n', "")
        );
        assert_eq!(
            read(&output),
            (Access::Available, vec![application("Mozilla.Firefox")])
        );
    }

    #[test]
    fn what_is_missing_is_named_and_silence_is_a_failure() {
        for (name, access) in [
            ("no_module", Access::NoModule),
            ("no_winget", Access::NoWinget),
            ("policy", Access::Policy),
            ("something_new", Access::Failed(-5)),
        ] {
            let line = format!(r#"{MARK}{{"access":"{name}","code":-5}}"#);
            assert_eq!(read(&line), (access, Vec::new()));
        }
        assert_eq!(read("nothing").0, Access::Failed(0));
        assert_eq!(read(&format!("{MARK}{{broken")).0, Access::Failed(0));
    }

    #[test]
    fn an_application_of_the_machine_is_not_the_users() {
        let machine = [application("Mozilla.Firefox")];
        let user = vec![application("mozilla.firefox"), application("My.Tool")];
        assert_eq!(own(user, &machine), [application("My.Tool")]);
    }
}
