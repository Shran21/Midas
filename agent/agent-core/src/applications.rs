//! Applications WinGet can update on this device, seen from two places: the service's own account
//! for machine-wide installations, and the signed-in user's session for their own. Both go
//! through Microsoft's WinGet module, because the command line does not run as the system account
//! and has no output for programs. What keeps WinGet from working is a result of its own.

use base64::Engine;
use midas_protocol::patches::{Access, Kind, MAX_PACKAGE, MAX_VERSION, Missing, Outcome, Restart};
use midas_remote_auth::patches::{Whose, application_id};
use serde::Deserialize;

/// Reads installed applications with an update from the `winget` source. It starts no
/// installation, installs no missing part and answers with one marked line of JSON.
pub const LIST: &str = concat!(
    include_str!("applications/common.ps1"),
    include_str!("applications/list.ps1")
);
const COMMON: &str = include_str!("applications/common.ps1");
const UPDATE: &str = include_str!("applications/update.ps1");
/// The answer's line starts with this; everything else a script prints is ignored.
const MARK: &str = "MIDAS-APPLICATIONS:";
pub const MAX_APPLICATIONS: usize = 300;
const MAX_NAME: usize = 200;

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
        && id.len() <= MAX_PACKAGE
        && id.split('.').all(|part| !part.is_empty())
        && !id
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "\\/:*?\"<>|'`$;&(){}".contains(c))
}

/// A package name of apt or dnf; it never looks like an option or a file.
pub fn valid_package(name: &str) -> bool {
    name.len() <= MAX_PACKAGE
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-._:".contains(&b))
}

pub fn valid_version(version: &str) -> bool {
    (1..=MAX_VERSION).contains(&version.len())
        && !version
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "\\/*?\"<>|'`$;&{}".contains(c))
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
pub fn read(output: &str) -> (Access, i32, Vec<Application>) {
    let Some(answer) = marked::<Answer>(output) else {
        return (Access::Failed, 0, Vec::new());
    };
    let access = match answer.access.as_str() {
        "available" => Access::Available,
        "no_powershell7" => Access::NoPowershell7,
        "no_module" => Access::NoModule,
        "no_winget" => Access::NoWinget,
        "unsupported_windows" => Access::UnsupportedWindows,
        "policy" => Access::Policy,
        _ => Access::Failed,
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
    (access, answer.code, applications)
}

/// The JSON of the last marked line a script printed.
fn marked<T: serde::de::DeserializeOwned>(output: &str) -> Option<T> {
    let json = output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(MARK))?;
    serde_json::from_str(json).ok()
}

pub fn whose(kind: Kind) -> Whose {
    match kind {
        Kind::User => Whose::User,
        Kind::Linux => Whose::System,
        Kind::Machine | Kind::Windows | Kind::Package => Whose::Machine,
    }
}

impl Application {
    /// The update as the server sees it.
    pub fn missing(&self, kind: Kind) -> Missing {
        let id = application_id(whose(kind), &self.id, &self.available);
        Missing {
            item: Some(crate::patches::item(id, 0)),
            title: format!("{} {}", self.name, self.available),
            restart: Restart::Unknown as i32,
            kind: kind as i32,
            package: self.id.clone(),
            installed: self.installed.clone(),
            version: self.available.clone(),
            ..Missing::default()
        }
    }

    /// The script that installs exactly this version in the given kind's own scope. The values
    /// arrive encoded, so none of their characters means anything to the shell.
    pub fn update(&self, kind: Kind) -> String {
        let text = |name: &str, value: &str| {
            let encoded = base64::engine::general_purpose::STANDARD.encode(value);
            format!(
                "${name} = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'))\n"
            )
        };
        let scope = match kind {
            Kind::User => "UserOrUnknown",
            Kind::Machine | Kind::Windows | Kind::Linux | Kind::Package => "SystemOrUnknown",
        };
        [
            COMMON,
            &text("id", &self.id),
            &text("version", &self.available),
            &text("scope", scope),
            UPDATE,
        ]
        .concat()
    }
}

#[derive(Deserialize)]
struct Updated {
    status: String,
    #[serde(default)]
    restart: bool,
    #[serde(default)]
    code: i32,
}

/// How an update ended: its outcome, the installer's or WinGet's code, and whether the device
/// has to restart.
pub fn updated(output: &str) -> (Outcome, i32, bool) {
    let Some(answer) = marked::<Updated>(output) else {
        return (Outcome::Failed, 0, false);
    };
    let outcome = match answer.status.as_str() {
        "Ok" => Outcome::Installed,
        "NoApplicableUpgrade" | "NoApplicableInstallers" => Outcome::NotOffered,
        "PackageAgreementsNotAccepted" => Outcome::Terms,
        _ => Outcome::Failed,
    };
    (outcome, answer.code, answer.restart)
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
            (Access::Available, 0, vec![application("Mozilla.Firefox")])
        );
    }

    #[test]
    fn what_is_missing_is_named_and_silence_is_a_failure() {
        for (name, access) in [
            ("no_module", Access::NoModule),
            ("no_winget", Access::NoWinget),
            ("policy", Access::Policy),
            ("something_new", Access::Failed),
        ] {
            let line = format!(r#"{MARK}{{"access":"{name}","code":-5}}"#);
            assert_eq!(read(&line), (access, -5, Vec::new()));
        }
        assert_eq!(read("nothing").0, Access::Failed);
        assert_eq!(read(&format!("{MARK}{{broken")).0, Access::Failed);
    }

    #[test]
    fn an_updates_end_is_read_from_the_answer() {
        let ended = |json: &str| updated(&format!("{MARK}{json}"));
        assert_eq!(
            ended(r#"{"status":"Ok","restart":true,"code":0}"#),
            (Outcome::Installed, 0, true)
        );
        assert_eq!(
            ended(r#"{"status":"InstallError","code":1603}"#),
            (Outcome::Failed, 1603, false)
        );
        assert_eq!(
            ended(r#"{"status":"PackageAgreementsNotAccepted"}"#).0,
            Outcome::Terms
        );
        assert_eq!(
            ended(r#"{"status":"NoApplicableUpgrade"}"#).0,
            Outcome::NotOffered
        );
        assert_eq!(updated("").0, Outcome::Failed);
    }

    #[test]
    fn an_application_of_the_machine_is_not_the_users() {
        let machine = [application("Mozilla.Firefox")];
        let user = vec![application("mozilla.firefox"), application("My.Tool")];
        assert_eq!(own(user, &machine), [application("My.Tool")]);
    }
}
