//! Sets up and upgrades a MIDAS server together with its database and relay.

use std::{
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use zeroize::Zeroizing;

use crate::{
    alerts::{Mailer, SmtpSettings},
    database,
};

mod age;
pub mod backup;
pub mod certificate;
pub mod customer;
pub mod files;
pub mod postgres;
pub mod probe;
pub mod relay;
pub mod report;
pub mod settings;
#[cfg_attr(windows, path = "system_windows.rs")]
#[cfg_attr(not(windows), path = "system_linux.rs")]
mod system;
#[cfg(test)]
mod tests;

use postgres::Cluster;
use settings::Settings;

type Result<T> = std::result::Result<T, String>;

const KEPT_BACKUPS: usize = 3;
/// The accounts that start a tool here may not be allowed into the administrator's own folder.
const ANYWHERE: &str = if cfg!(windows) { "." } else { "/" };

/// Who may read a file or use a folder besides the administrators.
#[derive(Clone, Copy, Debug)]
pub enum Access {
    Administrators,
    /// The server may enter the folder; its files say for themselves who may read them.
    Shared,
    /// Belongs to the server.
    Service,
    /// Not secret.
    Everyone,
    Relay,
}

/// Where the packages put things and this tool keeps them.
pub struct Layout {
    pub config: PathBuf,
    pub state: PathBuf,
    pub backup: PathBuf,
    pub web: PathBuf,
}

impl Default for Layout {
    fn default() -> Self {
        system::layout()
    }
}

impl Layout {
    fn secret(&self, name: &str) -> PathBuf {
        self.config.join("secrets").join(name)
    }

    fn settings(&self) -> PathBuf {
        self.config.join("setup.toml")
    }

    pub fn is_set_up(&self) -> bool {
        self.settings().exists()
    }

    fn read_settings(&self) -> Result<Settings> {
        let path = self.settings();
        let text = std::fs::read_to_string(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                "this server is not set up yet; run midas-setup install --config <file>".to_owned()
            }
            _ => format!("{} cannot be read: {error}", path.display()),
        })?;
        Settings::parse(&text)
    }

    fn own_root(&self) -> Result<Option<Vec<u8>>> {
        match std::fs::read(self.config.join("tls-ca.pem")) {
            Ok(pem) => Ok(Some(pem)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("tls-ca.pem cannot be read: {error}")),
        }
    }

    fn url(&self, account: &str, secret: &str, port: u16) -> Result<Zeroizing<String>> {
        let password = Zeroizing::new(
            std::fs::read_to_string(self.secret(secret))
                .map_err(|error| format!("{secret} cannot be read: {error}"))?,
        );
        Ok(Zeroizing::new(format!(
            "postgres://midas_{account}:{}@127.0.0.1:{port}/midas",
            password.trim()
        )))
    }

    /// The server's whole configuration, as environment variables for its unit.
    pub fn environment(&self, settings: &Settings, database: &str) -> Vec<(&'static str, String)> {
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        let secret = |name: &str| path(self.secret(name));
        let mut lines = vec![
            (
                "MIDAS_BIND",
                SocketAddr::new(settings.listen, settings.web_port).to_string(),
            ),
            (
                "MIDAS_AGENT_BIND",
                SocketAddr::new(settings.listen, settings.agent_port).to_string(),
            ),
            ("MIDAS_AGENT_CA", path(self.config.join("agent-ca.pem"))),
            ("MIDAS_AGENT_CA_KEY", secret("agent-ca.key")),
            ("MIDAS_AUTH_ORIGIN", settings.origin()),
            ("MIDAS_AUTH_KEY_FILE", secret("auth.key")),
            ("MIDAS_DATABASE_URL", database.to_owned()),
            ("MIDAS_DATABASE_LOCAL_PLAINTEXT", "1".into()),
            ("MIDAS_PACKAGE_DIR", path(self.state.join("packages"))),
            ("MIDAS_RECORDING_DIR", path(self.state.join("recordings"))),
            ("MIDAS_WEB_DIR", path(self.web.clone())),
        ];
        // Whoever has no agent does not know a private root either.
        if settings
            .certificate
            .as_ref()
            .is_none_or(|own| own.ca.is_none())
        {
            lines.extend([
                (
                    "MIDAS_QUICK_AGENTS",
                    format!("{}:{}", settings.agent_host, settings.agent_port),
                ),
                (
                    "MIDAS_QUICK_PROGRAM",
                    path(self.state.join("quick").join("midas-quick.exe")),
                ),
            ]);
        }
        if let Some(acme) = &settings.acme {
            lines.extend([
                ("MIDAS_ACME_DOMAINS", settings.hosts().join(",")),
                ("MIDAS_ACME_CACHE", path(self.state.join("acme"))),
                ("MIDAS_ACME_CONTACT", acme.contact.clone()),
                ("MIDAS_ACME_ACCEPT_TERMS", "true".into()),
            ]);
            if acme.production {
                lines.push(("MIDAS_ACME_PRODUCTION", "true".into()));
            }
        } else {
            lines.extend([
                ("MIDAS_TLS_CERT", path(self.config.join("tls.pem"))),
                ("MIDAS_TLS_KEY", secret("tls.key")),
            ]);
        }
        if let Some(relay) = &settings.relay {
            lines.extend([
                ("MIDAS_TURN_URLS", relay::urls(relay)),
                ("MIDAS_TURN_SECRET_FILE", secret("turn.secret")),
            ]);
        }
        lines.push(("MIDAS_AUDIT_KEY_FILE", secret("audit.key")));
        let audit = &settings.audit;
        if let Some(folder) = &audit.folder {
            lines.push(("MIDAS_AUDIT_FOLDER", path(folder.clone())));
        }
        if let Some(url) = &audit.url {
            lines.push(("MIDAS_AUDIT_URL", url.clone()));
        }
        if audit.token_file.is_some() {
            lines.push(("MIDAS_AUDIT_TOKEN_FILE", secret("audit.token")));
        }
        if audit.ca.is_some() {
            lines.push(("MIDAS_AUDIT_CA", path(self.config.join("audit-ca.pem"))));
        }
        if let Some(mail) = &audit.mail {
            lines.push(("MIDAS_AUDIT_MAIL", mail.clone()));
        }
        if let Some(minutes) = audit.every_minutes {
            lines.push(("MIDAS_AUDIT_MINUTES", minutes.to_string()));
        }
        if let Some(backup) = &settings.backup {
            lines.push((
                "MIDAS_REVOCATION_DIR",
                path(backup.folder.join(backup::REVOKED)),
            ));
        }
        if let Some(mail) = &settings.mail {
            lines.extend([
                ("MIDAS_SMTP_HOST", mail.host.clone()),
                ("MIDAS_SMTP_PORT", mail.port.to_string()),
                (
                    "MIDAS_SMTP_SECURITY",
                    format!("{:?}", mail.security).to_lowercase(),
                ),
                ("MIDAS_SMTP_FROM", mail.from.clone()),
            ]);
            if let Some(user) = &mail.user {
                lines.extend([
                    ("MIDAS_SMTP_USER", user.clone()),
                    ("MIDAS_SMTP_PASSWORD_FILE", secret("smtp.password")),
                ]);
            }
        }
        lines
    }

    fn cluster(&self, settings: &Settings) -> Cluster<'_> {
        Cluster {
            layout: self,
            port: settings.database.port,
        }
    }

    fn write_environment(&self, settings: &Settings) -> Result<()> {
        let url = self.url("server", "database.password", settings.database.port)?;
        let text = Zeroizing::new(settings::render(&self.environment(settings, &url))?);
        files::write(
            &self.config.join("server.env"),
            text.as_bytes(),
            system::ENVIRONMENT,
        )
    }

    /// First setup, or the same machine again after a change of its settings or a failure.
    pub async fn install(&self, config: &Path) -> Result<()> {
        system::supported()?;
        let text = std::fs::read_to_string(config)
            .map_err(|error| format!("{} cannot be read: {error}", config.display()))?;
        let settings = Settings::parse(&text)?;
        if let Ok(before) = self.read_settings()
            && before.web_host != settings.web_host
        {
            return Err(format!(
                "web_host stays {}: every passkey is bound to it",
                before.web_host
            ));
        }
        backup::place_ready(&settings)?;
        self.create_folders()?;
        if let Some(own) = &settings.certificate {
            step("Checking the certificate");
            self.take_certificate(&settings, &own.cert, &own.key, own.ca.as_deref())?;
        }
        step("Creating the keys");
        self.create_secrets(&settings)?;
        step("Preparing the database");
        self.prepare_database(&settings)?;
        files::write(&self.settings(), text.as_bytes(), Access::Administrators)?;
        self.bring_up(true).await
    }

    fn create_folders(&self) -> Result<()> {
        for (folder, access) in [
            (self.config.clone(), Access::Shared),
            (self.config.join("secrets"), Access::Shared),
            (self.state.clone(), Access::Service),
            (self.state.join("packages"), Access::Service),
            (self.state.join("recordings"), Access::Service),
            (self.state.join("quick"), Access::Service),
            (self.state.join("acme"), Access::Service),
            (self.state.join("logs"), Access::Service),
            (self.backup.clone(), Access::Administrators),
        ] {
            files::directory(&folder, access)?;
        }
        Ok(())
    }

    fn prepare_database(&self, settings: &Settings) -> Result<()> {
        let cluster = self.cluster(settings);
        cluster.start()?;
        let verifier = |name: &str| -> Result<String> {
            let password = Zeroizing::new(
                std::fs::read_to_string(self.secret(name)).map_err(|error| error.to_string())?,
            );
            Ok(postgres::verifier(password.trim(), &random::<16>()?))
        };
        cluster.prepare(
            &verifier("migrate.password")?,
            &verifier("database.password")?,
        )
    }

    /// Brings the database to this version and starts the service; also what the packages run.
    pub async fn upgrade(&self) -> Result<()> {
        system::supported()?;
        self.bring_up(false).await
    }

    async fn bring_up(&self, new: bool) -> Result<()> {
        let result = async {
            let settings = self.read_settings()?;
            self.update_database(&settings).await?;
            self.start_up(&settings, new).await
        }
        .await;
        if result.is_err() {
            system::stand_down();
        }
        result
    }

    async fn update_database(&self, settings: &Settings) -> Result<()> {
        let url = self.url("migrate", "migrate.password", settings.database.port)?;
        system::stop(system::SERVER)?;
        self.cluster(settings).start()?;
        let status = database::migration_status(&url, true)
            .await
            .map_err(|error| format!("the database cannot be reached: {error}"))?;
        if status.newer {
            return Err(
                "the database belongs to a newer version of MIDAS; install that version again, \
                 or restore a backup made by this one"
                    .into(),
            );
        }
        if status.pending > 0 {
            if status.applied > 0 {
                step("Backing up the database");
                self.back_up(settings)?;
            }
            step("Updating the database");
            database::migrate(&url, true).await.map_err(|error| {
                format!(
                    "the database could not be updated and is unchanged: {error}\n\
                     The service stays stopped. Install the previous version of the package to go \
                     back, or run midas-setup upgrade once the cause is gone."
                )
            })?;
        }
        Ok(())
    }

    /// Everything after the database: the relay, the rights, the backups and the service.
    async fn start_up(&self, settings: &Settings, new: bool) -> Result<()> {
        if let Some(relay) = &settings.relay
            && (new || system::BRINGS_THE_RELAY)
        {
            step("Setting up the relay");
            self.configure_relay(relay)?;
        }
        if new {
            system::open_ports(settings)?;
        }
        // A later version may need keys the first one did not have.
        self.create_secrets(settings)?;
        self.write_environment(settings)?;
        self.arrange_backups(settings, new)?;
        let notes = settings
            .backup
            .as_ref()
            .map(|backup| backup.folder.join(backup::REVOKED));
        let folders: Vec<_> = settings.audit.folder.iter().chain(&notes).collect();
        system::allow_folders(&folders)?;
        step("Starting the server");
        system::enable(system::SERVER)?;
        system::restart(system::SERVER)?;
        self.wait(settings).await
    }

    async fn wait(&self, settings: &Settings) -> Result<()> {
        // Let's Encrypt may take a while for the very first certificate.
        let patience = if settings.acme.is_some() { 120 } else { 30 };
        let mut last = String::new();
        for _ in 0..patience {
            tokio::time::sleep(Duration::from_secs(1)).await;
            match self.serves(settings).await {
                Ok(()) => return Ok(()),
                Err(error) => last = error,
            }
        }
        if settings.acme.is_some() && system::is_active(system::SERVER) {
            println!(
                "The server runs, but it has no trusted certificate yet: {last}\n\
                 Check that {} lead to this machine on port 443. Certificates of the test issuer \
                 (acme.production = false) are never trusted.",
                settings.hosts().join(" and ")
            );
            return Ok(());
        }
        Err(format!(
            "the server did not start: {last}\nIts log: {}",
            system::LOG
        ))
    }

    async fn serves(&self, settings: &Settings) -> Result<()> {
        let roots = certificate::roots(self.own_root()?.as_deref())?;
        let address = settings.local(settings.web_port);
        let health =
            probe::page(address, &settings.web_host, roots.clone(), "/health/live").await?;
        if health != r#"{"status":"ok"}"# {
            return Err("something else answers in place of MIDAS".into());
        }
        probe::page(address, &settings.web_host, roots, "/")
            .await
            .map(|_| ())
    }

    fn take_certificate(
        &self,
        settings: &Settings,
        cert: &Path,
        key: &Path,
        ca: Option<&Path>,
    ) -> Result<()> {
        let read = |path: &Path| {
            std::fs::read(path)
                .map(Zeroizing::new)
                .map_err(|error| format!("{} cannot be read: {error}", path.display()))
        };
        let (chain, private) = (read(cert)?, read(key)?);
        let own = ca.map(read).transpose()?;
        let roots = certificate::roots(own.as_ref().map(|pem| pem.as_slice()))?;
        if let Some(warning) =
            certificate::inspect(&chain, &private, roots, &settings.hosts(), now())?
        {
            println!("Warning: {warning}");
        }
        files::write(&self.secret("tls.key"), &private, Access::Service)?;
        files::write(&self.config.join("tls.pem"), &chain, Access::Everyone)?;
        let root = self.config.join("tls-ca.pem");
        match own {
            Some(pem) => files::write(&root, &pem, Access::Everyone),
            None => match std::fs::remove_file(&root) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("{}: {error}", root.display()))
                }
                _ => Ok(()),
            },
        }
    }

    /// Replaces the server's own certificate, for example after its renewal.
    pub async fn certificate(&self, cert: &Path, key: &Path, ca: Option<&Path>) -> Result<()> {
        system::supported()?;
        let settings = self.read_settings()?;
        if settings.acme.is_some() {
            return Err("this server gets its certificate from Let's Encrypt by itself".into());
        }
        self.take_certificate(&settings, cert, key, ca)?;
        system::restart(system::SERVER)?;
        self.wait(&settings).await
    }

    fn create_secrets(&self, settings: &Settings) -> Result<()> {
        let (key, certificate) = (
            self.secret("agent-ca.key"),
            self.config.join("agent-ca.pem"),
        );
        match (key.exists(), certificate.exists()) {
            (true, true) => {}
            (false, false) => {
                let (pem, private) = agent_authority()?;
                files::write(&certificate, pem.as_bytes(), Access::Everyone)?;
                files::write(&key, private.as_bytes(), Access::Service)?;
            }
            // A new one would lock out every agent that trusts the old one.
            _ => {
                return Err(format!(
                    "{} and {} belong together, but one is missing; restore it from a backup",
                    key.display(),
                    certificate.display()
                ));
            }
        }
        let missing = |name: &str| !self.secret(name).exists();
        for name in ["auth.key", "audit.key"] {
            if missing(name) {
                let key = Zeroizing::new(random::<32>()?);
                files::write(&self.secret(name), &*key, Access::Service)?;
            }
        }
        for (name, access) in [
            ("database.password", Access::Administrators),
            ("migrate.password", Access::Administrators),
            ("turn.secret", Access::Service),
        ] {
            if missing(name) {
                let secret = Zeroizing::new(hex::encode(random::<32>()?));
                files::write(&self.secret(name), secret.as_bytes(), access)?;
            }
        }
        // The administrator may remove the originals once we have our own copies.
        let given = settings
            .mail
            .as_ref()
            .and_then(|mail| mail.password_file.as_ref());
        for (file, copy, access) in [
            (given, self.secret("smtp.password"), Access::Service),
            (
                settings.audit.token_file.as_ref(),
                self.secret("audit.token"),
                Access::Service,
            ),
            (
                settings.audit.ca.as_ref(),
                self.config.join("audit-ca.pem"),
                Access::Everyone,
            ),
        ] {
            let Some(file) = file else { continue };
            match std::fs::read(file).map(Zeroizing::new) {
                Ok(content) => files::write(&copy, &content, access)?,
                Err(error) if !copy.exists() => {
                    return Err(format!("{} cannot be read: {error}", file.display()));
                }
                Err(_) => {}
            }
        }
        Ok(())
    }

    fn configure_relay(&self, relay: &settings::Relay) -> Result<()> {
        let secret = Zeroizing::new(
            std::fs::read_to_string(self.secret("turn.secret"))
                .map_err(|error| error.to_string())?,
        );
        let text = Zeroizing::new(relay::configuration(relay, secret.trim())?);
        system::configure_relay(&text)
    }

    fn back_up(&self, settings: &Settings) -> Result<()> {
        let name = format!("midas-{:010}.dump", now().as_secs());
        self.cluster(settings).dump(&self.backup.join(name))?;
        let mut kept: Vec<_> = std::fs::read_dir(&self.backup)
            .map_err(|error| error.to_string())?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(ours)
            })
            .collect();
        kept.sort();
        for old in kept.iter().rev().skip(KEPT_BACKUPS) {
            std::fs::remove_file(old).map_err(|error| format!("{}: {error}", old.display()))?;
        }
        Ok(())
    }

    /// Reports every part of the installation; `Ok(false)` when one of them does not work.
    pub async fn check(&self, mail_to: Option<&str>) -> Result<bool> {
        system::supported()?;
        let settings = self.read_settings()?;
        let mut good = true;
        let mut report = |name: &str, result: Result<()>| match result {
            Ok(()) => println!("ok      {name}"),
            Err(error) => {
                good = false;
                println!("FAILED  {name}: {error}");
            }
        };
        let status = match self.url("migrate", "migrate.password", settings.database.port) {
            Ok(url) => database::migration_status(&url, true)
                .await
                .map_err(|error| error.to_string()),
            Err(error) => Err(error),
        };
        report(
            "database",
            status.and_then(|status| {
                if status.pending > 0 || status.newer {
                    Err("it does not match this version; run midas-setup upgrade".into())
                } else {
                    Ok(())
                }
            }),
        );
        report("web panel", self.serves(&settings).await);
        let roots = certificate::roots(self.own_root()?.as_deref())?;
        report(
            "agents' listener",
            probe::device_listener(
                settings.local(settings.agent_port),
                &settings.agent_host,
                roots,
            )
            .await,
        );
        for host in settings.hosts() {
            let found = tokio::net::lookup_host((host, 0)).await;
            report(
                &format!("name {host}"),
                found
                    .ok()
                    .and_then(|mut addresses| addresses.next())
                    .map(|_| ())
                    .ok_or_else(|| "the DNS does not know it".into()),
            );
        }
        if settings.relay.is_some() {
            report(
                "relay",
                relay::probe((std::net::Ipv4Addr::LOCALHOST, 3478).into()).await,
            );
        }
        match &settings.mail {
            Some(mail) => {
                let credentials = match &mail.user {
                    Some(user) => Some((
                        user.clone(),
                        Zeroizing::new(
                            std::fs::read_to_string(self.secret("smtp.password"))
                                .map_err(|error| format!("smtp.password: {error}"))?
                                .trim_end()
                                .to_owned(),
                        ),
                    )),
                    None => None,
                };
                let mailer = Mailer::smtp(&SmtpSettings {
                    host: mail.host.clone(),
                    port: mail.port,
                    security: mail.security,
                    credentials,
                    from: mail.from.clone(),
                })?;
                report("mail", mailer.test(mail_to).await);
            }
            None => println!("-       mail: not set up; alert e-mails stay queued"),
        }
        match &settings.backup {
            Some(place) => {
                let newest = backup::connected(place)
                    .and_then(|()| backup::age_of_newest(&place.folder, &settings.web_host));
                report(
                    "backup",
                    newest.and_then(|age| match age {
                        Some(age) if age <= backup::OVERDUE => Ok(()),
                        Some(age) => Err(format!(
                            "the newest one is {} hours old",
                            age.as_secs() / 3600
                        )),
                        None => Err("there is none yet; midas-setup backup run makes one".into()),
                    }),
                );
                report("notes of revocations", self.owed_notes(&settings).await);
            }
            None => println!(
                "-       backup: not set up; whatever happens to this machine happens to all of it"
            ),
        }
        match self.audit_copies(&settings).await {
            Ok(copies) if copies.is_empty() => println!(
                "-       audit checkpoints: kept only here; without a copy elsewhere a shortened \
                 log could go unnoticed"
            ),
            Ok(copies) => {
                for copy in copies {
                    let owed = (copy.waiting > 0).then(|| {
                        let why = copy.error.unwrap_or_else(|| "waiting".into());
                        format!("{} not delivered ({why})", copy.waiting)
                    });
                    report(
                        &format!("audit checkpoints ({})", copy.sink),
                        owed.map_or(Ok(()), Err),
                    );
                }
            }
            Err(error) => report("audit checkpoints", Err(error)),
        }
        Ok(good)
    }

    async fn owed_notes(&self, settings: &Settings) -> Result<()> {
        let url = self.url("server", "database.password", settings.database.port)?;
        let database = database::Database::connect(&url, true, 1)
            .await
            .map_err(|error| error.to_string())?;
        let state = backup::state(&database).await;
        database.close().await;
        match state.map_err(|error| error.to_string())? {
            Some(state) => match state.notes_error {
                Some(why) => Err(format!("{} cannot be written ({why})", state.notes_owed)),
                None => Ok(()),
            },
            None => Err("the server does not know of the backups; run midas-setup upgrade".into()),
        }
    }

    async fn audit_copies(&self, settings: &Settings) -> Result<Vec<crate::checkpoints::Copy>> {
        let url = self.url("server", "database.password", settings.database.port)?;
        let database = database::Database::connect(&url, true, 1)
            .await
            .map_err(|error| error.to_string())?;
        let copies = crate::checkpoints::copies(&database)
            .await
            .map_err(|error| error.to_string());
        database.close().await;
        copies
    }

    /// The key an auditor compares the checkpoints with.
    pub fn audit_key(&self) -> Result<String> {
        let seed = crate::config::authentication_key(&self.secret("audit.key"))
            .map_err(|error| format!("audit.key cannot be read: {error}"))?;
        Ok(crate::checkpoints::Signer::new(&seed)?.public_key())
    }

    /// Database address and origin of an installed server, for the first administrator's link.
    pub fn link_target(&self) -> Result<(Zeroizing<String>, String)> {
        let settings = self.read_settings()?;
        Ok((
            self.url("server", "database.password", settings.database.port)?,
            settings.origin(),
        ))
    }
}

