use std::{
    io,
    path::{Path, PathBuf},
};

use midas_protocol::enrollment::Kind;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

/// State files live in a directory only the agent (and administrators) can read.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    config: PathBuf,
}

impl Paths {
    /// Configuration next to the state, as on Windows.
    pub fn new(root: PathBuf) -> Self {
        let config = root.join("config.json");
        Self { root, config }
    }
    /// Separate configuration file, as with `/etc` on Linux.
    pub fn with_config(root: PathBuf, config: PathBuf) -> Self {
        Self { root, config }
    }
    pub fn config(&self) -> PathBuf {
        self.config.clone()
    }
    pub fn key(&self) -> PathBuf {
        self.root.join("agent.key")
    }
    pub fn certificate(&self) -> PathBuf {
        self.root.join("agent.crt")
    }
    pub fn pending(&self) -> PathBuf {
        self.root.join("pending.json")
    }
    /// A token handed over by an installer; the agent enrolls with it and then deletes it.
    pub fn token(&self) -> PathBuf {
        self.root.join("enrollment-token")
    }
    pub fn inventory(&self) -> PathBuf {
        self.root.join("inventory.pb")
    }
    pub fn metrics(&self) -> PathBuf {
        self.root.join("metrics.pb")
    }
    pub fn directory(&self) -> PathBuf {
        self.root.join("directory.json")
    }
    /// The account that creates computers in the domain, on the connector only.
    pub fn domain_join(&self) -> PathBuf {
        self.root.join("domain-join.json")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Server host name; it must match the server certificate.
    pub server: String,
    /// Operational mTLS port.
    pub port: u16,
    /// Enrollment HTTPS port.
    pub enrollment_port: u16,
    /// Trust anchors for the server certificate (PEM).
    pub server_ca: String,
    pub kind: Kind,
    pub name: String,
    /// Offers remote grants when the platform has a native backend. Off until consent and
    /// capture/input are integrated and the installed-system trials are done.
    #[serde(default)]
    pub remote_support: bool,
    /// Lets operators run scripts from the customer's library as the agent's own account. Off
    /// unless an administrator of this device turns it on.
    #[serde(default)]
    pub scripts: bool,
    /// Lets operators restart this device after a warning to whoever is signed in. Off unless an
    /// administrator of this device turns it on.
    #[serde(default)]
    pub restarts: bool,
    /// Reports missing updates of the operating system and installs those approved on the
    /// server. Off unless an administrator of this device turns it on.
    #[serde(default)]
    pub updates: bool,
    /// The same for applications, through WinGet. Off unless an administrator of this device
    /// turns it on; doing so also consents to the terms of WinGet's package source.
    #[serde(default)]
    pub applications: bool,
    /// Installs packages from the customer's library once they are approved. Off unless an
    /// administrator of this device turns it on.
    #[serde(default)]
    pub packages: bool,
    /// Lets operators open a terminal on this device. Off unless an administrator of this device
    /// turns it on.
    #[serde(default)]
    pub terminal: bool,
    /// Lets operators work with files, processes and services of this device. Off unless an
    /// administrator of this device turns it on.
    #[serde(default)]
    pub tools: bool,
    /// Lets operators join this device to the customer's domain. Off unless an administrator of
    /// this device turns it on.
    #[serde(default)]
    pub domain_join: bool,
    /// Lets the server replace this agent with a newer one of its publisher. On unless an
    /// administrator of this device turns it off. Only written down when it is off, because an
    /// earlier agent does not know it.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub agent_updates: bool,
}

fn on() -> bool {
    true
}

fn is_on(value: &bool) -> bool {
    *value
}

impl Config {
    pub fn validate(&self) -> Result<(), &'static str> {
        let host = self.server.trim();
        if host.is_empty() || host.len() > 253 || host.contains(['/', ':', ' ']) {
            return Err("server must be a host name or IP address");
        }
        if self.port == 0 || self.enrollment_port == 0 {
            return Err("ports must not be zero");
        }
        if !self.server_ca.contains("-----BEGIN CERTIFICATE-----") {
            return Err("server_ca must contain a PEM certificate");
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 200 || name.chars().any(char::is_control) {
            return Err("name must be 1-200 printable characters");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub request_id: Uuid,
    pub secret: String,
}

/// Read-only directory account for the connector; only on the designated agent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoryAccount {
    pub user: String,
    pub password: String,
}

pub fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> io::Result<Option<T>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads a token handed over in a file, so it never appears in a command line or installer log.
pub fn token_from_file(path: &Path) -> Result<Zeroizing<String>, String> {
    let text = Zeroizing::new(
        std::fs::read_to_string(path).map_err(|e| format!("cannot read the token file: {e}"))?,
    );
    let token = text.trim();
    let valid = token.starts_with("midas-enroll-")
        && token.len() <= 128
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid {
        return Err("the token file does not hold an enrollment token".into());
    }
    Ok(Zeroizing::new(token.to_owned()))
}

/// Writes through a temporary file so a crash never leaves a half-written state file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_file_holds_exactly_one_token() {
        let file = std::env::temp_dir().join(format!("midas-token-{}", Uuid::new_v4()));
        let token = format!("midas-enroll-{}", "a1".repeat(32));
        std::fs::write(&file, format!("{token}\r\n")).unwrap();
        assert_eq!(token_from_file(&file).unwrap().as_str(), token);
        for invalid in [
            "".to_owned(),
            "secret".to_owned(),
            format!("{token} {token}"),
            format!("midas-enroll-{}", "a".repeat(200)),
        ] {
            std::fs::write(&file, invalid).unwrap();
            let error = token_from_file(&file).unwrap_err();
            assert!(
                !error.contains("midas-enroll"),
                "the error never echoes the token"
            );
        }
        std::fs::remove_file(&file).unwrap();
        assert!(token_from_file(&file).is_err());
    }

