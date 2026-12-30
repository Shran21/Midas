use std::{path::Path, time::Duration};

use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use super::run;

const BINARIES: [&str; 2] = ["/usr/lib/postgresql/18/bin", "/usr/pgsql-18/bin"];
const RED_HAT_SETUP: &str = "/usr/pgsql-18/bin/postgresql-18-setup";
const RED_HAT_DATA: &str = "/var/lib/pgsql/18/data/PG_VERSION";

/// The PostgreSQL 18 cluster on this machine, managed as its own superuser.
pub struct Cluster {
    pub port: u16,
}

impl Cluster {
    pub fn start(&self) -> Result<(), String> {
        let unit = if Path::new(RED_HAT_SETUP).exists() {
            if !Path::new(RED_HAT_DATA).exists() {
                run(
                    "env",
                    &[
                        "PGSETUP_INITDB_OPTIONS=--auth-local=peer --auth-host=scram-sha-256 --encoding=UTF8 --locale=C",
                        RED_HAT_SETUP,
                        "initdb",
                    ],
                    None,
                )?;
            }
            "postgresql-18.service"
        } else {
            "postgresql.service"
        };
        binary("psql")?;
        run("systemctl", &["enable", "--now", unit], None)?;
        let mut version = Err(String::new());
        for _ in 0..30 {
            version = self.sql("postgres", "SHOW server_version_num;");
            if version.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        match version?.trim().parse::<u32>() {
            Ok(number) if number / 10_000 == 18 => Ok(()),
            _ => Err(format!(
                "the database on port {} is not PostgreSQL 18; set database.port to the right one",
                self.port
            )),
        }
    }

    /// Creates what is missing and sets both passwords; running it again changes nothing else.
    pub fn prepare(&self, migrate: &str, server: &str) -> Result<(), String> {
        self.sql("postgres", &roles(migrate, server))?;
        let exists = |sql: &str, database: &str| -> Result<bool, String> {
            Ok(self.sql(database, sql)?.trim() == "1")
        };
        if !exists(
            "SELECT 1 FROM pg_database WHERE datname = 'midas';",
            "postgres",
        )? {
            self.sql("postgres", CREATE)?;
        }
        if !exists(
            "SELECT 1 FROM pg_namespace WHERE nspname = 'midas';",
            "midas",
        )? {
            self.sql("midas", include_str!("../../database/bootstrap.sql"))?;
        }
        self.sql("midas", GRANTS)?;
        Ok(())
    }

    pub fn dump(&self, to: &Path) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("{}: {error}", to.display());
        let mut partial = to.as_os_str().to_owned();
        partial.push(".partial");
        let partial = std::path::PathBuf::from(partial);
        let _ = std::fs::remove_file(&partial);
        let file = super::files::private(&partial).map_err(failed)?;
        let tool = binary("pg_dump")?;
        let port = self.port.to_string();
        let status = std::process::Command::new("runuser")
            .args([
                "-u", "postgres", "--", &tool, "-p", &port, "-Fc", "-d", "midas",
            ])
            .current_dir("/")
            .stdin(std::process::Stdio::null())
            .stdout(file.try_clone().map_err(failed)?)
            .status()
            .map_err(failed)?;
        file.sync_all().map_err(failed)?;
        if !status.success() || file.metadata().map_err(failed)?.len() == 0 {
            let _ = std::fs::remove_file(&partial);
            return Err("the database could not be backed up".into());
        }
        std::fs::rename(&partial, to).map_err(failed)
    }

    fn sql(&self, database: &str, sql: &str) -> Result<String, String> {
        let tool = binary("psql")?;
        let port = self.port.to_string();
        run(
            "runuser",
            &[
                "-u",
                "postgres",
                "--",
                &tool,
                "-X",
                "-q",
                "-A",
                "-t",
                "-v",
                "ON_ERROR_STOP=1",
                "-p",
                &port,
                "-d",
                database,
                "-f",
                "-",
            ],
            Some(sql),
        )
    }
}

fn binary(name: &str) -> Result<String, String> {
    BINARIES
        .iter()
        .map(|directory| format!("{directory}/{name}"))
        .find(|path| Path::new(path).exists())
        .ok_or_else(|| {
            format!(
                "{name} of PostgreSQL 18 from the PostgreSQL project's own packages is not \
                 installed; install-server.sh sets up their repository"
            )
        })
}

/// The builtin provider sorts and folds the same way on every system and after every upgrade.
const CREATE: &str = "CREATE DATABASE midas TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER builtin BUILTIN_LOCALE 'C.UTF-8' LC_COLLATE 'C' LC_CTYPE 'C';";

pub const GRANTS: &str = "BEGIN;
GRANT midas_owner TO midas_migrate;
GRANT midas_runtime TO midas_server;
DO $$ BEGIN
    EXECUTE format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database());
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO midas_migrate, midas_server', current_database());
END $$;
COMMIT;";

/// Both sign-in accounts; the server only ever receives the verifiers of their passwords.
pub fn roles(migrate: &str, server: &str) -> String {
    const LIMITS: &str = "LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS";
    format!(
        "BEGIN;
DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'midas_migrate') THEN CREATE ROLE midas_migrate; END IF;
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'midas_server') THEN CREATE ROLE midas_server; END IF;
END $$;
ALTER ROLE midas_migrate {LIMITS} PASSWORD '{migrate}';
ALTER ROLE midas_server {LIMITS} PASSWORD '{server}';
COMMIT;"
    )
}

/// What PostgreSQL stores for a SCRAM-SHA-256 password (RFC 5803), made here so that the
/// password itself never reaches the database's log.
pub fn verifier(password: &str, salt: &[u8]) -> String {
    const ROUNDS: u32 = 4096;
    let mut block = salt.to_vec();
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut last = keyed(password.as_bytes(), &block);
    let mut salted = last;
    for _ in 1..ROUNDS {
        last = keyed(password.as_bytes(), &last);
        for (sum, byte) in salted.iter_mut().zip(last) {
            *sum ^= byte;
        }
    }
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let stored = Sha256::digest(keyed(&salted, b"Client Key"));
    let server = keyed(&salted, b"Server Key");
    format!(
        "SCRAM-SHA-256${ROUNDS}:{}${}:{}",
        encode(salt),
        encode(&stored),
        encode(&server)
    )
}

fn keyed(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any key length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}
