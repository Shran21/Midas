use clap::Parser;
use std::{net::SocketAddr, path::PathBuf};

#[derive(Parser)]
#[command(version, about = "MIDAS server")]
pub struct Arguments {
    #[arg(long, env = "MIDAS_BIND", default_value = "127.0.0.1:7443")]
    pub bind: SocketAddr,
    #[arg(
        long,
        env = "MIDAS_TLS_CERT",
        requires = "tls_key",
        conflicts_with = "acme_domain"
    )]
    pub tls_cert: Option<PathBuf>,
    #[arg(long, env = "MIDAS_TLS_KEY", requires = "tls_cert")]
    pub tls_key: Option<PathBuf>,
    #[arg(long, env = "MIDAS_ACME_DOMAINS", value_delimiter = ',', requires_all = ["acme_cache", "acme_contact", "acme_accept_terms"])]
    pub acme_domain: Vec<String>,
    #[arg(long, env = "MIDAS_ACME_CACHE", requires = "acme_domain")]
    pub acme_cache: Option<PathBuf>,
    #[arg(long, env = "MIDAS_ACME_CONTACT", requires = "acme_domain")]
    pub acme_contact: Option<String>,
    #[arg(long, env = "MIDAS_ACME_ACCEPT_TERMS", requires = "acme_domain")]
    pub acme_accept_terms: bool,
    #[arg(long, env = "MIDAS_ACME_PRODUCTION", requires = "acme_domain")]
    pub acme_production: bool,
    #[arg(long, env = "MIDAS_AGENT_BIND", requires = "agent_ca")]
    pub agent_bind: Option<SocketAddr>,
    #[arg(long, env = "MIDAS_AGENT_CA", requires = "agent_bind")]
    pub agent_ca: Option<PathBuf>,
    #[arg(long, env = "MIDAS_AGENT_CRL", requires = "agent_ca")]
    pub agent_crl: Option<PathBuf>,
    /// Private key of the agent CA; enables device enrollment and certificate issuance.
    #[arg(long, env = "MIDAS_AGENT_CA_KEY", requires = "agent_ca")]
    pub agent_ca_key: Option<PathBuf>,
    #[arg(long, env = "MIDAS_AUTH_ORIGIN", requires = "auth_key_file")]
    pub auth_origin: Option<webauthn_rs::prelude::Url>,
    #[arg(long, env = "MIDAS_AUTH_KEY_FILE", requires = "auth_origin")]
    pub auth_key_file: Option<PathBuf>,
    #[arg(long, env = "MIDAS_SESSION_SECONDS", default_value_t = 43_200)]
    pub session_seconds: u64,
    #[arg(long, env = "MIDAS_SESSION_IDLE_SECONDS", default_value_t = 1_800)]
    pub session_idle_seconds: u64,
    #[arg(long, env = "MIDAS_SESSION_SOCKET_CAPACITY", default_value_t = 128)]
    pub session_socket_capacity: usize,
    /// Relay for alert e-mail; without it notifications stay queued.
    #[arg(long, env = "MIDAS_SMTP_HOST", requires = "smtp_from")]
    pub smtp_host: Option<String>,
    #[arg(long, env = "MIDAS_SMTP_PORT", default_value_t = 587)]
    pub smtp_port: u16,
    /// `starttls`, `tls`, or `none` for a relay on this machine only.
    #[arg(long, env = "MIDAS_SMTP_SECURITY", default_value = "starttls", value_parser = ["starttls", "tls", "none"])]
    pub smtp_security: String,
    #[arg(long, env = "MIDAS_SMTP_USER", requires = "smtp_password_file")]
    pub smtp_user: Option<String>,
    #[arg(long, env = "MIDAS_SMTP_PASSWORD_FILE", requires = "smtp_user")]
    pub smtp_password_file: Option<PathBuf>,
    #[arg(long, env = "MIDAS_SMTP_FROM", requires = "smtp_host")]
    pub smtp_from: Option<String>,
    /// TURN relay URLs for remote support, comma separated: for example
    /// `turn:relay.example.com:3478?transport=udp,turns:relay.example.com:443?transport=tcp`.
    #[arg(
        long = "turn-url",
        env = "MIDAS_TURN_URLS",
        value_delimiter = ',',
        requires = "turn_secret_file"
    )]
    pub turn_urls: Vec<String>,
    /// The relay's shared secret, for short-lived credentials.
    #[arg(long, env = "MIDAS_TURN_SECRET_FILE")]
    pub turn_secret_file: Option<PathBuf>,
    #[arg(long, env = "MIDAS_TURN_CREDENTIAL_SECONDS", default_value_t = 300)]
    pub turn_credential_seconds: u64,
    /// Signs the audit checkpoints; without it none are made.
    #[arg(long, env = "MIDAS_AUDIT_KEY_FILE")]
    pub audit_key_file: Option<PathBuf>,
    /// Folder for write-once copies of the checkpoints, on storage somebody else controls.
    #[arg(long, env = "MIDAS_AUDIT_FOLDER", requires = "audit_key_file")]
    pub audit_folder: Option<PathBuf>,
    /// HTTPS receiver of the checkpoints.
    #[arg(long, env = "MIDAS_AUDIT_URL", requires = "audit_key_file")]
    pub audit_url: Option<webauthn_rs::prelude::Url>,
    #[arg(long, env = "MIDAS_AUDIT_TOKEN_FILE", requires = "audit_url")]
    pub audit_token_file: Option<PathBuf>,
    /// The receiver's root, when it is not a public one.
    #[arg(long, env = "MIDAS_AUDIT_CA", requires = "audit_url")]
    pub audit_ca: Option<PathBuf>,
    /// Mailbox that collects the checkpoints.
    #[arg(long, env = "MIDAS_AUDIT_MAIL", requires_all = ["audit_key_file", "smtp_host"])]
    pub audit_mail: Option<String>,
    #[arg(long, env = "MIDAS_AUDIT_MINUTES", default_value_t = 60, value_parser = clap::value_parser!(u16).range(5..=1440))]
    pub audit_minutes: u16,
    /// Directory of the built web panel; without it only the API is served.
    #[arg(long, env = "MIDAS_WEB_DIR")]
    pub web_dir: Option<PathBuf>,
    /// Folder beside the backups for notes of revoked credentials.
    #[arg(long, env = "MIDAS_REVOCATION_DIR")]
    pub revocation_dir: Option<PathBuf>,
    /// Existing private directory for uploaded installers; without it there is no package library.
    #[arg(long, env = "MIDAS_PACKAGE_DIR")]
    pub package_dir: Option<PathBuf>,
    /// Existing private directory for recordings of sessions; without it none can be made.
    #[arg(long, env = "MIDAS_RECORDING_DIR")]
    pub recording_dir: Option<PathBuf>,
    /// All recordings of one customer together, in MiB.
    #[arg(long, env = "MIDAS_RECORDING_TOTAL_MIB", default_value_t = 102_400, value_parser = clap::value_parser!(u64).range(1..=10_485_760))]
    pub recording_total_mib: u64,
    /// Where agents reach this server, as `host:port` with a certificate every computer trusts;
    /// it lets people without an agent ask for support.
    #[arg(long, env = "MIDAS_QUICK_AGENTS")]
    pub quick_agents: Option<String>,
    /// The signed program for them, offered for download once it is there.
    #[arg(long, env = "MIDAS_QUICK_PROGRAM", requires = "quick_agents")]
    pub quick_program: Option<PathBuf>,
    /// The largest installer, and all installers of one customer, in MiB.
    #[arg(long, env = "MIDAS_PACKAGE_MAX_MIB", default_value_t = 2048, value_parser = clap::value_parser!(u64).range(1..=102_400))]
    pub package_max_mib: u64,
    #[arg(long, env = "MIDAS_PACKAGE_TOTAL_MIB", default_value_t = 20_480, value_parser = clap::value_parser!(u64).range(1..=10_485_760))]
    pub package_total_mib: u64,
}