    fn config() -> Config {
        Config {
            server: "midas.example".into(),
            port: 8444,
            enrollment_port: 443,
            server_ca: "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n".into(),
            kind: Kind::Workstation,
            name: "PC-01".into(),
            remote_support: false,
            scripts: false,
            terminal: false,
            tools: false,
            domain_join: false,
            agent_updates: true,
            restarts: false,
            updates: false,
            applications: false,
            packages: false,
        }
    }

    #[test]
    fn configuration_is_validated() {
        assert_eq!(config().validate(), Ok(()));
        for broken in [
            Config {
                server: "https://midas.example".into(),
                ..config()
            },
            Config {
                port: 0,
                ..config()
            },
            Config {
                server_ca: "trust me".into(),
                ..config()
            },
            Config {
                name: "\u{7}".into(),
                ..config()
            },
        ] {
            assert!(broken.validate().is_err(), "{broken:?}");
        }
        let text = r#"{"server":"m.example","port":1,"enrollment_port":2,"server_ca":"x","kind":"server","name":"n","extra":1}"#;
        assert!(serde_json::from_str::<Config>(text).is_err());
        let earlier = r#"{"server":"m.example","port":1,"enrollment_port":2,"server_ca":"x","kind":"server","name":"n"}"#;
        assert!(
            !serde_json::from_str::<Config>(earlier)
                .unwrap()
                .remote_support
        );
        assert!(!serde_json::from_str::<Config>(earlier).unwrap().scripts);
        assert!(!serde_json::from_str::<Config>(earlier).unwrap().restarts);
        assert!(!serde_json::from_str::<Config>(earlier).unwrap().updates);
        assert!(
            !serde_json::from_str::<Config>(earlier)
                .unwrap()
                .applications
        );
        assert!(!serde_json::from_str::<Config>(earlier).unwrap().packages);
        let enabled = earlier.replace('}', r#","remote_support":true}"#);
        assert!(
            serde_json::from_str::<Config>(&enabled)
                .unwrap()
                .remote_support
        );
    }

    #[test]
    fn state_files_round_trip_atomically() {
        let root = std::env::temp_dir().join(format!("midas-agent-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let paths = Paths::new(root.clone());
        assert_eq!(read_json::<Pending>(&paths.pending()).unwrap(), None);
        let pending = Pending {
            request_id: Uuid::new_v4(),
            secret: "s".repeat(64),
        };
        write_atomic(&paths.pending(), &serde_json::to_vec(&pending).unwrap()).unwrap();
        assert_eq!(
            read_json::<Pending>(&paths.pending()).unwrap(),
            Some(pending)
        );
        assert!(!paths.pending().with_extension("tmp").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
