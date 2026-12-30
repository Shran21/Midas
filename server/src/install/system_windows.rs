use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use windows_service::{
    service::{
        Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceFailureActions,
        ServiceFailureResetPeriod, ServiceState,
    },
    service_manager::{ServiceManager, ServiceManagerAccess},
};

use super::{Access, Layout, Result, files, run, settings::Settings, start_tool};

pub const SERVER: &str = crate::service::NAME;
pub const LOG: &str = r"%ProgramData%\MIDAS\server\data\logs\server.log";
/// The relay's installer is part of our package, so upgrading it is up to us as well.
pub const BRINGS_THE_RELAY: bool = true;
/// No service manager reads it for the server here, so the server's account has to.
pub const ENVIRONMENT: Access = Access::Service;
const DATABASE: &str = "MidasPostgres";
const SYSTEM: &str = "*S-1-5-18";
const ADMINISTRATORS: &str = "*S-1-5-32-544";

fn known_folder(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .unwrap_or_else(|| fallback.into())
        .into()
}

fn vendor_data() -> PathBuf {
    known_folder("ProgramData", r"C:\ProgramData").join("MIDAS")
}

fn programs() -> PathBuf {
    known_folder("ProgramFiles", r"C:\Program Files").join("MIDAS")
}

pub fn layout() -> Layout {
    let root = vendor_data().join("server");
    Layout {
        config: root.clone(),
        state: root.join("data"),
        backup: root.join("backups"),
        web: programs().join("Server").join("web"),
    }
}

pub fn supported() -> Result<()> {
    manager(ServiceManagerAccess::CREATE_SERVICE)
        .map_err(|_| "run this as an administrator".to_owned())?;
    open(SERVER, ServiceAccess::empty())?;
    own(&layout().config)
}

/// Only SYSTEM and administrators, plus whoever is named; nothing is inherited from above.
fn allow(path: &Path, folder: bool, others: &[String]) -> Result<()> {
    let path = path.to_string_lossy();
    let rights = if folder { ":(OI)(CI)F" } else { ":F" };
    let mut arguments = vec![
        path.to_string(),
        "/inheritance:r".into(),
        "/grant:r".into(),
        format!("{SYSTEM}{rights}"),
        format!("{ADMINISTRATORS}{rights}"),
    ];
    arguments.extend_from_slice(others);
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    run("icacls", &arguments, None).map(|_| ())
}

/// Refuses a folder of ours that somebody else made before us: its owner could change it later.
fn own(folder: &Path) -> Result<()> {
    use midas_private_folder::{PRIVATE, VISIBLE, claim};
    let explain = |error: std::io::Error| {
        format!("{error}. Look at who made it, move it away, then run this again.")
    };
    claim(&vendor_data(), VISIBLE, true).map_err(explain)?;
    claim(folder, PRIVATE, false).map_err(explain)
}

pub fn permit(path: &Path, folder: bool, access: Access) -> Result<()> {
    let server = |rights: &str| format!(r"NT SERVICE\{SERVER}:{rights}");
    let others = match (access, folder) {
        (Access::Administrators | Access::Relay, _) => vec![],
        // Only the folder itself: each file inside says for itself who may read it.
        (Access::Shared, _) => vec![server("(RX)")],
        (Access::Service, true) => vec![server("(OI)(CI)M")],
        (Access::Service | Access::Everyone, _) => vec![server("(R)")],
    };
    allow(path, folder, &others)
}

fn manager(access: ServiceManagerAccess) -> windows_service::Result<ServiceManager> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | access)
}

fn open(name: &str, access: ServiceAccess) -> Result<Service> {
    manager(ServiceManagerAccess::empty())
        .and_then(|manager| manager.open_service(name, ServiceAccess::QUERY_STATUS | access))
        .map_err(|error| format!("the service {name} cannot be opened: {error}"))
}

