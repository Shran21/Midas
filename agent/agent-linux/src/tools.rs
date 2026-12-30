//! Files, processes and services as the agent's own account, or as root in the terminal helper.

use std::process::{Command, Stdio};

use midas_agent_core::{
    terminal::Console,
    tools::{self, System},
};
use midas_protocol::tools::{Action, Problem, Scope, Service};

const SYSTEMCTL: &str = "/usr/bin/systemctl";

pub fn open(scope: Scope) -> std::io::Result<Console> {
    tools::open(scope, Box::new(|| Ok(Box::new(Units))))
}

struct Units;

fn systemctl(arguments: &[&str]) -> Result<String, Problem> {
    let output = Command::new(SYSTEMCTL)
        .args(["--no-pager", "--no-ask-password"])
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| tools::problem(&error))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    tracing::warn!(code = ?output.status.code(), "systemctl did not do what was asked");
    Err(refusal(output.status.code(), &errors))
}

fn refusal(code: Option<i32>, errors: &str) -> Problem {
    if ["authentication", "Access denied", "Permission denied"]
        .iter()
        .any(|text| errors.contains(text))
    {
        Problem::Denied
    } else if code == Some(5) || errors.contains("not found") {
        Problem::NotFound
    } else {
        Problem::Unavailable
    }
}

/// Lines such as `ssh.service loaded active running OpenBSD Secure Shell server`.
fn units(units: &str, files: &str) -> Vec<Service> {
    let enabled: Vec<&str> = files
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            fields.next()?.starts_with("enabled").then_some(name)
        })
        .collect();
    units
        .lines()
        .filter_map(|line| {
            let mut rest = line.trim_start();
            let mut field = || {
                let (field, after) = rest.split_once(char::is_whitespace)?;
                rest = after.trim_start();
                Some(field)
            };
            let (name, loaded, active) = (field()?, field()?, field()?);
            field()?;
            if loaded == "not-found" || !name.ends_with(".service") {
                return None;
            }
            Some(Service {
                state: match active {
                    "active" | "reloading" => "running",
                    "activating" => "starting",
                    "deactivating" => "stopping",
                    "failed" => "failed",
                    _ => "stopped",
                }
                .into(),
                automatic: enabled.contains(&name),
                label: rest.trim().to_owned(),
                name: name.to_owned(),
            })
        })
        .collect()
}

/// The agent's own units: ending them here would end the session that asked.
fn own(name: &str) -> bool {
    name.starts_with("midas-")
}

fn valid(name: &str) -> bool {
    name.ends_with(".service")
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":-_.\\@".contains(&byte))
}

impl System for Units {
    fn services(&self) -> Result<Vec<Service>, Problem> {
        let listed = systemctl(&[
            "list-units",
            "--type=service",
            "--all",
            "--plain",
            "--no-legend",
            "--full",
        ])?;
        let files = systemctl(&[
            "list-unit-files",
            "--type=service",
            "--plain",
            "--no-legend",
            "--full",
        ])
        .unwrap_or_default();
        Ok(units(&listed, &files))
    }

    fn service(&self, name: &str, action: Action) -> Result<(), Problem> {
        if !valid(name) {
            return Err(Problem::Invalid);
        }
        if own(name) {
            return Err(Problem::Protected);
        }
        let verb = match action {
            Action::Start => "start",
            Action::Stop => "stop",
            Action::Restart => "restart",
        };
        systemctl(&[verb, "--", name]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_read_with_their_state() {
        let listed = "ssh.service loaded active running OpenBSD Secure Shell server\n\
             backup.service loaded failed failed Nightly  backup\n\
             gone.service not-found inactive dead gone.service\n\
             plain.service loaded inactive dead\n\
             late.service loaded inactive dead Late one\n";
        let files = "ssh.service enabled enabled\nlate.service disabled enabled\n";
        let read: Vec<_> = units(listed, files)
            .into_iter()
            .map(|unit| (unit.name, unit.state, unit.automatic, unit.label))
            .collect();
        let row = |name: &str, state: &str, automatic, label: &str| {
            (
                name.to_owned(),
                state.to_owned(),
                automatic,
                label.to_owned(),
            )
        };
        assert_eq!(
            read,
            [
                row(
                    "ssh.service",
                    "running",
                    true,
                    "OpenBSD Secure Shell server"
                ),
                row("backup.service", "failed", false, "Nightly  backup"),
                row("late.service", "stopped", false, "Late one"),
            ]
        );
    }

    #[test]
    fn names_and_refusals_are_told_apart() {
        for name in ["ssh.service", "getty@tty1.service", "a\\x2db.service"] {
            assert!(valid(name), "{name}");
        }
        for name in [
            "ssh",
            "--now.service",
            "a b.service",
            "a;b.service",
            "x.socket",
        ] {
            assert!(!valid(name), "{name}");
        }
        assert!(own("midas-agent.service") && !own("ssh.service"));
        let denied = "Failed to stop ssh.service: Interactive authentication required.";
        assert_eq!(refusal(Some(1), denied), Problem::Denied);
        let missing = "Unit x.service not found.";
        assert_eq!(refusal(Some(5), missing), Problem::NotFound);
        assert_eq!(refusal(Some(1), "Job failed."), Problem::Unavailable);
    }
}
