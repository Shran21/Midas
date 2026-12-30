//! A note of every revoked credential beside the backups, so that returning to an older backup
//! lets nobody back in. A note can only turn away, so it needs no signature.

use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio::{sync::Notify, task::JoinHandle};
use uuid::Uuid;

use crate::database::{Database, driver as sqlx};

const RETRY: Duration = Duration::from_secs(60);
/// A place that hangs, such as a share that went away, must not hold up the rest.
const PATIENCE: Duration = Duration::from_secs(30);
const PROBE: Duration = Duration::from_secs(3600);

type Written = (Vec<String>, Option<&'static str>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub tenant: Uuid,
    pub device: Uuid,
    pub revoked_at: String,
}

pub struct Journal {
    pool: PgPool,
    folder: PathBuf,
    revoked: Arc<Notify>,
    noted: HashSet<String>,
    writing: Option<JoinHandle<Written>>,
    probed: Option<Instant>,
}

impl Journal {
    pub fn new(database: &Database, folder: PathBuf, revoked: Arc<Notify>) -> Self {
        Self {
            pool: database.pool().clone(),
            folder,
            revoked,
            noted: HashSet::new(),
            writing: None,
            probed: None,
        }
    }

    pub async fn run(mut self) {
        loop {
            if let Err(error) = self.tick().await {
                tracing::error!(%error, "revocations could not be noted");
            }
            let _ = tokio::time::timeout(RETRY, self.revoked.notified()).await;
        }
    }

    /// Notes what is missing; how many are still owed.
    pub async fn tick(&mut self) -> Result<usize, sqlx::Error> {
        let revoked: Vec<(String, Uuid, Uuid, String)> = sqlx::query_as("SELECT encode(fingerprint, 'hex'), tenant_id, device_id, to_char(revoked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') FROM midas.agent_credentials WHERE revoked_at IS NOT NULL AND expires_at > clock_timestamp() ORDER BY revoked_at")
            .fetch_all(&self.pool).await?;
        let missing: Vec<_> = revoked
            .into_iter()
            .filter(|(credential, ..)| !self.noted.contains(credential))
            .map(|(credential, tenant, device, revoked_at)| {
                let note = Note {
                    tenant,
                    device,
                    revoked_at,
                };
                (credential, note)
            })
            .collect();
        let mut owed: HashSet<String> = missing.iter().map(|(name, _)| name.clone()).collect();
        let mut trouble = None;
        if !owed.is_empty() || self.probed.is_none_or(|at| at.elapsed() >= PROBE) {
            let folder = self.folder.clone();
            let mut writing = self.writing.take().unwrap_or_else(|| {
                tokio::task::spawn_blocking(move || match probe(&folder) {
                    None => write(&folder, &missing),
                    trouble => (Vec::new(), trouble),
                })
            });
            match tokio::time::timeout(PATIENCE, &mut writing).await {
                Ok(Ok((noted, error))) => {
                    for name in &noted {
                        owed.remove(name);
                    }
                    self.noted.extend(noted);
                    trouble = error;
                    self.probed = error.is_none().then(Instant::now);
                }
                Ok(Err(_)) => trouble = Some("write"),
                // It is waited for again, so that no more than one ever hangs.
                Err(_) => {
                    self.writing = Some(writing);
                    trouble = Some("timeout");
                }
            }
        }
        let owed = owed.len();
        if let Some(error) = trouble {
            tracing::error!(
                owed,
                error,
                "revocations cannot be noted beside the backups"
            );
        }
        sqlx::query("UPDATE midas.backup_state SET owed = $1, owed_error = $2 WHERE owed <> $1 OR owed_error IS DISTINCT FROM $2")
            .bind(i32::try_from(owed).unwrap_or(i32::MAX)).bind(trouble)
            .execute(&self.pool).await?;
        Ok(owed)
    }
}

fn reason(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "missing_folder",
        std::io::ErrorKind::PermissionDenied => "denied",
        _ => "write",
    }
}

/// Trouble has to show before the first revocation, not with it.
fn probe(folder: &Path) -> Option<&'static str> {
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(folder.join("writable.txt"))
        .err()
        .map(|error| reason(&error))
}

fn write(folder: &Path, missing: &[(String, Note)]) -> Written {
    let mut noted = Vec::new();
    for (credential, note) in missing {
        let text = serde_json::to_string(note).unwrap_or_default() + "\n";
        let mut options = std::fs::OpenOptions::new();
        let file = options
            .write(true)
            .create_new(true)
            .open(folder.join(format!("{credential}.json")));
        let error = match file {
            Ok(mut file) => match file
                .write_all(text.as_bytes())
                .and_then(|()| file.sync_all())
            {
                Ok(()) => None,
                Err(_) => Some("write"),
            },
            // Whatever it says, its name is what counts.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(error) => Some(reason(&error)),
        };
        if error.is_some() {
            return (noted, error);
        }
        noted.push(credential.clone());
    }
    (noted, None)
}

/// The noted credentials, each with the time of its revocation when the note still tells it.
pub fn read(folder: &Path) -> std::io::Result<Vec<([u8; 32], Option<String>)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(credential) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|name| hex::decode(name).ok())
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        else {
            continue;
        };
        let at = std::fs::read(entry.path())
            .ok()
            .and_then(|text| serde_json::from_slice::<Note>(&text).ok())
            .map(|note| note.revoked_at)
            .filter(|at| {
                at.len() == 20
                    && at
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || b"-:TZ".contains(&byte))
            });
        found.push((credential, at));
    }
    found.sort_unstable();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_note_still_turns_its_credential_away() {
        let folder = std::env::temp_dir().join(format!("midas-revoked-{}", Uuid::new_v4()));
        let note = |second: u8| Note {
            tenant: Uuid::new_v4(),
            device: Uuid::new_v4(),
            revoked_at: format!("2026-12-31T10:00:{second:02}Z"),
        };
        let missing = [("11".repeat(32), note(1)), ("22".repeat(32), note(2))];
        assert_eq!(write(&folder, &missing), (vec![], Some("missing_folder")));
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(write(&folder, &missing[..1]).0.len(), 1);
        assert_eq!(write(&folder, &missing).0.len(), 2, "the first one stays");
        std::fs::write(folder.join(format!("{}.json", "33".repeat(32))), "x").unwrap();
        std::fs::write(folder.join("readme.txt"), "x").unwrap();
        std::fs::write(folder.join("44.json"), "x").unwrap();
        assert_eq!(
            read(&folder).unwrap(),
            [
                ([0x11; 32], Some("2026-12-31T10:00:01Z".into())),
                ([0x22; 32], Some("2026-12-31T10:00:02Z".into())),
                ([0x33; 32], None),
            ]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