fn reach(service: &Service, name: &str, wanted: ServiceState) -> Result<()> {
    let started = Instant::now();
    loop {
        let state = service
            .query_status()
            .map_err(|error| format!("{name}: {error}"))?
            .current_state;
        if state == wanted {
            return Ok(());
        }
        let gave_up = wanted == ServiceState::Running && state == ServiceState::Stopped;
        if started.elapsed() > Duration::from_secs(60)
            || (gave_up && started.elapsed() > Duration::from_secs(3))
        {
            return Err(format!("the service {name} did not become {wanted:?}"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn stop(name: &str) -> Result<()> {
    let service = open(name, ServiceAccess::STOP)?;
    if service
        .query_status()
        .is_ok_and(|status| status.current_state != ServiceState::Stopped)
    {
        let _ = service.stop();
    }
    reach(&service, name, ServiceState::Stopped)
}

fn start(name: &str) -> Result<()> {
    let service = open(name, ServiceAccess::START)?;
    if service
        .query_status()
        .is_ok_and(|status| status.current_state == ServiceState::Stopped)
    {
        service
            .start::<&str>(&[])
            .map_err(|error| format!("the service {name} cannot be started: {error}"))?;
    }
    reach(&service, name, ServiceState::Running)?;
    // A program that gives up at once has still been running for a moment.
    std::thread::sleep(Duration::from_secs(2));
    match is_active(name) {
        true => Ok(()),
        false => Err(format!(
            "the service {name} started but stopped again at once"
        )),
    }
}

/// Starts with the machine from now on, and again after a failure.
fn keep(name: &str) -> Result<()> {
    let failed = |error| format!("the service {name} cannot be configured: {error}");
    let service = open(name, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START)?;
    run("sc.exe", &["config", name, "start=", "auto"], None)?;
    let again = |seconds| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(seconds),
    };
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![again(5), again(30), again(60)]),
        })
        .map_err(failed)?;
    service
        .set_failure_actions_on_non_crash_failures(true)
        .map_err(failed)?;
    Ok(())
}

pub fn restart(name: &str) -> Result<()> {
    stop(name)?;
    start(name)
}

pub fn enable(name: &str) -> Result<()> {
    keep(name)
}

/// After a failed upgrade the installer puts the previous files and services back, which it
/// cannot do while they are in use.
pub fn stand_down() {
    let _ = stop(SERVER);
    let _ = stop(DATABASE);
}

pub fn is_active(name: &str) -> bool {
    open(name, ServiceAccess::empty()).is_ok_and(|service| {
        service
            .query_status()
            .is_ok_and(|status| status.current_state == ServiceState::Running)
    })
}

fn database_folder() -> PathBuf {
    vendor_data().join("postgres")
}

fn database_program(tool: &str) -> Result<PathBuf> {
    let program = programs()
        .join("PostgreSQL")
        .join("bin")
        .join(format!("{tool}.exe"));
    match program.exists() {
        true => Ok(program),
        false => Err(format!("{} is missing", program.display())),
    }
}

/// A PostgreSQL tool signed in as the superuser; its password stays out of the command line.
pub fn database_tool(layout: &Layout, tool: &str, port: u16) -> Result<Command> {
    let password = std::fs::read_to_string(layout.secret("postgres.password"))
        .map(zeroize::Zeroizing::new)
        .map_err(|error| format!("postgres.password cannot be read: {error}"))?;
    let mut command = Command::new(database_program(tool)?);
    command
        .args(["-h", "127.0.0.1", "-U", "postgres", "-p", &port.to_string()])
        .env("PGPASSWORD", password.trim())
        .env("PGCLIENTENCODING", "UTF8");
    Ok(command)
}

pub fn start_database(layout: &Layout, port: u16) -> Result<()> {
    let folder = database_folder();
    let data = folder.join("18");
    if !data.join("PG_VERSION").exists() {
        if std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_err() {
            return Err(format!(
                "port {port} is already in use on this machine; choose another database.port"
            ));
        }
        let secret = layout.secret("postgres.password");
        if !secret.exists() {
            let password = zeroize::Zeroizing::new(hex::encode(super::random::<32>()?));
            files::write(&secret, password.as_bytes(), Access::Administrators)?;
        }
        create_database_folder(&folder, &data, &secret, port)?;
    }
    keep(DATABASE)?;
    start(DATABASE)
}

/// initdb gives up its administrator rights, so for its time the folder is also open to the
/// account that runs it.
fn create_database_folder(folder: &Path, data: &Path, secret: &Path, port: u16) -> Result<()> {
    let user = run("whoami", &["/user", "/fo", "csv", "/nh"], None)?;
    let user = user
        .trim()
        .rsplit(',')
        .next()
        .map(|sid| sid.trim_matches('"').to_owned())
        .filter(|sid| sid.starts_with("S-1-"))
        .ok_or("the current account could not be determined")?;
    let service = format!(r"NT SERVICE\{DATABASE}:(OI)(CI)F");
    own(folder)?;
    allow(folder, true, &[service, format!("*{user}:(OI)(CI)F")])?;
    let password = folder.join("first-password");
    let _ = std::fs::remove_file(&password);
    std::fs::copy(secret, &password).map_err(|error| format!("{}: {error}", password.display()))?;
    let mut command = Command::new(database_program("initdb")?);
    command
        .arg("-D")
        .arg(data)
        .arg("--pwfile")
        .arg(&password)
        .args([
            "-U",
            "postgres",
            "-A",
            "scram-sha-256",
            "-E",
            "UTF8",
            "--locale=C",
        ])
        .args(["--no-instructions", "--set", "listen_addresses=127.0.0.1"])
        .args(["--set", &format!("port={port}")])
        .args(["--set", "logging_collector=on"])
        .args(["--set", "log_filename=postgresql-%a.log"])
        .args(["--set", "log_truncate_on_rotation=on"]);
    let created = start_tool(command, None);
    std::fs::remove_file(&password).map_err(|error| format!("{}: {error}", password.display()))?;
    if user != SYSTEM.trim_start_matches('*') {
        run(
            "icacls",
            &[&folder.to_string_lossy(), "/remove:g", &format!("*{user}")],
            None,
        )?;
    }
    created.map(|_| ())
}

fn relay_data() -> PathBuf {
    vendor_data().join("relay")
}

fn relay_home() -> PathBuf {
    known_folder("ProgramFiles", r"C:\Program Files").join("eturnal")
}

/// The service name eturnal's installer chose for this version, when it is installed.
fn relay_service(version: &str) -> Option<String> {
    let answer = run(
        "sc.exe",
        &["getkeyname", &format!("eturnal_{version}")],
        None,
    )
    .ok()?;
    let name = answer.split('=').nth(1)?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The uninstaller goes on in a copy of itself after the call has returned, and its own file is the
/// last to go. A new relay installed before that would lose files to it.
fn remove_relay(home: &Path, quiet: &[&str]) -> Result<()> {
    let uninstallers = || -> Vec<PathBuf> {
        let entries = std::fs::read_dir(home).into_iter().flatten().flatten();
        entries
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().and_then(|name| name.to_str());
                name.is_some_and(|name| name.starts_with("unins") && name.ends_with(".exe"))
            })
            .collect()
    };
    for uninstaller in uninstallers() {
        run(&uninstaller.to_string_lossy(), quiet, None)?;
    }
    let started = Instant::now();
    while !uninstallers().is_empty() {
        if started.elapsed() > Duration::from_secs(120) {
            return Err("the previous relay could not be removed".into());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Installs the relay that came with this version, takes its service out of the system
/// account and gives it the configuration.
pub fn configure_relay(configuration: &str) -> Result<()> {
    let folder = programs().join("Server").join("relay");
    let installer = std::fs::read_dir(&folder)
        .map_err(|error| format!("{}: {error}", folder.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| name.starts_with("eturnal-") && name.ends_with("-x64.exe"))
        .ok_or("the relay's installer is missing")?;
    let version = installer
        .trim_start_matches("eturnal-")
        .trim_end_matches("-x64.exe");
    const QUIET: [&str; 3] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];
    let home = relay_home();
    if relay_service(version).is_none() {
        remove_relay(&home, &QUIET)?;
        run(&folder.join(&installer).to_string_lossy(), &QUIET, None)?;
    }
    let service = relay_service(version).ok_or("the relay's service was not created")?;
    stop(&service)?;
    let account = format!(r"NT SERVICE\{service}");
    run("sc.exe", &["config", &service, "obj=", &account], None)?;
    set_up_erlang(&home, &format!("eturnal_{version}"), &account)?;
    let path = home.join("etc").join("eturnal.yml");
    files::write(
        &path,
        for_windows(configuration, &relay_data()).as_bytes(),
        Access::Relay,
    )?;
    allow(&path, false, &[format!("{account}:(R)")])?;
    start(&service)
}

/// Rights on a folder elsewhere are up to whoever looks after that place.
pub fn allow_folders(_: &[&PathBuf]) -> Result<()> {
    Ok(())
}

/// The server writes here itself. On a share the right belongs to this computer's account and is
/// given there, so what is refused here does not matter yet.
pub fn notes_folder(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let server = format!(r"NT SERVICE\{SERVER}:(OI)(CI)M");
    let _ = run(
        "icacls",
        &[&folder.to_string_lossy(), "/grant", &server],
        None,
    );
    Ok(())
}

pub fn schedule_backups(at: Option<&str>) -> Result<()> {
    const TASK: &str = r"\MIDAS\Backup";
    let Some(at) = at else {
        let _ = run("schtasks", &["/delete", "/tn", TASK, "/f"], None);
        return Ok(());
    };
    let program = programs().join("Server").join("midas-setup.exe");
    let file = vendor_data().join("server").join("backup-task.xml");
    let text = task(at, &program.to_string_lossy());
    // The task scheduler wants UTF-16 with its mark.
    let bytes: Vec<u8> = std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    files::write(&file, &bytes, Access::Administrators)?;
    let created = run(
        "schtasks",
        &[
            "/create",
            "/tn",
            TASK,
            "/xml",
            &file.to_string_lossy(),
            "/f",
        ],
        None,
    );
    let _ = std::fs::remove_file(&file);
    created.map(|_| ())
}

/// Runs as the system, and later when the machine was off at that time.
fn task(at: &str, program: &str) -> String {
    let program = program.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>MIDAS backup</Description></RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2026-01-01T{at}:00</StartBoundary>
      <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>
    </CalendarTrigger>
  </Triggers>
  <Principals>
    <Principal id="System"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT12H</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="System">
    <Exec><Command>{program}</Command><Arguments>backup run</Arguments></Exec>
  </Actions>
</Task>
"#
    )
}

/// What differs here: "::" does not take IPv4 along, and the folders for logs and running files
/// would be looked for beside the program, where its account may not write.
fn for_windows(configuration: &str, data: &Path) -> String {
    let data = data.to_string_lossy().replace('\\', "/");
    let mut text = configuration.replace(
        "log_dir: stdout",
        &format!("log_dir: \"{data}/log\"\n  run_dir: \"{data}/run\""),
    );
    for transport in ["udp", "tcp"] {
        let listener = |ip: &str| {
            format!("    - ip: \"{ip}\"\n      port: 3478\n      transport: {transport}\n")
        };
        text = text.replace(&listener("::"), &(listener("::") + &listener("0.0.0.0")));
    }
    text
}

/// Whoever knows its cookie can run commands inside an Erlang program, and the relay's installer
/// gives everybody the same one. It is replaced with a random one in a folder of the account's
/// own; the helper that looks up nodes stays on this machine.
fn set_up_erlang(home: &Path, service: &str, account: &str) -> Result<()> {
    let programs = std::fs::read_dir(home)
        .map_err(|error| format!("{}: {error}", home.display()))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("erts-"))
        })
        .ok_or("the relay's Erlang runtime is missing")?
        .join("bin");
    let data = relay_data();
    own(&data)?;
    allow(&data, true, &[format!("{account}:(OI)(CI)M")])?;
    files::write(
        &data.join(".erlang.cookie"),
        hex::encode(super::random::<32>()?).as_bytes(),
        Access::Relay,
    )?;
    allow(
        &data.join(".erlang.cookie"),
        false,
        &[format!("{account}:(R)")],
    )?;
    let path = data.to_string_lossy();
    let (drive, rest) = path.split_at(path.find('\\').unwrap_or_default());
    // The installer's first start left the helper running with the rights of the system.
    let _ = run(
        &programs.join("epmd.exe").to_string_lossy(),
        &["-kill"],
        None,
    );
    run(
        &programs.join("erlsrv.exe").to_string_lossy(),
        &[
            "set",
            service,
            "-env",
            &format!("HOMEDRIVE={drive}"),
            "-env",
            &format!("HOMEPATH={rest}"),
            "-env",
            &format!("USERPROFILE={path}"),
            "-env",
            "ERL_EPMD_ADDRESS=127.0.0.1",
            // Without -setcookie the one in the home folder counts.
            "-args",
            &format!(
                "-kernel inet_dist_use_interface {{127,0,0,1}} ++ -rootdir \"{}\"",
                home.display()
            ),
        ],
        None,
    )
    .map(|_| ())
}

