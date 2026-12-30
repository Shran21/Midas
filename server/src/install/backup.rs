//! A backup is an age file with a tar archive inside: the database, the settings, the keys and the
//! package library. The server only knows whom to encrypt it to, never how to read it again.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime, PrimitiveDateTime, macros::format_description};
use zeroize::Zeroizing;

use super::{
    Access, Layout, Result, age, files, now, postgres,
    settings::{self, Settings},
    step, system,
};
use crate::{
    checkpoints::{self, Document, Signer},
    database::{self, Database, driver as sqlx},
    revocations,
};

const FORMAT: u32 = 1;
const DOMAIN: &[u8] = b"midas backup v1\0";
const RECIPIENT: &str = "backup.pub";
const DATABASE: &str = "database.dump";
const CONTENTS: &str = "contents.json";
const MAX_CONTENTS: u64 = 64 << 20;
/// Notes of revoked credentials, written by the server itself.
pub const REVOKED: &str = "revoked";
/// A daily backup with some room for a long night.
pub const OVERDUE: std::time::Duration = std::time::Duration::from_secs(30 * 3600);

/// What makes this server itself. The passwords of the database belong to its machine.
const KEPT: [(&str, Access); 13] = [
    ("setup.toml", Access::Administrators),
    ("extra.env", system::ENVIRONMENT),
    (RECIPIENT, Access::Everyone),
    ("agent-ca.pem", Access::Everyone),
    ("tls.pem", Access::Everyone),
    ("tls-ca.pem", Access::Everyone),
    ("audit-ca.pem", Access::Everyone),
    ("secrets/agent-ca.key", Access::Service),
    ("secrets/auth.key", Access::Service),
    ("secrets/audit.key", Access::Service),
    ("secrets/tls.key", Access::Service),
    ("secrets/smtp.password", Access::Service),
    ("secrets/audit.token", Access::Service),
];

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contents {
    midas_backup: u32,
    pub server: String,
    pub version: String,
    pub created_at: String,
    files: Vec<Entry>,
}

struct Source {
    name: String,
    path: PathBuf,
}

/// Counts and hashes what passes through.
struct Measured<T> {
    inner: T,
    hash: Sha256,
    size: u64,
}

impl<T> Measured<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            hash: Sha256::new(),
            size: 0,
        }
    }

    fn entry(self, name: String) -> Entry {
        Entry {
            name,
            size: self.size,
            sha256: hex::encode(self.hash.finalize()),
        }
    }
}

impl<T: Read> Read for Measured<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.hash.update(&buffer[..read]);
        self.size += read as u64;
        Ok(read)
    }
}

/// The list of contents comes last, signed, so everything is read only once.
fn seal(
    out: impl Write,
    recipient: &str,
    signer: &Signer,
    server: &str,
    at: OffsetDateTime,
    sources: Vec<Source>,
) -> Result<()> {
    let failed = |error: std::io::Error| format!("the backup cannot be written: {error}");
    let out = age::seal(BufWriter::with_capacity(1 << 20, out), recipient.trim())
        .map_err(|error| format!("{RECIPIENT} or the place of the backups: {error}"))?;
    let mut archive = tar::Builder::new(out);
    let header = |size: u64| {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(0o600);
        header.set_mtime(at.unix_timestamp().try_into().unwrap_or_default());
        header
    };
    let mut entries = Vec::new();
    for Source { name, path } in sources {
        let broken = |error: std::io::Error| format!("{}: {error}", path.display());
        let file = match File::open(&path) {
            Ok(file) => file,
            // A package may have been removed since the list was made.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(broken(error)),
        };
        let size = file.metadata().map_err(broken)?.len();
        let mut content = Measured::new(file.take(size));
        archive
            .append_data(&mut header(size), &name, &mut content)
            .map_err(broken)?;
        let entry = content.entry(name);
        if entry.size != size {
            return Err(format!("{} changed while it was read", path.display()));
        }
        entries.push(entry);
    }
    let contents = Contents {
        midas_backup: FORMAT,
        server: server.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        created_at: stamp(at),
        files: entries,
    };
    let text = serde_json::to_string(&contents).map_err(|error| error.to_string())?;
    let document = serde_json::to_vec(&signer.seal(DOMAIN, text)).map_err(|e| e.to_string())?;
    archive
        .append_data(
            &mut header(document.len() as u64),
            CONTENTS,
            document.as_slice(),
        )
        .map_err(failed)?;
    archive
        .into_inner()
        .and_then(|out| out.finish())
        .and_then(|mut out| out.flush())
        .map_err(failed)
}

