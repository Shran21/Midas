//! WinGet as the service's own account, for machine-wide applications, and in the signed-in
//! user's session for theirs.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};

use midas_agent_core::{
    applications::{self, Application},
    patches::{Installed, item},
    script::{Event, Job, Runner},
};
use midas_protocol::{
    patches::{Access, ItemResult, Kind, Outcome},
    script::Refusal,
};
use midas_remote_auth::{patches::application_id, script::Language};
use uuid::Uuid;

use super::scripts::Scripts;

/// The first use downloads the source's index, and an installer may be large.
const LIMIT: Duration = Duration::from_secs(60 * 60);
const MAX_OUTPUT: usize = 1024 * 1024;

/// Runs one of the agent's own scripts and returns what it printed.
fn run(root: PathBuf, language: Language, body: String) -> Result<String, Refusal> {
    let scripts = Scripts::new(root).map_err(|error| {
        tracing::warn!(%error, "no place to run WinGet from");
        Refusal::Failed
    })?;
    let job = Job {
        run: uuid::Uuid::new_v4(),
        language,
        body,
        parameters: Vec::new(),
        timeout: LIMIT,
    };
    let output = Mutex::new(Vec::new());
    scripts.run(&job, &AtomicBool::new(false), &|event| {
        if let Event::Output { error: false, data } = event {
            let mut output = output.lock().unwrap_or_else(|e| e.into_inner());
            let room = MAX_OUTPUT - output.len();
            output.extend_from_slice(&data[..data.len().min(room)]);
        }
    })?;
    let output = output.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(String::from_utf8_lossy(&output).into_owned())
}

/// What one context sees.
pub struct Listed {
    pub access: Access,
    pub code: i32,
    pub found: Vec<Application>,
}

impl Listed {
    fn none(access: Access, code: i32) -> Self {
        Self {
            access,
            code,
            found: Vec::new(),
        }
    }

    fn read(output: &str) -> Self {
        let (access, code, found) = applications::read(output);
        Self {
            access,
            code,
            found,
        }
    }
}

/// A script as the service's own account; WinGet's module needs PowerShell 7 there.
fn as_machine(root: &Path, script: String) -> Result<String, Refusal> {
    run(root.to_owned(), Language::Powershell7, script)
}

/// A script as the signed-in user; `None` when nobody is. With several users signed in, the
/// first active session counts; the others get their turn when they are active alone.
fn as_user(script: &str) -> Option<std::io::Result<String>> {
    let session = super::restart::active().first().copied()?;
    let output = super::scripts::windows()
        .and_then(|windows| super::user_run::in_session(session, &windows, script, LIMIT));
    if let Err(error) = &output {
        tracing::warn!(session, %error, "WinGet could not run for the signed-in user");
    }
    Some(output)
}

/// Applications with an update, for the machine and for the signed-in user, each with what
/// keeps WinGet from telling. An application both contexts see belongs to the machine; while the
/// machine's cannot be read, nobody can tell them apart and the user's are not offered.
pub fn both(root: &Path) -> [(Kind, Listed); 2] {
    let machine = match as_machine(root, applications::LIST.into()) {
        Ok(output) => Listed::read(&output),
        Err(Refusal::Interpreter) => Listed::none(Access::NoPowershell7, 0),
        Err(_) => Listed::none(Access::Failed, 0),
    };
    let user = match as_user(applications::LIST) {
        None => Listed::none(Access::NoUser, 0),
        Some(Err(error)) => Listed::none(Access::Failed, error.raw_os_error().unwrap_or(0)),
        Some(Ok(output)) => {
            let mut user = Listed::read(&output);
            if user.access == Access::Available {
                if machine.access == Access::Available {
                    user.found = applications::own(user.found, &machine.found);
                } else {
                    user = Listed::none(machine.access, machine.code);
                }
            }
            user
        }
    };
    [(Kind::Machine, machine), (Kind::User, user)]
}

