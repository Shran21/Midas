use std::{net::IpAddr, path::PathBuf};

use serde::Deserialize;

use crate::{alerts::SmtpSecurity, config::dns_name};

/// What the administrator decides; everything secret is generated or read from its own file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Name of the web panel; passkeys are bound to it, so it cannot be changed later.
    pub web_host: String,
    #[serde(default = "web_port")]
    pub web_port: u16,
    /// Name the agents connect to; it may be the same as `web_host`.
    pub agent_host: String,
    #[serde(default = "agent_port")]
    pub agent_port: u16,
    #[serde(default = "listen")]
    pub listen: IpAddr,
    pub certificate: Option<OwnCertificate>,
    pub acme: Option<Acme>,
    pub relay: Option<Relay>,
    pub mail: Option<Mail>,
    #[serde(default)]
    pub audit: Audit,
    pub backup: Option<Backup>,
    #[serde(default)]
    pub database: Database,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnCertificate {
    pub cert: PathBuf,
    pub key: PathBuf,
    /// The root the clients trust, when it is not a public one.
    pub ca: Option<PathBuf>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acme {
    pub contact: String,
    #[serde(default)]
    pub accept_terms: bool,
    #[serde(default)]
    pub production: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relay {
    pub host: String,
    pub address: std::net::Ipv4Addr,
    pub address6: Option<std::net::Ipv6Addr>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mail {
    pub host: String,
    #[serde(default = "mail_port")]
    pub port: u16,
    #[serde(default = "mail_security")]
    pub security: SmtpSecurity,
    pub from: String,
    pub user: Option<String>,
    pub password_file: Option<PathBuf>,
}

/// Places outside this server that keep the audit checkpoints.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audit {
    pub folder: Option<PathBuf>,
    pub url: Option<String>,
    pub token_file: Option<PathBuf>,
    pub ca: Option<PathBuf>,
    pub mail: Option<String>,
    pub every_minutes: Option<u16>,
}

/// Daily encrypted backups in a folder that belongs to another machine.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    pub folder: PathBuf,
    /// Local time of this machine.
    #[serde(default = "backup_time")]
    pub at: String,
    /// How many days and weeks keep their last backup.
    #[serde(default = "backup_days")]
    pub daily: u16,
    #[serde(default = "backup_weeks")]
    pub weekly: u16,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Database {
    /// Port of the PostgreSQL 18 cluster on this machine.
    pub port: u16,
}

impl Default for Database {
    fn default() -> Self {
        Self { port: 5432 }
    }
}

fn web_port() -> u16 {
    443
}
fn agent_port() -> u16 {
    8444
}
fn listen() -> IpAddr {
    std::net::Ipv4Addr::UNSPECIFIED.into()
}
fn backup_time() -> String {
    "02:30".into()
}
fn backup_days() -> u16 {
    14
}
fn backup_weeks() -> u16 {
    8
}
fn mail_port() -> u16 {
    587
}
fn mail_security() -> SmtpSecurity {
    SmtpSecurity::Starttls
}

impl Settings {
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self =
            toml::from_str(text).map_err(|error| format!("setup file: {}", error.message()))?;
        settings.validate()?;
        Ok(settings)
    }

    fn validate(&self) -> Result<(), String> {
        for (name, host) in [
            ("web_host", Some(&self.web_host)),
            ("agent_host", Some(&self.agent_host)),
            ("relay.host", self.relay.as_ref().map(|relay| &relay.host)),
        ] {
            if let Some(host) = host
                && !(dns_name(host) && *host == host.to_ascii_lowercase())
            {
                return Err(format!(
                    "{name} must be a full DNS name in lower case, such as midas.example.com"
                ));
            }
        }
        if self.web_port == 0 || self.agent_port == 0 || self.web_port == self.agent_port {
            return Err("web_port and agent_port must be two different ports".into());
        }
        match (&self.certificate, &self.acme) {
            (Some(_), None) => {}
            (None, Some(acme)) => {
                if self.web_port != 443 {
                    return Err(
                        "Let's Encrypt checks the server on port 443; web_port must be 443".into(),
                    );
                }
                if !acme.accept_terms {
                    return Err(
                        "read the terms of Let's Encrypt, then set acme.accept_terms = true".into(),
                    );
                }
                if !acme.contact.contains('@') || acme.contact.contains([' ', ':', ',']) {
                    return Err("acme.contact must be an e-mail address".into());
                }
            }
            _ => return Err("give either [certificate] or [acme]".into()),
        }
        if let Some(mail) = &self.mail {
            if mail.user.is_some() != mail.password_file.is_some() {
                return Err("mail.user and mail.password_file belong together".into());
            }
            let local = mail.host == "localhost"
                || mail.host.parse::<IpAddr>().is_ok_and(|a| a.is_loopback());
            if mail.security == SmtpSecurity::None && (!local || mail.user.is_some()) {
                return Err("mail.security = \"none\" is only for a relay on this machine without a password".into());
            }
        }
        let audit = &self.audit;
        if audit
            .folder
            .as_ref()
            .is_some_and(|folder| !folder.is_absolute())
        {
            return Err("audit.folder must be a full path".into());
        }
        if audit
            .url
            .as_ref()
            .is_some_and(|url| !url.starts_with("https://"))
        {
            return Err("audit.url must be an https:// address".into());
        }
        if audit.url.is_none() && (audit.token_file.is_some() || audit.ca.is_some()) {
            return Err("audit.token_file and audit.ca belong to audit.url".into());
        }
        if audit.mail.is_some() && self.mail.is_none() {
            return Err("audit.mail needs a mail server in [mail]".into());
        }
        if audit
            .every_minutes
            .is_some_and(|minutes| !(5..=1440).contains(&minutes))
        {
            return Err("audit.every_minutes must be between 5 and 1440".into());
        }
        if let Some(backup) = &self.backup {
            if !backup.folder.is_absolute() {
                return Err("backup.folder must be a full path".into());
            }
            let time = backup.at.split_once(':').filter(|_| backup.at.len() == 5);
            let below = |text: &str, limit: u8| {
                text.bytes().all(|byte| byte.is_ascii_digit())
                    && text.parse::<u8>().is_ok_and(|number| number < limit)
            };
            if !time.is_some_and(|(hour, minute)| below(hour, 24) && below(minute, 60)) {
                return Err("backup.at must be a time such as 02:30".into());
            }
            if backup.daily == 0 {
                return Err("backup.daily must be at least 1".into());
            }
        }
        for value in [
            self.backup
                .as_ref()
                .and_then(|backup| backup.folder.to_str()),
            audit.url.as_deref(),
            audit.mail.as_deref(),
            audit.folder.as_ref().and_then(|folder| folder.to_str()),
            self.acme.as_ref().map(|acme| acme.contact.as_str()),
            self.mail.as_ref().map(|mail| mail.host.as_str()),
            self.mail.as_ref().map(|mail| mail.from.as_str()),
            self.mail.as_ref().and_then(|mail| mail.user.as_deref()),
        ]
        .into_iter()
        .flatten()
        {
            if value.is_empty() || !plain(value) {
                return Err(format!(
                    "this value has a character that is not allowed: {value:?}"
                ));
            }
        }
        Ok(())
    }

    pub fn origin(&self) -> String {
        match self.web_port {
            443 => format!("https://{}", self.web_host),
            port => format!("https://{}:{port}", self.web_host),
        }
    }

    /// The names the server's certificate has to cover.
    pub fn hosts(&self) -> Vec<&str> {
        let mut hosts = vec![self.web_host.as_str()];
        if self.agent_host != self.web_host {
            hosts.push(&self.agent_host);
        }
        hosts
    }

    /// Where this machine reaches its own listener.
    pub fn local(&self, port: u16) -> std::net::SocketAddr {
        let address = match self.listen {
            IpAddr::V4(ip) if ip.is_unspecified() => std::net::Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(ip) if ip.is_unspecified() => std::net::Ipv6Addr::LOCALHOST.into(),
            other => other,
        };
        (address, port).into()
    }
}

/// Safe between double quotes in a systemd environment file.
fn plain(value: &str) -> bool {
    !value
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '$' | '`') || (c == '\\' && !cfg!(windows)))
}

/// Reads back what `render` wrote, and an administrator's additions in the same form.
pub fn parse(text: &str) -> Result<Vec<(String, String)>, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (name, value) = line.split_once('=').ok_or("a line has no = sign")?;
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(value);
            Ok((name.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

/// Lines of a systemd environment file.
pub fn render(environment: &[(&str, String)]) -> Result<String, String> {
    let mut text =
        String::from("# Written by midas-setup; put your own settings into extra.env.\n");
    for (name, value) in environment {
        if !plain(value) {
            return Err(format!("{name} has a character that is not allowed"));
        }
        text.push_str(&format!("{name}=\"{value}\"\n"));
    }
    Ok(text)
}