/// Where a file of the archive goes, or nothing for a name we never write.
fn place(folder: &Path, name: &str) -> Option<PathBuf> {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-=+".contains(&byte))
    };
    let parts: Vec<_> = name.split('/').collect();
    let known = name == DATABASE
        || matches!(parts.as_slice(), ["acme", _] | ["packages", _, _])
        || name
            .strip_prefix("config/")
            .is_some_and(|name| KEPT.iter().any(|(kept, _)| *kept == name));
    (known && parts.iter().all(|part| plain(part))).then(|| {
        parts
            .iter()
            .fold(folder.to_path_buf(), |path, part| path.join(part))
    })
}

/// Unpacks a backup into an empty folder. It counts only when every file is what `signed_by` signed.
fn open(input: impl Read, key: &str, signed_by: &str, into: &Path) -> Result<Contents> {
    let failed = |error: std::io::Error| format!("the backup cannot be read: {error}");
    let public = checkpoints::public_key(signed_by)?;
    let identity = age::Identity::parse(key.trim())
        .map_err(|_| "this is not a recovery key (AGE-SECRET-KEY-1...)".to_owned())?;
    let plain = age::open(BufReader::with_capacity(1 << 20, input), &identity)
        .map_err(|error| format!("this recovery key does not open the backup: {error}"))?;
    let mut archive = tar::Archive::new(plain);
    let mut found = BTreeMap::new();
    let mut document = None;
    for entry in archive.entries().map_err(failed)? {
        let mut entry = entry.map_err(failed)?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let strange = || format!("the backup has something in it that does not belong: {name:?}");
        if document.is_some() || entry.header().entry_type() != tar::EntryType::Regular {
            return Err(strange());
        }
        if name == CONTENTS {
            if entry.size() > MAX_CONTENTS {
                return Err(strange());
            }
            let mut text = Vec::new();
            entry.read_to_end(&mut text).map_err(failed)?;
            document = Some(text);
            continue;
        }
        let target = place(into, &name).ok_or_else(strange)?;
        let broken = |error: std::io::Error| format!("{}: {error}", target.display());
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(broken)?;
        }
        // An existing file is refused, so a name can come only once.
        let mut file = files::private(&target).map_err(broken)?;
        let mut content = Measured::new(&mut entry);
        std::io::copy(&mut content, &mut file).map_err(broken)?;
        file.sync_all().map_err(broken)?;
        found.insert(name.clone(), content.entry(name));
    }
    // Only its very end shows that nothing was cut off.
    std::io::copy(&mut archive.into_inner(), &mut std::io::sink()).map_err(failed)?;
    let contents = document
        .and_then(|text| serde_json::from_slice::<Document>(&text).ok())
        .and_then(|document| document.open(DOMAIN, &public))
        .ok_or("the backup was not made by the server with this key")?;
    let contents: Contents = serde_json::from_str(&contents)
        .map_err(|_| "the backup was made by a newer version of MIDAS")?;
    if contents.midas_backup != FORMAT {
        return Err("the backup was made by a newer version of MIDAS".into());
    }
    if contents.files.len() != found.len()
        || contents
            .files
            .iter()
            .any(|entry| found.get(&entry.name) != Some(entry))
    {
        return Err("the backup is damaged: its files are not the ones it lists".into());
    }
    Ok(contents)
}

fn stamp(at: OffsetDateTime) -> String {
    at.format(format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
    ))
    .unwrap_or_default()
}