/// The database settings, which the command line does not take.
pub struct DatabaseSettings {
    pub url: zeroize::Zeroizing<String>,
    pub local_plaintext: bool,
    pub connections: u32,
}

impl Arguments {
    /// Takes the same names the environment has, for a process that cannot be given one.
    pub fn from_settings(
        lines: Vec<(String, String)>,
    ) -> Result<(Self, Option<DatabaseSettings>), String> {
        use clap::{ArgAction, CommandFactory};
        let command = Self::command();
        let mut words = vec![std::ffi::OsString::from("midas-server")];
        let (mut url, mut local_plaintext, mut connections) = (None, false, 8);
        for (name, value) in lines {
            match name.as_str() {
                "MIDAS_DATABASE_URL" => url = Some(zeroize::Zeroizing::new(value)),
                "MIDAS_DATABASE_LOCAL_PLAINTEXT" => local_plaintext = value == "1",
                "MIDAS_DATABASE_POOL_SIZE" => {
                    connections = value.parse().map_err(|_| "invalid database pool size")?;
                }
                _ => {
                    let argument = command
                        .get_arguments()
                        .find(|argument| argument.get_env().is_some_and(|env| *env == *name))
                        .ok_or_else(|| format!("unknown setting {name}"))?;
                    let long = argument.get_long().unwrap_or_default();
                    if matches!(argument.get_action(), ArgAction::SetTrue) {
                        if value == "true" {
                            words.push(format!("--{long}").into());
                        }
                    } else {
                        words.push(format!("--{long}={value}").into());
                    }
                }
            }
        }
        // The message of a clap error would repeat values.
        let arguments = <Self as clap::Parser>::try_parse_from(words)
            .map_err(|error| format!("the settings do not fit together: {:?}", error.kind()))?;
        let database = url.map(|url| DatabaseSettings {
            url,
            local_plaintext,
            connections,
        });
        Ok((arguments, database))
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tls_cert.is_none() && self.acme_domain.is_empty() {
            if self.auth_origin.is_some() {
                return Err("browser authentication requires the HTTPS listener");
            }
            crate::validate_development_address(self.bind)?;
            if self.agent_bind.is_some() {
                return Err("the agent listener requires TLS");
            }
        }
        if self.agent_bind == Some(self.bind) {
            return Err("web and agent listeners must differ");
        }
        for domain in &self.acme_domain {
            if !dns_name(domain) {
                return Err("ACME requires DNS hostnames without wildcards or URLs");
            }
        }
        if let Some(contact) = &self.acme_contact
            && (!contact.contains('@')
                || contact.chars().any(char::is_whitespace)
                || contact.contains(':'))
        {
            return Err("ACME contact must be an email address");
        }
        if let Some(host) = &self.smtp_host {
            let local = host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback());
            if self.smtp_security == "none" && !local {
                return Err("plain SMTP is only allowed for a relay on this machine");
            }
            if self.smtp_security == "none" && self.smtp_user.is_some() {
                return Err("SMTP credentials require TLS");
            }
        }
        Ok(())
    }
}