pub fn open_ports(settings: &Settings) -> Result<()> {
    let mut rules = vec![
        ("MIDAS web panel", "TCP", settings.web_port.to_string()),
        ("MIDAS agents", "TCP", settings.agent_port.to_string()),
    ];
    if settings.relay.is_some() {
        rules.extend([
            ("MIDAS relay (TCP)", "TCP", "3478".to_owned()),
            ("MIDAS relay (UDP)", "UDP", "3478,49152-65535".to_owned()),
        ]);
    }
    for (name, protocol, ports) in rules {
        let name = format!("name={name}");
        // There is nothing to delete the first time.
        let _ = run(
            "netsh",
            &["advfirewall", "firewall", "delete", "rule", &name],
            None,
        );
        run(
            "netsh",
            &[
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &name,
                "dir=in",
                "action=allow",
                &format!("protocol={protocol}"),
                &format!("localport={ports}"),
            ],
            None,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_relay_listens_on_both_kinds_of_addresses_and_writes_into_its_own_folder() {
        let relay = super::super::settings::Relay {
            host: "relay.example.com".into(),
            address: "192.0.2.10".parse().unwrap(),
            address6: None,
        };
        let text = super::super::relay::configuration(&relay, "0123456789abcdef").unwrap();
        let text = for_windows(&text, Path::new(r"C:\ProgramData\MIDAS\relay"));
        for ip in ["::", "0.0.0.0"] {
            for transport in ["udp", "tcp"] {
                let listener =
                    format!("    - ip: \"{ip}\"\n      port: 3478\n      transport: {transport}\n");
                assert_eq!(text.matches(&listener).count(), 1, "{ip} {transport}");
            }
        }
        assert!(text.contains("  log_dir: \"C:/ProgramData/MIDAS/relay/log\"\n"));
        assert!(text.contains("  run_dir: \"C:/ProgramData/MIDAS/relay/run\"\n"));
        assert!(!text.contains("log_dir: stdout"));
    }
}