fn time_of(stamp: &str) -> Option<OffsetDateTime> {
    PrimitiveDateTime::parse(
        stamp,
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z"),
    )
    .ok()
    .map(PrimitiveDateTime::assume_utc)
}

const NAME: &[time::format_description::BorrowedFormatItem<'_>] =
    format_description!("[year][month][day]T[hour][minute][second]Z");

fn file_name(host: &str, at: OffsetDateTime) -> String {
    format!(
        "midas-backup-{host}-{}.age",
        at.format(NAME).unwrap_or_default()
    )
}

/// The time in the name of one of this server's own backups.
fn own(host: &str, name: &str) -> Option<OffsetDateTime> {
    let time = name
        .strip_prefix("midas-backup-")?
        .strip_prefix(host)?
        .strip_prefix('-')?
        .strip_suffix(".age")?;
    PrimitiveDateTime::parse(time, NAME)
        .ok()
        .map(PrimitiveDateTime::assume_utc)
}

/// Keeps the last backup of each of the newest `daily` days and `weekly` weeks.
fn superfluous(mut times: Vec<OffsetDateTime>, daily: u16, weekly: u16) -> Vec<OffsetDateTime> {
    times.sort_unstable();
    let mut days = Vec::new();
    let mut weeks = Vec::new();
    let mut gone = Vec::new();
    for time in times.into_iter().rev() {
        let day = time.date();
        let week = day - Duration::days(day.weekday().number_days_from_monday().into());
        let first = |seen: &mut Vec<time::Date>, period, limit: u16| {
            let new = !seen.contains(&period) && seen.len() < limit.into();
            if new {
                seen.push(period);
            }
            new
        };
        let (of_day, of_week) = (
            first(&mut days, day, daily),
            first(&mut weeks, week, weekly),
        );
        if !(of_day || of_week) {
            gone.push(time);
        }
    }
    gone
}

/// The folder is never created here: it could end up on this very machine, under a place that is
/// not connected at the moment.
pub fn place_ready(settings: &Settings) -> Result<()> {
    match &settings.backup {
        Some(backup) if !backup.folder.is_dir() => Err(format!(
            "backup.folder {} is missing; create it, or connect the place it is on",
            backup.folder.display()
        )),
        _ => Ok(()),
    }
}

/// What the panel and midas-setup check show.
#[derive(Debug, Serialize)]
pub struct State {
    pub configured_at: i64,
    pub attempted_at: Option<i64>,
    pub succeeded_at: Option<i64>,
    pub bytes: Option<i64>,
    pub error: Option<String>,
    pub overdue: bool,
    pub notes_owed: i32,
    pub notes_error: Option<String>,
}
database::postgres_row!(State {
    configured_at,
    attempted_at,
    succeeded_at,
    bytes,
    error,
    overdue,
    notes_owed,
    notes_error,
});

/// Nothing when no backups are set up.
pub async fn state(database: &Database) -> std::result::Result<Option<State>, sqlx::Error> {
    read_state(database.pool()).await
}

pub(crate) async fn read_state(
    pool: &sqlx::PgPool,
) -> std::result::Result<Option<State>, sqlx::Error> {
    sqlx::query_as("SELECT extract(epoch FROM configured_at)::bigint AS configured_at, extract(epoch FROM attempted_at)::bigint AS attempted_at, extract(epoch FROM succeeded_at)::bigint AS succeeded_at, bytes, error, coalesce(succeeded_at, configured_at) < clock_timestamp() - make_interval(secs => $1) AS overdue, owed AS notes_owed, owed_error AS notes_error FROM midas.backup_state")
        .bind(OVERDUE.as_secs_f64())
        .fetch_optional(pool)
        .await
}

/// The empty folder a share is mounted on would take the backups as well, and keep them here.
pub fn connected(backup: &settings::Backup) -> Result<()> {
    let mark = backup.folder.join(REVOKED);
    match mark.is_dir() {
        true => Ok(()),
        false => Err(format!(
            "{} is not there; is the place of the backups connected?",
            mark.display()
        )),
    }
}

pub struct Request<'a> {
    pub from: &'a Path,
    pub key: &'a str,
    pub signed_by: &'a str,
    /// Settings for the new machine; without them those of the backup hold.
    pub config: Option<&'a Path>,
    /// The notes of revocations; nothing means that the administrator goes without them.
    pub revoked: Option<&'a Path>,
    /// Data of MIDAS that is already on this machine may go.
    pub replace: bool,
}