/// Only files this tool named itself are ever removed.
fn ours(name: &str) -> bool {
    name.strip_prefix("midas-")
        .and_then(|rest| rest.strip_suffix(".dump"))
        .is_some_and(|time| time.len() == 10 && time.bytes().all(|b| b.is_ascii_digit()))
}

fn agent_authority() -> Result<(String, Zeroizing<String>)> {
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose};
    let failed = |error: rcgen::Error| error.to_string();
    let key = KeyPair::generate().map_err(failed)?;
    let mut params = CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "MIDAS agent CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::days(1);
    params.not_after = now + time::Duration::days(20 * 365);
    let certificate = params.self_signed(&key).map_err(failed)?;
    Ok((certificate.pem(), Zeroizing::new(key.serialize_pem())))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn step(text: &str) {
    println!("{text} …");
}

/// Runs a system tool; its input may carry secrets, so only its own words get into the error.
fn run(program: &str, arguments: &[&str], input: Option<&str>) -> Result<String> {
    let mut command = Command::new(program);
    command.args(arguments);
    start_tool(command, input)
}

fn start_tool(mut command: Command, input: Option<&str>) -> Result<String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let failed = |error: std::io::Error| format!("{program} cannot be run: {error}");
    let mut child = command
        .current_dir(ANYWHERE)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        // A tool that stops early explains itself on its own.
        let _ = pipe.write_all(input.as_bytes());
    }
    let output = child.wait_with_output().map_err(failed)?;
    if !output.status.success() {
        // Windows tools explain themselves on either stream.
        let words = [&output.stderr, &output.stdout].map(|text| String::from_utf8_lossy(text));
        return Err(format!(
            "{program} failed: {} {}",
            words[0].trim(),
            words[1].trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
