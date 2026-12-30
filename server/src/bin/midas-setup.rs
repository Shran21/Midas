use std::{path::PathBuf, process::ExitCode, time::Duration};

use clap::{Parser, Subcommand};
use midas_server::{
    auth::{AuthError, setup},
    checkpoints::{self, Evidence, Kind},
    database::{self, Database},
    install::{Layout, backup, report},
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
    /// Encrypted backups: make one now, or a new key for them.
    Backup {
        #[command(subcommand)]
        action: Backup,
    },
    /// A leaving customer: hand over what the server has of them, then delete it.
    Customer {
        #[command(subcommand)]
        action: Customer,
    },
    /// Set up this freshly installed machine from a backup of the server.
    Restore {
        /// The backup file.
        #[arg(long)]
        from: PathBuf,
        /// File with the recovery key, AGE-SECRET-KEY-1...
        #[arg(long)]
        key_file: PathBuf,
        /// The server's own key, as it was noted together with the recovery key.
        #[arg(long)]
        signed_by: String,
        /// Settings for the new machine, when its addresses or folders differ.
        #[arg(long)]
        config: Option<PathBuf>,
        /// The notes of revoked devices; without this, the folder "revoked" beside the backup.
        #[arg(long)]
        revoked: Option<PathBuf>,
        /// Go on without the notes: devices revoked after the backup are let in again.
        #[arg(long, conflicts_with = "revoked")]
        without_revoked: bool,
        /// Give up the data of MIDAS that the database on this machine already has.
        #[arg(long)]
        replace: bool,
    },
    /// Check every part of the installation.
    Check {
        /// Also send a test message to this address.
        #[arg(long)]
        mail: Option<String>,
    },
}

