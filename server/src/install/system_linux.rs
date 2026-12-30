use std::{path::Path, process::Command};

use super::{Access, Layout, Result, files, relay, run, settings::Settings};

pub const SERVER: &str = "midas-server.service";
/// systemd reads it as root before it starts the server.
pub const ENVIRONMENT: Access = Access::Administrators;
pub const LOG: &str = "journalctl -u midas-server.service";
/// The package manager upgrades the relay.
pub const BRINGS_THE_RELAY: bool = false;
const BINARIES: [&str; 2] = ["/usr/lib/postgresql/18/bin", "/usr/pgsql-18/bin"];
const RED_HAT_SETUP: &str = "/usr/pgsql-18/bin/postgresql-18-setup";
const RED_HAT_DATA: &str = "/var/lib/pgsql/18/data/PG_VERSION";
const RELAY_CONFIG: &str = "/etc/eturnal.yml";
const RELAY_BEFORE: &str = "/etc/eturnal.yml.before-midas";

pub fn layout() -> Layout {
    Layout {
        config: "/etc/midas".into(),
        state: "/var/lib/midas".into(),
        backup: "/var/backups/midas".into(),
        web: "/usr/share/midas/web".into(),
    }
}

pub fn supported() -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata("/proc/self") {
        Ok(process) if process.uid() == 0 => Ok(()),
        _ => Err("run this as root".into()),
    }
}

pub fn permit(path: &Path, folder: bool, access: Access) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let (owner, mode) = match (access, folder) {
        (Access::Administrators, true) => ("root:root", 0o700),
        (Access::Administrators, false) => ("root:root", 0o600),
        (Access::Shared, _) => ("root:midas", 0o750),
        (Access::Service, true) => ("midas:midas", 0o700),
        (Access::Service, false) => ("midas:midas", 0o400),
        (Access::Everyone, _) => ("root:root", 0o644),
        (Access::Relay, _) => ("root:eturnal", 0o640),
    };
    run("chown", &[owner, &path.to_string_lossy()], None)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", path.display()))
}

pub fn stop(name: &str) -> Result<()> {
    run("systemctl", &["stop", name], None).map(|_| ())
}

pub fn restart(name: &str) -> Result<()> {
    run("systemctl", &["restart", name], None).map(|_| ())
}

pub fn enable(name: &str) -> Result<()> {
    run("systemctl", &["enable", name], None).map(|_| ())
}

/// The service is stopped already, and the package manager leaves the rest as it is.
pub fn stand_down() {}

pub fn is_active(name: &str) -> bool {
    run("systemctl", &["is-active", name], None).is_ok()
}

fn database_program(tool: &str) -> Result<String> {
    BINARIES
        .iter()
        .map(|directory| format!("{directory}/{tool}"))
        .find(|path| Path::new(path).exists())
        .ok_or_else(|| {
            format!(
                "{tool} of PostgreSQL 18 from the PostgreSQL project's own packages is not \
                 installed; install-server.sh sets up their repository"
            )
        })
}

/// A PostgreSQL tool run by the cluster's own account, which needs no password.
pub fn database_tool(_: &Layout, tool: &str, port: u16) -> Result<Command> {
    let mut command = Command::new("runuser");
    command
        .args(["-u", "postgres", "--", &database_program(tool)?])
        .args(["-p", &port.to_string()]);
    Ok(command)
}

pub fn start_database(_: &Layout, _: u16) -> Result<()> {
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
    database_program("psql")?;
    run("systemctl", &["enable", "--now", unit], None).map(|_| ())
}

pub fn configure_relay(configuration: &str) -> Result<()> {
    let (path, kept) = (Path::new(RELAY_CONFIG), Path::new(RELAY_BEFORE));
    if let Ok(before) = std::fs::read(path)
        && !before.starts_with(relay::MARK.as_bytes())
        && !kept.exists()
    {
        files::write(kept, &before, Access::Administrators)?;
    }
    files::write(path, configuration.as_bytes(), Access::Relay)?;
    enable("eturnal.service")?;
    restart("eturnal.service")
}

/// The unit may write nowhere else, so a folder for checkpoints has to be named there.
pub fn allow_folder(folder: Option<&Path>) -> Result<()> {
    let directory = Path::new("/etc/systemd/system/midas-server.service.d");
    let file = directory.join("midas-setup.conf");
    match folder {
        Some(folder) => {
            std::fs::create_dir_all(directory)
                .map_err(|error| format!("{}: {error}", directory.display()))?;
            let text = format!("[Service]\nReadWritePaths=\"-{}\"\n", folder.display());
            files::write(&file, text.as_bytes(), Access::Everyone)?;
        }
        None => match std::fs::remove_file(&file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("{}: {error}", file.display())),
            Ok(()) => {}
        },
    }
    run("systemctl", &["daemon-reload"], None).map(|_| ())
}

/// The firewall stays with the administrator; the package brings a service for firewalld.
pub fn open_ports(_: &Settings) -> Result<()> {
    Ok(())
}