impl Layout {
    /// Makes the pair of keys for the backups. Only the half for encrypting stays here.
    pub fn new_backup_key(&self) -> Result<Zeroizing<String>> {
        system::supported()?;
        let failed = |error: age::Error| format!("no key could be made: {error}");
        let identity = age::Identity::generate().map_err(failed)?;
        files::write(
            &self.config.join(RECIPIENT),
            format!("{}\n", identity.recipient().map_err(failed)?).as_bytes(),
            Access::Everyone,
        )?;
        identity.secret().map_err(failed)
    }

    /// Whether backups are wanted and nobody can read them yet.
    pub fn needs_backup_key(&self) -> bool {
        self.read_settings()
            .is_ok_and(|settings| settings.backup.is_some())
            && !self.config.join(RECIPIENT).exists()
    }

    /// The timer, the folder for the server's notes, and the row the panel reads.
    pub(super) fn arrange_backups(&self, settings: &Settings, new: bool) -> Result<()> {
        if let Some(backup) = &settings.backup {
            // Only while somebody is setting the place up. Later its absence means that the place
            // is not connected, and an upgrade goes on without it.
            if new {
                system::notes_folder(&backup.folder.join(REVOKED))?;
            } else if let Err(error) = connected(backup) {
                println!("Warning: {error}");
            }
        }
        self.cluster(settings).sql(
            "midas",
            if settings.backup.is_some() {
                "INSERT INTO midas.backup_state DEFAULT VALUES ON CONFLICT DO NOTHING;"
            } else {
                "DELETE FROM midas.backup_state;"
            },
        )?;
        system::schedule_backups(settings.backup.as_ref().map(|backup| backup.at.as_str()))
    }

    /// Makes a backup now; what the timer runs as well.
    pub fn back_up_now(&self) -> Result<PathBuf> {
        system::supported()?;
        let settings = self.read_settings()?;
        let result = self.make_backup(&settings);
        let outcome = match &result {
            Ok(path) => format!(
                "succeeded_at = clock_timestamp(), bytes = {}, error = NULL",
                std::fs::metadata(path).map_or(0, |about| about.len())
            ),
            Err(error) => format!("error = {}", postgres::literal(error, 500)),
        };
        let noted = self.cluster(&settings).sql(
            "midas",
            &format!("UPDATE midas.backup_state SET attempted_at = clock_timestamp(), {outcome};"),
        );
        let path = result?;
        noted?;
        Ok(path)
    }