/// A full DNS name: no wildcard, address or URL.
pub fn dns_name(name: &str) -> bool {
    name.len() <= 253
        && name.contains('.')
        && name.parse::<std::net::IpAddr>().is_err()
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Reads a PEM private key that only the service account may read.
pub fn private_pem(
    path: &std::path::Path,
) -> Result<zeroize::Zeroizing<String>, crate::transport::TransportError> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 16_384 {
        return Err("private key must be a small private regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("private key permissions must exclude group and other users".into());
        }
    }
    Ok(zeroize::Zeroizing::new(std::fs::read_to_string(path)?))
}

pub fn authentication_key(
    path: &std::path::Path,
) -> Result<zeroize::Zeroizing<[u8; 32]>, crate::transport::TransportError> {
    use std::io::Read;
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("authentication key must be a private regular file".into());
    }
    let mut file = std::fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err("authentication key permissions must exclude group and other users".into());
        }
    }
    let mut bytes = zeroize::Zeroizing::new([0_u8; 33]);
    let mut count = 0;
    while count < bytes.len() {
        let read = file.read(&mut bytes[count..])?;
        if read == 0 {
            break;
        }
        count += read;
    }
    if count != 32 {
        return Err("authentication key must contain exactly 32 raw bytes".into());
    }
    let mut key = zeroize::Zeroizing::new([0; 32]);
    key.copy_from_slice(&bytes[..32]);
    if *key == [0; 32] {
        return Err("authentication key must not be zero".into());
    }
    Ok(key)
}
