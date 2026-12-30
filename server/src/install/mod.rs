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

pub mod certificate;
pub mod files;
pub mod postgres;
pub mod probe;
pub mod relay;
pub mod settings;
#[cfg(test)]
mod tests;

use postgres::Cluster;
use settings::Settings;

type Result<T> = std::result::Result<T, String>;

const UNIT: &str = "midas-server.service";
const ROOT: &str = "root:root";
const SHARED: &str = "root:midas";
const SERVICE: &str = "midas:midas";
const RELAY_CONFIG: &str = "/etc/eturnal.yml";
const KEPT_BACKUPS: usize = 3;

/// Where the packages put things and this tool keeps them.
pub struct Layout {
    pub config: PathBuf,
    pub state: PathBuf,
    pub backup: PathBuf,
    pub web: PathBuf,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            config: "/etc/midas".into(),
            state: "/var/lib/midas".into(),
            backup: "/var/backups/midas".into(),
            web: "/usr/share/midas/web".into(),
        }
    }
}

impl Layout {
    fn secret(&self, name: &str) -> PathBuf {
        self.config.join("secrets").join(name)
    }

    fn settings(&self) -> PathBuf {
        self.config.join("setup.toml")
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
            ("MIDAS_WEB_DIR", path(self.web.clone())),
        ];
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

    fn write_environment(&self, settings: &Settings) -> Result<()> {
        let url = self.url("server", "database.password", settings.database.port)?;
        let text = Zeroizing::new(settings::render(&self.environment(settings, &url))?);
        files::write(
            &self.config.join("server.env"),
            text.as_bytes(),
            0o600,
            ROOT,
        )
    }

    /// First setup, or the same machine again after a change of its settings or a failure.
    pub async fn install(&self, config: &Path) -> Result<()> {
        supported()?;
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
        files::directory(&self.config, 0o750, SHARED)?;
        files::directory(&self.config.join("secrets"), 0o750, SHARED)?;
        files::directory(&self.state, 0o700, SERVICE)?;
        files::directory(&self.state.join("packages"), 0o700, SERVICE)?;
        files::directory(&self.state.join("acme"), 0o700, SERVICE)?;
        files::directory(&self.backup, 0o700, ROOT)?;

        if let Some(own) = &settings.certificate {
            step("Checking the certificate");
            self.take_certificate(&settings, &own.cert, &own.key, own.ca.as_deref())?;
        }
        step("Creating the keys");
        self.create_secrets(&settings)?;
        step("Preparing the database");
        let cluster = Cluster {
            port: settings.database.port,
        };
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
        )?;
        files::write(&self.settings(), text.as_bytes(), 0o600, ROOT)?;
        if let Some(relay) = &settings.relay {
            step("Configuring the relay");
            self.configure_relay(relay)?;
        }
        self.upgrade().await
    }

    /// Brings the database to this version and starts the service; also what the packages run.
    pub async fn upgrade(&self) -> Result<()> {
        supported()?;
        let settings = self.read_settings()?;
        let url = self.url("migrate", "migrate.password", settings.database.port)?;
        run("systemctl", &["stop", UNIT], None)?;
        // An upgrade of the whole system may be restarting the database right now.
        let mut status = database::migration_status(&url, true).await;
        for _ in 0..30 {
            if status.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            status = database::migration_status(&url, true).await;
        }
        let status = status.map_err(|error| {
            format!(
                "the database cannot be reached: {error}\n\
                 The service stays stopped; start the database, then run midas-setup upgrade."
            )
        })?;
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
                self.back_up(&settings)?;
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
        self.write_environment(&settings)?;
        step("Starting the server");
        run("systemctl", &["enable", UNIT], None)?;
        run("systemctl", &["restart", UNIT], None)?;
        self.wait(&settings).await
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
        if settings.acme.is_some() && run("systemctl", &["is-active", UNIT], None).is_ok() {
            println!(
                "The server runs, but it has no trusted certificate yet: {last}\n\
                 Check that {} lead to this machine on port 443. Certificates of the test issuer \
                 (acme.production = false) are never trusted.",
                settings.hosts().join(" and ")
            );
            return Ok(());
        }
        Err(format!(
            "the server did not start: {last}\nSee journalctl -u {UNIT}"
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
        files::write(&self.secret("tls.key"), &private, 0o400, SERVICE)?;
        files::write(&self.config.join("tls.pem"), &chain, 0o644, ROOT)?;
        let root = self.config.join("tls-ca.pem");
        match own {
            Some(pem) => files::write(&root, &pem, 0o644, ROOT),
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
        supported()?;
        let settings = self.read_settings()?;
        if settings.acme.is_some() {
            return Err("this server gets its certificate from Let's Encrypt by itself".into());
        }
        self.take_certificate(&settings, cert, key, ca)?;
        run("systemctl", &["restart", UNIT], None)?;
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
                files::write(&certificate, pem.as_bytes(), 0o644, ROOT)?;
                files::write(&key, private.as_bytes(), 0o400, SERVICE)?;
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
        if missing("auth.key") {
            let key = Zeroizing::new(random::<32>()?);
            files::write(&self.secret("auth.key"), &*key, 0o400, SERVICE)?;
        }
        for (name, owner, mode) in [
            ("database.password", ROOT, 0o600),
            ("migrate.password", ROOT, 0o600),
            ("turn.secret", SERVICE, 0o400),
        ] {
            if missing(name) {
                let secret = Zeroizing::new(hex::encode(random::<32>()?));
                files::write(&self.secret(name), secret.as_bytes(), mode, owner)?;
            }
        }
        if let Some(file) = settings
            .mail
            .as_ref()
            .and_then(|m| m.password_file.as_ref())
        {
            match std::fs::read(file).map(Zeroizing::new) {
                Ok(password) => {
                    files::write(&self.secret("smtp.password"), &password, 0o400, SERVICE)?;
                }
                Err(error) if missing("smtp.password") => {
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
        let path = Path::new(RELAY_CONFIG);
        let kept = Path::new("/etc/eturnal.yml.before-midas");
        if let Ok(before) = std::fs::read(path)
            && !before.starts_with(relay::MARK.as_bytes())
            && !kept.exists()
        {
            files::write(kept, &before, 0o600, ROOT)?;
        }
        files::write(path, text.as_bytes(), 0o640, "root:eturnal")?;
        run("systemctl", &["enable", "eturnal.service"], None)?;
        run("systemctl", &["restart", "eturnal.service"], None)?;
        Ok(())
    }

    fn back_up(&self, settings: &Settings) -> Result<()> {
        let name = format!("midas-{:010}.dump", now().as_secs());
        let cluster = Cluster {
            port: settings.database.port,
        };
        cluster.dump(&self.backup.join(name))?;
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
        supported()?;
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
        Ok(good)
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

fn supported() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        match std::fs::metadata("/proc/self") {
            Ok(process) if process.uid() == 0 => Ok(()),
            _ => Err("run this as root".into()),
        }
    }
    #[cfg(not(target_os = "linux"))]
    Err("this command sets up a Linux server".into())
}

/// Runs a system tool; its input may carry secrets, so only its own words get into the error.
fn run(program: &str, arguments: &[&str], input: Option<&str>) -> Result<String> {
    let failed = |error: std::io::Error| format!("{program} cannot be run: {error}");
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(if cfg!(windows) { "." } else { "/" })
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
        return Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