/// Installs exactly these updates, each in the context that offers it now.
pub fn update(root: &Path, items: &[(Uuid, i32)]) -> Installed {
    let offered = both(root);
    let nobody = offered[1].1.access == Access::NoUser;
    let mut installed = Installed {
        results: Vec::new(),
        restart: false,
    };
    for (id, revision) in items {
        let found = offered.iter().find_map(|(kind, listed)| {
            let named = |one: &&Application| {
                application_id(applications::whose(*kind), &one.id, &one.available) == *id
            };
            listed.found.iter().find(named).map(|one| (*kind, one))
        });
        let (outcome, code, restart) = match found {
            // It may be an application of whoever is not signed in now.
            None if nobody => (Outcome::NoUser, 0, false),
            None => (Outcome::NotOffered, 0, false),
            Some((kind, application)) => {
                tracing::info!(package = %application.id, version = %application.available, ?kind, "updating an application");
                let script = application.update(kind);
                let output = if kind == Kind::User {
                    as_user(&script).and_then(Result::ok)
                } else {
                    as_machine(root, script).ok()
                };
                output.map_or((Outcome::Failed, 0, false), |output| {
                    applications::updated(&output)
                })
            }
        };
        installed.restart |= restart;
        installed.results.push(ItemResult {
            item: Some(item(*id, *revision)),
            outcome: outcome as i32,
            code,
        });
    }
    installed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real script with stand-ins for the module, so nothing on this machine is asked.
    fn answer(module: &str) -> (Access, Vec<Application>) {
        let root = std::env::temp_dir().join(format!("midas-apps-{}", uuid::Uuid::new_v4()));
        let body = format!("{module}\n{}", applications::LIST);
        let output = run(root.clone(), Language::Powershell51, body).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let listed = Listed::read(&output);
        (listed.access, listed.found)
    }

    #[test]
    fn updates_are_listed_in_the_modules_own_terms() {
        let (access, found) = answer(
            "function Get-Module { $true }\nfunction Import-Module { }\nfunction Get-WinGetPackage {\n  [pscustomobject]@{ Id='Mozilla.Firefox'; Name='Tűzróka'; InstalledVersion='1.0'; AvailableVersions=@('1.2','1.1'); IsUpdateAvailable=$true }\n  [pscustomobject]@{ Id='Current.App'; Name='x'; InstalledVersion='1'; AvailableVersions=@('1'); IsUpdateAvailable=$false }\n}",
        );
        assert_eq!(access, Access::Available);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].name.as_str(), found[0].available.as_str()),
            ("Tűzróka", "1.2")
        );
    }

    #[test]
    fn a_device_without_updates_is_not_an_error() {
        let found = answer(
            "function Get-Module { $true }\nfunction Import-Module { }\nfunction Get-WinGetPackage { }",
        );
        assert_eq!(found, (Access::Available, Vec::new()));
    }

    #[test]
    fn what_is_missing_is_recognised() {
        assert_eq!(answer("function Get-Module { }").0, Access::NoModule);
        let failing = |definition: &str, thrown: &str| {
            answer(&format!(
                "Add-Type -TypeDefinition '{definition}'\nfunction Get-Module {{ $true }}\nfunction Import-Module {{ }}\nfunction Get-WinGetPackage {{ throw {thrown} }}"
            ))
            .0
        };
        let integrity = "public class WinGetIntegrityException : System.Exception { public string Category; public WinGetIntegrityException(string c) { Category = c; } }";
        assert_eq!(
            failing(
                integrity,
                "(New-Object WinGetIntegrityException 'AppInstallerNotInstalled')"
            ),
            Access::NoWinget
        );
        assert_eq!(
            failing(
                integrity,
                "(New-Object WinGetIntegrityException 'OsNotSupported')"
            ),
            Access::UnsupportedWindows
        );
        let coded =
            "public class Coded : System.Exception { public Coded(int c) { HResult = c; } }";
        assert_eq!(
            failing(coded, "(New-Object Coded (-1978335174))"),
            Access::Policy
        );
        assert_eq!(
            failing(coded, "(New-Object Coded (-1978335138))"),
            Access::Failed
        );
    }

    #[test]
    fn an_update_names_exactly_its_package_and_version() {
        let application = Application {
            id: "Mozilla.Firefox".into(),
            name: "Tűzróka".into(),
            installed: "1.0".into(),
            available: "1.2".into(),
        };
        let update = |kind, stub: &str| {
            let root = std::env::temp_dir().join(format!("midas-apps-{}", uuid::Uuid::new_v4()));
            let module = format!(
                "function Import-Module {{ }}\nfunction Update-WinGetPackage([switch]$Confirm, $Id, $MatchOption, $Version, $Source, $Scope, $Mode) {{\n{stub}\n}}\n"
            );
            let body = module + &application.update(kind);
            let output = run(root.clone(), Language::Powershell51, body).unwrap();
            let _ = std::fs::remove_dir_all(&root);
            applications::updated(&output)
        };
        let expects = |scope: &str| {
            format!(
                "if (\"$Id|$MatchOption|$Version|$Source|$Scope|$Mode\" -ne 'Mozilla.Firefox|EqualsCaseInsensitive|1.2|winget|{scope}|Silent') {{ throw 'odd call' }}\n[pscustomobject]@{{ Status='Ok'; RebootRequired=$true; InstallerErrorCode=0; ExtendedErrorCode=$null }}"
            )
        };
        assert_eq!(
            update(Kind::Machine, &expects("SystemOrUnknown")),
            (Outcome::Installed, 0, true)
        );
        assert_eq!(
            update(Kind::User, &expects("UserOrUnknown")),
            (Outcome::Installed, 0, true)
        );
        assert_eq!(
            update(
                Kind::Machine,
                "[pscustomobject]@{ Status='InstallError'; RebootRequired=$false; InstallerErrorCode=[uint32]1603; ExtendedErrorCode=$null }"
            ),
            (Outcome::Failed, 1603, false)
        );
        assert_eq!(update(Kind::User, "").0, Outcome::NotOffered);
        assert_eq!(update(Kind::User, "throw 'broken'").0, Outcome::Failed);
    }
}
