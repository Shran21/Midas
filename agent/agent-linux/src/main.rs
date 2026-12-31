#[cfg(any(test, unix))]
mod desktops;
mod health;
mod inventory;
#[cfg(unix)]
mod scripts;
#[cfg(unix)]
mod support;
#[cfg(unix)]
mod terminal;
#[cfg(unix)]
mod tools;
mod update;
mod updates;

use std::{path::PathBuf, process::ExitCode, sync::Arc};

use clap::{Parser, Subcommand};
use midas_agent_core::host::{
    config::Paths,
    runner::{self, State},
};
use midas_protocol::enrollment::Platform;

const CONFIG: &str = "/etc/midas-agent/config.json";
const STATE: &str = "/var/lib/midas-agent";

#[derive(Parser)]
#[command(version, about = "MIDAS Linux agent")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Enrolls with a token read from standard input.
    Enroll {
        #[arg(long, default_value = CONFIG)]
        config: PathBuf,
        #[arg(long, default_value = STATE)]
        state: PathBuf,
    },
    /// Runs the agent in the foreground; systemd starts it this way.
    Run {
        #[arg(long, default_value = CONFIG)]
        config: PathBuf,
        #[arg(long, default_value = STATE)]
        state: PathBuf,
    },
    /// Answers one request for package updates; systemd starts it as root for the agent.
    #[command(hide = true)]
    UpdatesHelper,
    /// Answers one request to replace the agent; systemd starts it as root for the agent.
    #[command(hide = true)]
    UpdateHelper,
    /// Puts the previous agent back when a new one did not prove itself.
    #[command(hide = true)]
    UpdateReturn,
    /// Holds one root terminal; systemd starts it for the agent.
    #[command(hide = true)]
    TerminalHelper,
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

async fn terminated() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

type Helper = fn(&std::path::Path) -> Result<(), String>;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let help: Option<Helper> = match cli.command {
        Command::UpdatesHelper => Some(updates::help),
        Command::UpdateHelper => Some(update::help),
        Command::UpdateReturn => Some(update::undo),
        #[cfg(unix)]
        Command::TerminalHelper => Some(terminal::help),
        _ => None,
    };
    if let Some(help) = help {
        return match help(std::path::Path::new(CONFIG)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    match cli.command {
        Command::UpdatesHelper
        | Command::UpdateHelper
        | Command::UpdateReturn
        | Command::TerminalHelper => ExitCode::FAILURE,
        Command::Enroll { config, state } => {
            let mut token = String::new();
            if std::io::stdin().read_line(&mut token).is_err() || token.trim().is_empty() {
                eprintln!("error: provide the enrollment token on standard input");
                return ExitCode::FAILURE;
            }
            let paths = Paths::with_config(state, config);
            match runtime.block_on(runner::enroll_with(&paths, Platform::Linux, &token)) {
                Ok(message) => {
                    println!("{message}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Run { config, state } => {
            tracing_subscriber::fmt().with_ansi(false).init();
            let paths = Paths::with_config(state, config);
            let (stop, stopped) = tokio::sync::watch::channel(false);
            let (state, mut observed) = tokio::sync::watch::channel(State::Starting);
            runtime.spawn(async move {
                terminated().await;
                stop.send_replace(true);
            });
            runtime.spawn(async move {
                while observed.changed().await.is_ok() {
                    tracing::info!(state = ?*observed.borrow_and_update(), "agent state");
                }
            });
            #[cfg(unix)]
            let support = support::open(runtime.handle().clone())
                .inspect_err(|error| tracing::info!(%error, "remote support of desktops is off"))
                .ok();
            runtime.block_on(runner::serve(
                paths,
                Platform::Linux,
                runner::Probes {
                    #[cfg(unix)]
                    remote: support
                        .clone()
                        .map(|support| Arc::new(support::Backend(support)) as _),
                    #[cfg(not(unix))]
                    remote: None,
                    #[cfg(unix)]
                    scripts: Some(|root| Ok(Arc::new(scripts::Scripts::new(root)))),
                    #[cfg(not(unix))]
                    scripts: None,
                    #[cfg(unix)]
                    terminal: Some(|| Ok(Arc::new(terminal::Terminals::new(false)))),
                    #[cfg(not(unix))]
                    terminal: None,
                    #[cfg(unix)]
                    tools: Some(|| Ok(Arc::new(terminal::Terminals::new(true)))),
                    #[cfg(not(unix))]
                    tools: None,
                    // Joining a domain is for Windows; this agent may still be the connector.
                    domain: None,
                    provisioner: None,
                    // The agent's account may not restart the system.
                    restarter: None,
                    uptime: Some(uptime),
                    installer: None,
                    package: update::package(),
                    #[cfg(unix)]
                    replacer: Some(update::open),
                    #[cfg(not(unix))]
                    replacer: None,
                    #[cfg(unix)]
                    updater: Some(|_, _, _| Arc::new(updates::client::Helper)),
                    #[cfg(not(unix))]
                    updater: None,
                    #[cfg(unix)]
                    sessions: support.map(|support| {
                        midas_agent_core::sessions::Probe::new(Arc::new(move || support.sessions()))
                    }),
                    #[cfg(not(unix))]
                    sessions: None,
                    inventory: Some(Arc::new(inventory::collect)),
                    health: Some(Arc::new(health::check)),
                    checks: health::CHECKS.to_vec(),
                    profile: inventory::profile(),
                },
                state,
                stopped,
            ));
            ExitCode::SUCCESS
        }
    }
}

/// The first field of `/proc/uptime`, in seconds with a fraction.
fn uptime() -> Option<u64> {
    seconds(&std::fs::read_to_string("/proc/uptime").ok()?)
}

fn seconds(text: &str) -> Option<u64> {
    text.split(['.', ' ']).next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn uptime_is_read_in_whole_seconds() {
        assert_eq!(super::seconds("350735.47 234388.90\n"), Some(350_735));
        assert_eq!(super::seconds("later"), None);
    }

    use super::*;

    #[test]
    fn defaults_follow_the_package_layout() {
        let cli = Cli::try_parse_from(["midas-agent", "run"]).unwrap();
        let Command::Run { config, state } = cli.command else {
            panic!("run was not parsed");
        };
        assert_eq!(
            (config, state),
            (PathBuf::from(CONFIG), PathBuf::from(STATE))
        );
    }

    #[test]
    fn the_unit_runs_the_installed_binary_with_least_privilege() {
        let unit = include_str!("../packaging/midas-agent.service");
        let start =
            format!("ExecStart=/usr/bin/midas-agent run --config {CONFIG} --state {STATE}\n");
        assert!(unit.contains(&start), "{unit}");
        for setting in [
            "User=midas-agent\n",
            "NoNewPrivileges=yes\n",
            "CapabilityBoundingSet=\n",
            "ProtectSystem=strict\n",
            "ProtectHome=yes\n",
            "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\n",
            "SystemCallFilter=~@privileged @resources\n",
            "ConditionPathExists=/etc/midas-agent/config.json\n",
        ] {
            assert!(unit.contains(setting), "missing {setting}");
        }
    }
}
