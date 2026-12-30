use std::{ffi::OsString, path::PathBuf, time::Duration};

use tokio::sync::watch;
use windows_service::{
    define_windows_service,
    service::{
        ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
        ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

use crate::{
    config::{Config, Paths, write_atomic},
    ipc::{PIPE, SessionRule},
};

pub const NAME: &str = "MidasAgent";

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    PathBuf::from(base).join("MIDAS").join("agent")
}

define_windows_service!(ffi_service_main, service_main);

pub fn dispatch() -> windows_service::Result<()> {
    service_dispatcher::start(NAME, ffi_service_main)
}

fn status(state: ServiceState, accepted: ServiceControlAccept) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accepted,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(10),
        process_id: None,
    }
}

fn service_main(_arguments: Vec<OsString>) {
    let paths = Paths::new(data_dir());
    // An installer that got no settings never prepared the folder, and nothing in one that
    // somebody else made may be believed.
    let owned = own(&paths.root);
    if owned.is_ok()
        && std::fs::create_dir_all(paths.logs()).is_ok()
        && let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.logs().join("agent.log"))
    {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .init();
    }
    let observer = std::sync::Arc::new(super::sessions::Observer::default());
    let probe = observer.probe();
    let (stop, stopped) = watch::channel(false);
    let sessions = observer.clone();
    let handler = move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            sessions.stop();
            stop.send_replace(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::SessionChange(_) => {
            sessions.changed();
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(control) = service_control_handler::register(NAME, handler) else {
        return;
    };
    let mut pending = status(ServiceState::StartPending, ServiceControlAccept::empty());
    pending.checkpoint = 1;
    if control.set_service_status(pending).is_err() {
        return;
    }
    if owned.is_err() {
        let mut failed = status(ServiceState::Stopped, ServiceControlAccept::empty());
        failed.exit_code = ServiceExitCode::ServiceSpecific(3);
        let _ = control.set_service_status(failed);
        return;
    }
    let broker = std::env::current_exe()
        .and_then(|image| super::remote_ipc::startup::Broker::initialize(&image));
    let broker = match broker {
        Ok(broker) => broker,
        Err(error) => {
            tracing::error!(%error, "service worker privileges could not be prepared");
            observer.stop();
            let mut failed = status(ServiceState::Stopped, ServiceControlAccept::empty());
            failed.exit_code = ServiceExitCode::ServiceSpecific(1);
            let _ = control.set_service_status(failed);
            return;
        }
    };
    tracing::info!("service worker privileges verified");
    if control
        .set_service_status(status(
            ServiceState::Running,
            ServiceControlAccept::STOP
                | ServiceControlAccept::SHUTDOWN
                | ServiceControlAccept::SESSION_CHANGE,
        ))
        .is_err()
    {
        tracing::error!("service status and session notifications could not be enabled");
        return;
    }
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => {
            let remote = coordinator(&broker, observer.clone(), runtime.handle().clone());
            runtime.block_on(crate::run_agent(
                paths,
                stopped,
                SessionRule::ActiveConsole,
                PIPE.into(),
                Some(probe),
                remote,
            ))
        }
        Err(error) => tracing::error!(%error, "runtime could not start"),
    }
    observer.stop();
    let mut finished = status(ServiceState::Stopped, ServiceControlAccept::empty());
    if let Err(error) = broker.finish() {
        tracing::error!(%error, "service worker privileges could not be restored");
        finished.exit_code = ServiceExitCode::ServiceSpecific(2);
    } else {
        tracing::info!("service worker privileges restored");
    }
    let _ = control.set_service_status(finished);
}

/// The native backend for remote grants; without it the service simply does not offer them.
fn coordinator(
    broker: &super::remote_ipc::startup::Broker,
    observer: std::sync::Arc<super::sessions::Observer>,
    runtime: tokio::runtime::Handle,
) -> Option<std::sync::Arc<dyn midas_agent_core::remote::transport::Native>> {
    let coordinator = std::env::current_exe().and_then(|image| {
        super::remote_ipc::coordinator::Coordinator::new(image, broker.peer()?, observer, runtime)
    });
    match coordinator {
        Ok(coordinator) => Some(std::sync::Arc::new(coordinator)),
        Err(error) => {
            tracing::error!(%error, "remote support coordinator unavailable");
            None
        }
    }
}

/// The data directory, which only the system and its administrators may ever have held. One that
/// somebody else put there before is set aside unopened.
fn own(directory: &std::path::Path) -> Result<(), String> {
    use midas_private_folder::{PRIVATE, VISIBLE, claim, set_aside};
    let vendor = directory
        .parent()
        .ok_or("the data directory has no parent")?;
    for (folder, rights) in [(vendor, VISIBLE), (directory, PRIVATE)] {
        let claimed = match claim(folder, rights, true) {
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                let aside = set_aside(folder).map_err(|failed| format!("{error}: {failed}"))?;
                eprintln!("{error}; it is now {}", aside.display());
                claim(folder, rights, true)
            }
            result => result,
        };
        claimed.map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    Ok(())
}

/// Writes the configuration into the protected data directory and stages an enrollment token
/// handed over in a file. Installers call this; it registers no service.
pub fn configure(config: &Config, token: Option<&str>) -> Result<(), String> {
    config.validate()?;
    let paths = Paths::new(data_dir());
    own(&paths.root)?;
    let bytes = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    write_atomic(&paths.config(), &bytes).map_err(|e| e.to_string())?;
    // An upgrade may pass the same token again; an enrolled agent keeps its identity.
    if let Some(token) = token
        && !paths.certificate().exists()
    {
        write_atomic(&paths.token(), token.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn install(config: &Config, token: Option<&str>) -> Result<(), String> {
    config.validate()?;
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let program_files = std::env::var_os("ProgramFiles").ok_or("ProgramFiles is not set")?;
    // The status pipe trusts this exact file, so it must sit where only administrators write.
    if !program.to_string_lossy().to_lowercase().starts_with(
        &PathBuf::from(program_files)
            .to_string_lossy()
            .to_lowercase(),
    ) {
        return Err("install from a folder under %ProgramFiles%".into());
    }
    configure(config, token)?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| format!("service manager: {e}"))?;
    let info = ServiceInfo {
        name: NAME.into(),
        display_name: "MIDAS agent".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: program,
        launch_arguments: vec!["service".into()],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let service = manager
        .create_service(&info, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START)
        .map_err(|e| format!("create service: {e}"))?;
    let _ = service.set_description("MIDAS monitoring and remote support agent");
    let restart = |seconds| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(seconds),
    };
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![restart(5), restart(30), restart(60)]),
        })
        .map_err(|e| format!("failure actions: {e}"))?;
    service
        .set_failure_actions_on_non_crash_failures(true)
        .map_err(|e| format!("failure actions: {e}"))?;
    service
        .start::<&str>(&[])
        .map_err(|e| format!("start service: {e}"))?;
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("service manager: {e}"))?;
    let service = manager
        .open_service(
            NAME,
            ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
        )
        .map_err(|e| format!("open service: {e}"))?;
    if service
        .query_status()
        .is_ok_and(|status| status.current_state != ServiceState::Stopped)
    {
        let _ = service.stop();
    }
    service.delete().map_err(|e| format!("delete service: {e}"))
}
