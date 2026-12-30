//! Runs the server under the Windows service manager with the configuration midas-setup wrote.

use std::{ffi::OsString, io::Write, path::PathBuf, time::Duration};

use tokio::sync::watch;
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

use crate::{
    config::Arguments,
    database::Database,
    install::{Layout, settings},
    transport::TransportError,
};

pub const NAME: &str = "MidasServer";
const LOG_BYTES: u64 = 10 << 20;
const LOG_FILES: u32 = 5;

define_windows_service!(ffi_service_main, service_main);

pub fn dispatch() -> windows_service::Result<()> {
    service_dispatcher::start(NAME, ffi_service_main)
}

fn status(state: ServiceState, exit: ServiceExitCode) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: exit,
        checkpoint: 0,
        wait_hint: Duration::from_secs(20),
        process_id: None,
    }
}

fn service_main(_arguments: Vec<OsString>) {
    let layout = Layout::default();
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .json()
        .with_writer(std::sync::Mutex::new(Log::new(
            layout.state.join("logs").join("server.log"),
        )))
        .init();
    let (stop, mut stopped) = watch::channel(false);
    let handler = move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            stop.send_replace(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(control) = service_control_handler::register(NAME, handler) else {
        return;
    };
    let ended = |code| {
        let _ = control.set_service_status(status(ServiceState::Stopped, code));
    };
    if control
        .set_service_status(status(ServiceState::Running, ServiceExitCode::Win32(0)))
        .is_err()
    {
        return;
    }
    let result = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(TransportError::from)
        .and_then(|runtime| {
            runtime.block_on(run(&layout, async move {
                let _ = stopped.wait_for(|stop| *stop).await;
            }))
        });
    match result {
        Ok(()) => ended(ServiceExitCode::Win32(0)),
        Err(error) => {
            tracing::error!(%error, "the server stopped");
            ended(ServiceExitCode::ServiceSpecific(1));
        }
    }
}

async fn run(
    layout: &Layout,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), TransportError> {
    let mut lines = settings::parse(&std::fs::read_to_string(layout.config.join("server.env"))?)?;
    if let Ok(extra) = std::fs::read_to_string(layout.config.join("extra.env")) {
        lines.extend(settings::parse(&extra)?);
    }
    let (args, database) = Arguments::from_settings(lines)?;
    let database = match database {
        Some(settings) => Some(
            Database::connect(
                &settings.url,
                settings.local_plaintext,
                settings.connections,
            )
            .await?,
        ),
        None => None,
    };
    crate::serve::run(args, database, stop).await
}

/// A log of bounded size; the service manager gives a service no other place to write to.
struct Log {
    path: PathBuf,
    file: Option<(std::fs::File, u64)>,
}

impl Log {
    fn new(path: PathBuf) -> Self {
        Self { path, file: None }
    }

    fn numbered(&self, number: u32) -> PathBuf {
        self.path.with_extension(format!("{number}.log"))
    }

    fn open(&mut self) -> std::io::Result<&mut (std::fs::File, u64)> {
        if self
            .file
            .as_ref()
            .is_some_and(|(_, size)| *size >= LOG_BYTES)
        {
            self.file = None;
            for number in (1..LOG_FILES).rev() {
                let _ = std::fs::rename(self.numbered(number), self.numbered(number + 1));
            }
            std::fs::rename(&self.path, self.numbered(1))?;
        }
        if self.file.is_none() {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            let size = file.metadata()?.len();
            self.file = Some((file, size));
        }
        self.file
            .as_mut()
            .ok_or_else(|| std::io::ErrorKind::NotFound.into())
    }
}

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let (file, size) = self.open()?;
        let written = file.write(bytes)?;
        *size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.file {
            Some((file, _)) => file.flush(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_a_bounded_number_of_files() {
        let folder = std::env::temp_dir().join(format!("midas-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let mut log = Log::new(folder.join("server.log"));
        let block = vec![b'x'; 4 << 20];
        for _ in 0..30 {
            log.write_all(&block).unwrap();
        }
        drop(log);
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "server.1.log",
                "server.2.log",
                "server.3.log",
                "server.4.log",
                "server.5.log",
                "server.log"
            ]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