    fn make_backup(&self, settings: &Settings) -> Result<PathBuf> {
        let backup = settings
            .backup
            .as_ref()
            .ok_or("there is no [backup] in the setup file")?;
        connected(backup)?;
        let recipient = std::fs::read_to_string(self.config.join(RECIPIENT)).map_err(|_| {
            "there is no key for the backups yet; run midas-setup backup key".to_owned()
        })?;
        let seed = crate::config::authentication_key(&self.secret("audit.key"))
            .map_err(|error| format!("audit.key cannot be read: {error}"))?;
        let dump = self.backup.join("current.dump");
        let _ = std::fs::remove_file(&dump);
        let at = OffsetDateTime::now_utc();
        self.cluster(settings).dump(&dump)?;
        let name = file_name(&settings.web_host, at);
        let (path, partial) = (
            backup.folder.join(&name),
            backup.folder.join(format!("{name}.partial")),
        );
        let failed = |error: std::io::Error| format!("{}: {error}", partial.display());
        let written = self.sources(&dump).and_then(|sources| {
            let file = files::private(&partial).map_err(failed)?;
            seal(
                &file,
                &recipient,
                &Signer::new(&seed)?,
                &settings.origin(),
                at,
                sources,
            )?;
            file.sync_all().map_err(failed)?;
            drop(file);
            std::fs::rename(&partial, &path).map_err(failed)
        });
        let _ = std::fs::remove_file(&dump);
        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        written?;
        let names = std::fs::read_dir(&backup.folder).map_err(failed)?;
        let times = names
            .filter_map(|entry| own(&settings.web_host, entry.ok()?.file_name().to_str()?))
            .collect();
        for time in superfluous(times, backup.daily, backup.weekly) {
            let old = backup.folder.join(file_name(&settings.web_host, time));
            // A place that takes files but never gives them up is even better.
            if let Err(error) = std::fs::remove_file(&old) {
                println!("{} stays: {error}", old.display());
            }
        }
        Ok(path)
    }

    fn sources(&self, dump: &Path) -> Result<Vec<Source>> {
        // The database first: a file added later is only one too many.
        let mut sources = vec![Source {
            name: DATABASE.into(),
            path: dump.to_path_buf(),
        }];
        for (name, _) in KEPT {
            let path = self.config.join(name);
            if path.exists() {
                let name = format!("config/{name}");
                sources.push(Source { name, path });
            }
        }
        let packages = self.state.join("packages");
        for (name, path) in listing(&packages)? {
            if path.is_dir() {
                for (file, path) in listing(&path)? {
                    if !file.ends_with(".part") {
                        let name = format!("packages/{name}/{file}");
                        sources.push(Source { name, path });
                    }
                }
            }
        }
        for (name, path) in listing(&self.state.join("acme"))? {
            if path.is_file() {
                let name = format!("acme/{name}");
                sources.push(Source { name, path });
            }
        }
        match sources
            .iter()
            .find(|source| place(Path::new(""), &source.name).is_none())
        {
            Some(source) => Err(format!("{} has an unexpected name", source.path.display())),
            None => Ok(sources),
        }
    }

    /// Sets up this machine as the server the backup was made of.
    pub async fn restore(&self, request: Request<'_>) -> Result<()> {
        system::supported()?;
        if self.is_set_up() {
            return Err(
                "this machine is already set up; restore on a freshly installed one".into(),
            );
        }
        let revoked = match request.revoked {
            Some(folder) => revocations::read(folder)
                .map_err(|error| format!("{} cannot be read: {error}", folder.display()))?,
            None => Vec::new(),
        };
        self.create_folders()?;
        let staging = self.backup.join("restore");
        let _ = std::fs::remove_dir_all(&staging);
        files::directory(&staging, Access::Administrators)?;
        let result = self.restore_from(&staging, &request, &revoked).await;
        std::fs::remove_dir_all(&staging)
            .map_err(|error| format!("{}: {error}", staging.display()))?;
        let settings = result?;
        let result = self.start_up(&settings, true).await;
        if result.is_err() {
            system::stand_down();
        }
        result
    }

