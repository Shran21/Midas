use std::{path::PathBuf, process::ExitCode, time::Duration};

use clap::{Parser, Subcommand};
use midas_server::{
    auth::{AuthError, setup},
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
    /// Check every part of the installation.
    Check {
        /// Also send a test message to this address.
        #[arg(long)]
        mail: Option<String>,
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