#[derive(Subcommand)]
enum Customer {
    /// Show every customer with its number.
    List,
    /// Write everything into a file, one JSON object a line; stored secrets are left out.
    Export {
        #[arg(long)]
        id: uuid::Uuid,
        #[arg(long)]
        output: PathBuf,
    },
    /// Make the record of some days: contact, outages, measurements, alerts and failures.
    Report {
        #[arg(long)]
        id: uuid::Uuid,
        /// The first day, like 2027-02-01, from midnight in the server's time zone.
        #[arg(long)]
        from: String,
        #[arg(long)]
        days: u16,
        #[arg(long, value_enum, default_value = "hu")]
        language: Language,
        /// A new file only administrators can read; without it the record is printed.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Delete everything for good; it stays in the backups until those are thinned out.
    Delete {
        #[arg(long)]
        id: uuid::Uuid,
        /// The exact name of the customer.
        #[arg(long)]
        name: String,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Language {
    Hu,
    En,
}

#[derive(Subcommand)]
enum Backup {
    /// Make a backup now.
    Run,
    /// Make a new recovery key; earlier backups still need the earlier one.
    Key,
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
        /// Number of a checkpoint made after a restoration you know about.
        #[arg(long)]
        restored: Vec<i64>,
        /// Number of a customer whose deletion you know about.
        #[arg(long)]
        deleted: Vec<uuid::Uuid>,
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
            action:
                Audit::Verify {
                    checkpoints,
                    key,
                    restored,
                    deleted,
                },
        } => match verify(&layout, checkpoints, &key, &restored, &deleted).await {
            Ok(true) => Ok(()),
            Ok(false) => return ExitCode::FAILURE,
            Err(error) => Err(error),
        },
        Action::Customer { action } => customer(&layout, action).map_err(Into::into),
        Action::Backup {
            action: Backup::Run,
        } => layout
            .back_up_now()
            .map(|path| println!("{}", path.display()))
            .map_err(Into::into),
        Action::Backup {
            action: Backup::Key,
        } => new_key(&layout).map_err(Into::into),
        Action::Restore {
            from,
            key_file,
            signed_by,
            config,
            revoked,
            without_revoked,
            replace,
        } => {
            let revoked = match (revoked, without_revoked) {
                (Some(folder), _) => Some(folder),
                (None, true) => None,
                (None, false) => Some(from.with_file_name(backup::REVOKED)),
            };
            restore(
                &layout,
                &key_file,
                backup::Request {
                    from: &from,
                    key: "",
                    signed_by: &signed_by,
                    config: config.as_deref(),
                    revoked: revoked.as_deref(),
                    replace,
                },
            )
            .await
        }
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
    if layout.needs_backup_key() {
        new_key(layout)?;
        println!("First backup: {}\n", layout.back_up_now()?.display());
    }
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

fn customer(layout: &Layout, action: Customer) -> Result<(), String> {
    match action {
        Customer::List => {
            for one in layout.customers()? {
                println!("{}  {} ({} devices)", one.id, one.name, one.devices);
            }
            Ok(())
        }
        Customer::Export { id, output } => layout.export_customer(id, &output).map(|_| ()),
        Customer::Report {
            id,
            from,
            days,
            language,
            output,
        } => {
            let language = match language {
                Language::Hu => report::Language::Hungarian,
                Language::En => report::Language::English,
            };
            layout.report_customer(id, report::day(&from)?, days, language, output.as_deref())
        }
        Customer::Delete { id, name } => {
            layout.delete_customer(id, &name)?;
            println!(
                "{name} is deleted. Remove the agents from its devices if they are still there."
            );
            Ok(())
        }
    }
}

fn new_key(layout: &Layout) -> Result<(), String> {
    let key = layout.new_backup_key()?;
    println!(
        "Keep these two away from this server. Nobody can restore a backup without them, and the \
         recovery key is not shown again:\n  recovery key: {}\n  server's key: {}\n",
        *key,
        layout.audit_key()?
    );
    Ok(())
}

async fn restore(
    layout: &Layout,
    key_file: &std::path::Path,
    request: backup::Request<'_>,
) -> Result<(), TransportError> {
    let text = Zeroizing::new(
        std::fs::read_to_string(key_file)
            .map_err(|error| format!("{} cannot be read: {error}", key_file.display()))?,
    );
    // The file may also have the comments and the public half that age-keygen writes.
    let key = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("AGE-SECRET-KEY-"))
        .ok_or("the key file has no line with AGE-SECRET-KEY-1...")?;
    if let Some(folder) = request.revoked
        && !folder.is_dir()
    {
        return Err(format!(
            "{} is missing. It says which devices were revoked after the backup; give its place \
             with --revoked, or let those devices in again with --without-revoked",
            folder.display()
        )
        .into());
    }
    let without = request.revoked.is_none();
    layout.restore(backup::Request { key, ..request }).await?;
    println!(
        "The server is restored. An emergency stop holds for all of it: sign in, look through the \
         devices, the operators and their roles, then lift it.\n\
         The earlier server must not start again: both would answer to the same devices."
    );
    if without {
        println!("Devices revoked after the backup can connect again. Revoke them once more.");
    }
    Ok(())
}

async fn verify(
    layout: &Layout,
    folder: PathBuf,
    key: &str,
    known: &[i64],
    deleted: &[uuid::Uuid],
) -> Result<bool, TransportError> {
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
    for setback in &evidence.setbacks {
        println!(
            "SET BACK    checkpoint {} of {}: the server returned to its backup of {}",
            setback.number, setback.at, setback.backup_at
        );
        for (chain, from, to) in &setback.lost {
            println!("LOST        {chain}: entries {from} to {to}, logged after that backup");
        }
    }
    for departure in &report.departures {
        println!(
            "DELETED     {}: a customer with {} entries, deleted at {}",
            departure.tenant, departure.entries, departure.at
        );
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
        && evidence.contradictions.is_empty()
        && evidence
            .setbacks
            .iter()
            .all(|setback| known.contains(&setback.number))
        && report
            .departures
            .iter()
            .all(|departure| deleted.contains(&departure.tenant));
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
