//! WinGet as the service's own account, for machine-wide applications, and in the signed-in
//! user's session for theirs.

use std::{
    path::PathBuf,
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};

use midas_agent_core::{
    applications::{self, Access, Application},
    script::{Event, Job, Runner},
};
use midas_protocol::script::Refusal;
use midas_remote_auth::script::Language;

use super::scripts::Scripts;

/// The first use downloads the source's index.
const LIMIT: Duration = Duration::from_secs(10 * 60);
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

/// Machine-wide applications with an update, or what keeps WinGet from telling.
pub fn machine(root: PathBuf) -> (Access, Vec<Application>) {
    match run(root, Language::Powershell7, applications::LIST.into()) {
        Ok(output) => applications::read(&output),
        Err(Refusal::Interpreter) => (Access::NoPowershell7, Vec::new()),
        Err(_) => (Access::Failed(0), Vec::new()),
    }
}

/// The applications of the signed-in user, machine-wide ones included. With several users signed
/// in, the first active session counts; the others get their turn when they are active alone.
pub fn user() -> (Access, Vec<Application>) {
    let Some(session) = super::restart::active().first().copied() else {
        return (Access::NoUser, Vec::new());
    };
    let output = super::scripts::windows().and_then(|windows| {
        super::user_run::in_session(session, &windows, applications::LIST, LIMIT)
    });
    match output {
        Ok(output) => applications::read(&output),
        Err(error) => {
            tracing::warn!(session, %error, "WinGet could not run for the signed-in user");
            (
                Access::Failed(error.raw_os_error().unwrap_or(0)),
                Vec::new(),
            )
        }
    }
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
        applications::read(&output)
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
            Access::Failed(-1978335138)
        );
    }
}
