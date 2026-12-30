use std::{path::PathBuf, process::ExitCode, time::Duration};

use clap::{Parser, Subcommand};
use midas_server::{
    auth::{AuthError, setup},
    checkpoints::{self, Evidence, Kind},
    database::{self, Database},
    install::Layout,
    transport::TransportError,
};
use zeroize::Zeroizing;

/// Sets up a MIDAS server; without a command it issues the first administrator's link.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Issue a single-use link for the first administrator.
    Link,
    /// Set up the database, the keys, the relay and the service; can be run again.
    Install {
        #[arg(long)]
        config: PathBuf,
    },
    /// Back up and update the database, then restart the service; the packages run it too.
    Upgrade {
        /// Do nothing on a machine that has not been set up yet.
        #[arg(long)]
        if_set_up: bool,
    },
    /// Replace the server's own certificate.
    Certificate {
        #[arg(long)]
        cert: PathBuf,
        #[arg(long)]
        key: PathBuf,
        /// The root the clients trust, when it is not a public one.
        #[arg(long)]
        ca: Option<PathBuf>,
    },
    /// Audit checkpoints: show the key, or hold the log against copies kept elsewhere.
    Audit {
        #[command(subcommand)]
        action: Audit,
    },
    /// Check every part of the installation.
    Check {
        /// Also send a test message to this address.
        #[arg(long)]
        mail: Option<String>,
    },
}

#[derive(Subcommand)]
enum Audit {
    /// Print the public key; an auditor should keep it outside this server.
    Key,
    /// Look for rewritten, removed or missing entries.
    Verify {
        /// Folder with the checkpoint files that were kept outside this server.
        #[arg(long)]
        checkpoints: PathBuf,
        /// The public key as it was noted when the server was set up.
        #[arg(long)]
        key: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let layout = Layout::default();
    let result = match Arguments::parse().action.unwrap_or(Action::Link) {
        Action::Link => link(&layout).await,
        Action::Install { config } => install(&layout, config).await,
        Action::Upgrade { if_set_up } if if_set_up && !layout.is_set_up() => Ok(()),
        Action::Upgrade { .. } => layout.upgrade().await.map_err(Into::into),
        Action::Certificate { cert, key, ca } => layout
            .certificate(&cert, &key, ca.as_deref())
            .await
            .map_err(Into::into),
        Action::Audit { action: Audit::Key } => layout
            .audit_key()
            .map(|key| println!("{key}"))
            .map_err(Into::into),
        Action::Audit {
            action: Audit::Verify { checkpoints, key },
        } => match verify(&layout, checkpoints, &key).await {
            Ok(true) => Ok(()),
            Ok(false) => return ExitCode::FAILURE,
            Err(error) => Err(error),
        },
        Action::Check { mail } => match layout.check(mail.as_deref()).await {
            Ok(true) => Ok(()),
            Ok(false) => return ExitCode::FAILURE,
            Err(error) => Err(error.into()),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn install(layout: &Layout, config: PathBuf) -> Result<(), TransportError> {
    layout.install(&config).await?;
    let (url, origin) = layout.link_target()?;
    let database = Database::connect(&url, true, 1).await?;
    let token = setup::issue_token(&database, lifetime()?).await;
    database.close().await;
    match token {
        Ok(token) => println!(
            "MIDAS is ready. Open this link once, within {} minutes, to create the first administrator:\n{origin}/#setup={}",
            lifetime()?.as_secs() / 60,
            *token
        ),
        Err(AuthError::Conflict) => println!("MIDAS is ready at {origin}"),
        Err(_) => return Err("the first administrator's link could not be issued".into()),
    }
    Ok(())
}

async fn verify(layout: &Layout, folder: PathBuf, key: &str) -> Result<bool, TransportError> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&folder)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            files.push((name, std::fs::read(entry.path())?));
        }
    }
    let evidence = Evidence::read(files, key)?;
    let Some((first, last)) = evidence.period() else {
        return Err("the folder has no checkpoint signed with this key".into());
    };
    println!("{} checkpoints from {first} to {last}", evidence.len());
    let (url, _) = layout.link_target()?;
    let database = Database::connect(&url, true, 1).await?;
    let report = checkpoints::compare(&database, &evidence).await?;
    database.close().await;
    println!(
        "{} entries in {} chains; {} are newer than the last checkpoint",
        report.entries, report.chains, report.uncovered
    );
    for name in &evidence.rejected {
        println!("REJECTED    {name}: not signed with this key, or changed");
    }
    for number in &evidence.contradictions {
        println!("CONFLICT    checkpoint {number} does not fit the others");
    }
    for number in &evidence.absent {
        println!("NOT KEPT    checkpoint {number}");
    }
    for finding in &report.findings {
        let what = match finding.kind {
            Kind::Rewritten => "REWRITTEN  ",
            Kind::CutShort => "CUT SHORT  ",
            Kind::Removed => "REMOVED    ",
            Kind::Broken => "BROKEN     ",
        };
        let shown = finding.shown_by.as_ref().map_or_else(
            || "shown by the chain itself".to_owned(),
            |(number, at)| format!("shown by checkpoint {number} of {at}"),
        );
        println!(
            "{what} {}: entries {} to {}, {shown}",
            finding.chain, finding.from, finding.to
        );
    }
    let clean = report.findings.is_empty()
        && evidence.rejected.is_empty()
        && evidence.contradictions.is_empty();
    println!(
        "{}",
        match (clean, evidence.absent.is_empty()) {
            (true, true) => "The log agrees with every checkpoint.",
            (true, false) => "The log agrees with the checkpoints that were kept.",
            (false, _) => "The log does not agree with the evidence.",
        }
    );
    Ok(clean)
}

async fn link(layout: &Layout) -> Result<(), TransportError> {
    let (url, plaintext, origin) = match std::env::var("MIDAS_DATABASE_URL") {
        Ok(url) => (
            Zeroizing::new(url),
            database::local_plaintext_from_env()?,
            std::env::var("MIDAS_AUTH_ORIGIN").map_err(|_| "MIDAS_AUTH_ORIGIN is required")?,
        ),
        Err(_) => {
            let (url, origin) = layout.link_target()?;
            (url, true, origin)
        }
    };
    let database = Database::connect(&url, plaintext, 1).await?;
    let token = setup::issue_token(&database, lifetime()?)
        .await
        .map_err(|_| "setup authorization refused: an administrator may already exist")?;
    println!("{}/#setup={}", origin.trim_end_matches('/'), *token);
    database.close().await;
    Ok(())
}

fn lifetime() -> Result<Duration, TransportError> {
    let minutes: u64 = std::env::var("MIDAS_SETUP_MINUTES")
        .ok()
        .map_or(Ok(30), |value| value.parse())
        .map_err(|_| "MIDAS_SETUP_MINUTES must be a whole number")?;
    Ok(Duration::from_secs(minutes.saturating_mul(60)))
}