    async fn restore_from(
        &self,
        staging: &Path,
        request: &Request<'_>,
        revoked: &[([u8; 32], Option<String>)],
    ) -> Result<Settings> {
        step("Opening the backup");
        let file = File::open(request.from)
            .map_err(|error| format!("{} cannot be read: {error}", request.from.display()))?;
        let contents = open(file, request.key, request.signed_by, staging)?;
        println!(
            "Backup of {} from {}, made by MIDAS {}",
            contents.server, contents.created_at, contents.version
        );
        let made = time_of(&contents.created_at).ok_or("the backup does not tell its time")?;
        let kept = staging.join("config/setup.toml");
        let path = request.config.unwrap_or(&kept);
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
        let settings = Settings::parse(&text)?;
        if settings.origin() != contents.server {
            return Err(format!(
                "the server stays {}: every passkey is bound to it",
                contents.server
            ));
        }
        place_ready(&settings)?;
        let cluster = self.cluster(&settings);
        step("Preparing the database");
        for (name, access) in KEPT {
            let from = staging.join("config").join(name);
            // The settings come last: only they make this a server that may start.
            if name != "setup.toml" && from.exists() {
                let content = std::fs::read(&from)
                    .map(Zeroizing::new)
                    .map_err(|error| format!("{}: {error}", from.display()))?;
                files::write(&self.config.join(name), &content, access)?;
            }
        }
        if let Some(own) = &settings.certificate
            && request.config.is_some()
        {
            self.take_certificate(&settings, &own.cert, &own.key, own.ca.as_deref())?;
        }
        self.create_secrets(&settings)?;
        self.prepare_database(&settings)?;
        let tables = cluster.sql(
            "midas",
            "SELECT count(*) FROM pg_tables WHERE schemaname = 'midas';",
        )?;
        if tables.trim() != "0" && !request.replace {
            return Err(
                "the database on this machine already has data of MIDAS; add --replace to give it up"
                    .into(),
            );
        }
        step("Restoring the database");
        cluster.sql("midas", "DROP SCHEMA midas CASCADE;")?;
        cluster.load(&staging.join(DATABASE))?;
        let url = self.url("migrate", "migrate.password", settings.database.port)?;
        let status = database::migration_status(&url, true)
            .await
            .map_err(|error| format!("the restored database cannot be used: {error}"))?;
        if status.newer {
            return Err(format!(
                "the backup was made by MIDAS {}; install that version or a later one first",
                contents.version
            ));
        }
        database::migrate(&url, true)
            .await
            .map_err(|error| format!("the restored database could not be updated: {error}"))?;
        cluster.sql("midas", &self.settle(&settings, made, revoked))?;
        step("Restoring the files");
        for folder in ["packages", "acme"] {
            for (name, path) in listing(&staging.join(folder))? {
                let target = self.state.join(folder).join(&name);
                if path.is_dir() {
                    files::directory(&target, Access::Service)?;
                    for (file, path) in listing(&path)? {
                        files::take(&path, &target.join(file), Access::Service)?;
                    }
                } else {
                    files::take(&path, &target, Access::Service)?;
                }
            }
        }
        files::write(&self.settings(), text.as_bytes(), Access::Administrators)?;
        Ok(settings)
    }

    fn settle(
        &self,
        settings: &Settings,
        made: OffsetDateTime,
        revoked: &[([u8; 32], Option<String>)],
    ) -> String {
        // No more than one checkpoint was made every five minutes, and a folder shows them itself.
        let since = (OffsetDateTime::now_utc() - made).whole_minutes().max(0) / 5 + 2;
        let shown = settings
            .audit
            .folder
            .as_ref()
            .and_then(|folder| listing(folder).ok())
            .into_iter()
            .flatten()
            .filter_map(|(name, _)| checkpoints::number(&name))
            .max()
            .unwrap_or(0);
        settle_sql(&stamp(made), since, shown + 1, revoked)
    }
}

/// The transaction around `restored.sql`.
pub fn settle_sql(
    backup_at: &str,
    since: i64,
    free: i64,
    revoked: &[([u8; 32], Option<String>)],
) -> String {
    let reason = format!(
        "Visszaállítás a {backup_at} mentésből; nézd át a rendszert, mielőtt feloldod. / Restored from the backup of {backup_at}; look around before lifting it."
    );
    let mut sql = format!(
        "BEGIN;
CREATE TEMPORARY TABLE restoring ON COMMIT DROP AS SELECT {at}::timestamptz AS backup_at,
    greatest({free}, {since} + (SELECT coalesce(max(number), 0) FROM midas.audit_checkpoints)) AS free_checkpoint,
    {reason}::text AS reason;
CREATE TEMPORARY TABLE revoked_since (fingerprint bytea PRIMARY KEY, revoked_at timestamptz NOT NULL) ON COMMIT DROP;\n",
        at = postgres::literal(backup_at, 40),
        reason = postgres::literal(&reason, 500),
    );
    for (credential, at) in revoked {
        let at = at.as_deref().map_or_else(
            || "clock_timestamp()".to_owned(),
            |at| postgres::literal(at, 40),
        );
        sql.push_str(&format!(
            "INSERT INTO revoked_since VALUES ('\\x{}', {at});\n",
            hex::encode(credential)
        ));
    }
    sql + include_str!("../../database/restored.sql") + "COMMIT;\n"
}

fn listing(folder: &Path) -> Result<Vec<(String, PathBuf)>> {
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(failed)?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        found.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
        ));
    }
    found.sort_unstable();
    Ok(found)
}

/// How old the newest backup in the folder is, by its name.
pub fn age_of_newest(folder: &Path, host: &str) -> Result<Option<std::time::Duration>> {
    let newest = listing(folder)?
        .iter()
        .filter_map(|(name, _)| own(host, name))
        .max();
    Ok(newest.map(|at| {
        now().saturating_sub(std::time::Duration::from_secs(
            at.unix_timestamp().try_into().unwrap_or_default(),
        ))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("midas-backup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn source(&self, name: &str, content: &[u8]) -> Source {
            let path = self.0.join(name.replace('/', "_"));
            std::fs::write(&path, content).unwrap();
            Source {
                name: name.into(),
                path,
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn at(text: &str) -> OffsetDateTime {
        time_of(text).unwrap()
    }

    fn key(identity: &age::Identity) -> String {
        identity.secret().unwrap().to_string()
    }

    #[test]
    fn a_backup_opens_only_whole_with_its_key_and_as_the_servers_own() {
        let folder = Folder::new();
        let (signer, other) = (
            Signer::new(&[1; 32]).unwrap(),
            Signer::new(&[2; 32]).unwrap(),
        );
        let identity = age::Identity::generate().unwrap();
        let package = format!("packages/{}/{}", uuid::Uuid::new_v4(), "ab".repeat(32));
        let large = vec![7u8; 300_000];
        let make = |signer: &Signer, extra: Option<Source>| {
            let mut sources = vec![
                folder.source(DATABASE, b"the database"),
                folder.source("config/secrets/auth.key", &[9; 32]),
                folder.source(&package, &large),
                Source {
                    name: "packages/gone/meanwhile".into(),
                    path: folder.0.join("gone"),
                },
            ];
            sources.extend(extra);
            let mut out = Vec::new();
            let recipient = format!("{}\n", identity.recipient().unwrap());
            let server = "https://midas.example.com";
            seal(
                &mut out,
                &recipient,
                signer,
                server,
                at("2026-12-31T02:30:00Z"),
                sources,
            )
            .unwrap();
            out
        };
        let read = |bytes: &[u8], identity: &age::Identity, signed_by: &Signer| {
            let into = Folder::new();
            let result = open(bytes, &key(identity), &signed_by.public_key(), &into.0);
            result.map(|contents| (contents, into))
        };
        let good = make(&signer, None);
        let (contents, into) = read(&good, &identity, &signer).unwrap();
        assert_eq!(contents.server, "https://midas.example.com");
        assert_eq!(contents.created_at, "2026-12-31T02:30:00Z");
        assert_eq!(contents.files.len(), 3);
        assert_eq!(std::fs::read(into.0.join(&package)).unwrap(), large);
        assert_eq!(
            std::fs::read(into.0.join("config/secrets/auth.key")).unwrap(),
            [9; 32]
        );
        assert!(!good.windows(12).any(|part| part == b"the database"));

        let refused = |bytes: &[u8], identity: &age::Identity, signer: &Signer| {
            read(bytes, identity, signer)
                .err()
                .expect("it has to be refused")
        };
        let stranger = age::Identity::generate().unwrap();
        assert!(refused(&good, &stranger, &signer).contains("does not open"));
        // Everybody may know whom the backups are for, so a stranger can make one as well.
        let foreign = make(&other, None);
        assert!(refused(&foreign, &identity, &signer).contains("not made by the server"));
        for length in [100, good.len() / 2, good.len() - 1] {
            refused(&good[..length], &identity, &signer);
        }
        for position in [good.len() / 3, good.len() - 5] {
            let mut changed = good.clone();
            changed[position] ^= 1;
            refused(&changed, &identity, &signer);
        }
        let strange = folder.source("config/secrets/postgres.password", b"x");
        assert!(refused(&make(&signer, Some(strange)), &identity, &signer).contains("not belong"));
        let twice = folder.source(DATABASE, b"another one");
        refused(&make(&signer, Some(twice)), &identity, &signer);
        assert!(
            open(
                &good[..],
                "AGE-SECRET-KEY-1ABC",
                &signer.public_key(),
                &into.0
            )
            .is_err()
        );
        assert!(open(&good[..], &key(&identity), "short", &into.0).is_err());
    }

    #[test]
    fn names_never_lead_out_of_the_folder() {
        let folder = Path::new("into");
        assert!(place(folder, "config/tls.pem").is_some());
        assert!(place(folder, "acme/cached_cert_Ab-_=").is_some());
        for name in [
            "",
            "database.dump/x",
            "config/server.env",
            "config/../setup.toml",
            "config/secrets/database.password",
            "acme/..",
            "acme/.hidden",
            "acme/a\\b",
            "acme/c:d",
            "packages/x",
            "packages/../y",
            "packages/a/b/c",
            "/etc/passwd",
        ] {
            assert_eq!(place(folder, name), None, "{name:?}");
        }
    }

    #[test]
    fn the_last_one_of_each_day_and_week_is_kept() {
        let host = "midas.example.com";
        let first = at("2026-12-01T02:30:00Z");
        // Sixty nights, the last one with a second backup in the afternoon.
        let mut times: Vec<_> = (0..60).map(|day| first + Duration::days(day)).collect();
        times.push(first + Duration::days(59) + Duration::hours(12));
        let gone = superfluous(times.clone(), 3, 2);
        times.retain(|time| !gone.contains(time));
        let kept: Vec<_> = times.iter().map(|time| stamp(*time)).collect();
        assert_eq!(
            kept,
            [
                "2027-01-24T02:30:00Z",
                "2027-01-27T02:30:00Z",
                "2027-01-28T02:30:00Z",
                "2027-01-29T14:30:00Z",
            ],
            "Sunday closes a week"
        );
        assert!(superfluous(vec![first], 1, 0).is_empty());

        let name = file_name(host, first);
        assert_eq!(name, "midas-backup-midas.example.com-20261201T023000Z.age");
        assert_eq!(own(host, &name), Some(first));
        for other in [
            "midas-backup-other.example.com-20261201T023000Z.age",
            "midas-backup-midas.example.com-20261201T023000Z.age.partial",
            "midas-backup-midas.example.com-before-the-move.age",
            "revoked",
        ] {
            assert_eq!(own(host, other), None, "{other}");
        }
    }

    #[test]
    fn a_new_machine_gets_what_the_backup_says_and_nothing_else_as_sql() {
        let revoked = [
            ([0xab; 32], Some("2026-12-31T10:00:00Z".to_owned())),
            ([0xcd; 32], None),
        ];
        let sql = settle_sql("2026-12-31T02:30:00Z", 7, 41, &revoked);
        assert!(sql.starts_with("BEGIN;\n") && sql.ends_with("COMMIT;\n"));
        assert!(sql.contains(&format!(
            "VALUES ('\\x{}', '2026-12-31T10:00:00Z');\n",
            "ab".repeat(32)
        )));
        assert!(sql.contains(&format!(
            "VALUES ('\\x{}', clock_timestamp());\n",
            "cd".repeat(32)
        )));
        assert_eq!(postgres::literal("it's\n'x'", 500), "'it''s ''x'''");
        assert_eq!(postgres::literal("abc", 2), "'ab'");
    }
}
