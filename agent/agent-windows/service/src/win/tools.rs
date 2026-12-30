//! Files, processes and services as the service's own account or as the signed-in user. For the
//! user the working thread takes on their ordinary token, so Windows checks every step against
//! their rights.

use std::{
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr,
    time::{Duration, Instant},
};

use midas_agent_core::{
    terminal::{Console, Consoles, Offer},
    tools::{self, System},
};
use midas_protocol::{
    terminal::{Refusal, Size},
    tools::{Action, Problem, Scope, Service},
};
use midas_remote_auth::terminal::{Program, RunAs};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_DEPENDENT_SERVICES_RUNNING, ERROR_MORE_DATA,
        ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE,
        GetLastError,
    },
    Security::{ImpersonateLoggedOnUser, RevertToSelf},
    System::Services::{
        CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
        OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
        QueryServiceStatus, SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT,
        SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START, SERVICE_CONTINUE_PENDING,
        SERVICE_CONTROL_STOP, SERVICE_PAUSE_PENDING, SERVICE_PAUSED, SERVICE_QUERY_CONFIG,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING,
        SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED,
        SERVICE_WIN32, StartServiceW,
    },
};

use super::{from_wide, terminal, user_run::check, wide};

/// How long a service may take to start or stop.
const SETTLE: Duration = Duration::from_secs(45);

pub struct Tools {
    identity: String,
}

impl Tools {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            identity: super::scripts::account()?,
        })
    }
}

impl Consoles for Tools {
    fn offers(&self) -> Vec<Offer> {
        let offer = |run_as, identity| Offer {
            program: Program::Tools(Scope::ALL),
            run_as,
            identity,
        };
        std::iter::once(offer(RunAs::Service, self.identity.clone()))
            .chain(terminal::signed_in().map(|(_, name)| offer(RunAs::User, name)))
            .collect()
    }

    fn open(&self, offer: &Offer, _: Size) -> Result<Console, Refusal> {
        let Program::Tools(scope) = offer.program else {
            return Err(Refusal::Unavailable);
        };
        let token = match offer.run_as {
            RunAs::Service => None,
            RunAs::User => Some(terminal::user_token(&offer.identity)?),
            RunAs::Root => return Err(Refusal::Unavailable),
        };
        tools::open(scope, Box::new(move || Ok(Box::new(Here::enter(token)?))))
            .map_err(terminal::failed)
    }
}

/// The working thread, with the identity it has taken on.
struct Here {
    borrowed: Option<OwnedHandle>,
}

impl Here {
    fn enter(token: Option<OwnedHandle>) -> io::Result<Self> {
        if let Some(token) = &token {
            // SAFETY: the token is owned; the thread gives the identity back when this is dropped.
            check(unsafe { ImpersonateLoggedOnUser(token.as_raw_handle()) })?;
        }
        Ok(Self { borrowed: token })
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        // SAFETY: ends the identity this thread took on; nothing runs on it afterwards.
        if self.borrowed.is_some() && unsafe { RevertToSelf() } == 0 {
            tracing::error!("a thread could not give a user's identity back");
        }
    }
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful Open* call and is closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// The problem of the call just made on this thread.
fn last() -> Problem {
    // SAFETY: only reads this thread's last error.
    match unsafe { GetLastError() } {
        ERROR_ACCESS_DENIED => Problem::Denied,
        ERROR_SERVICE_DOES_NOT_EXIST => Problem::NotFound,
        ERROR_DEPENDENT_SERVICES_RUNNING => Problem::InUse,
        _ => Problem::Unavailable,
    }
}

fn manager(access: u32) -> Result<Handle, Problem> {
    // SAFETY: null names select the local service control manager.
    let handle = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), access) };
    if handle.is_null() {
        return Err(last());
    }
    Ok(Handle(handle))
}

fn service(manager: &Handle, name: &str, access: u32) -> Result<Handle, Problem> {
    let name = wide(name);
    // SAFETY: the manager is open and the name NUL-terminated.
    let handle = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if handle.is_null() {
        return Err(last());
    }
    Ok(Handle(handle))
}

/// Whether the service starts with the system.
fn automatic(manager: &Handle, name: &str) -> bool {
    let Ok(service) = service(manager, name, SERVICE_QUERY_CONFIG) else {
        return false;
    };
    // The largest configuration Windows returns is 8 KiB.
    let mut buffer = vec![0u64; 1024];
    let mut needed = 0;
    // SAFETY: the buffer is aligned and has the stated size; it is read only after success.
    unsafe {
        QueryServiceConfigW(
            service.0,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            &mut needed,
        ) != 0
            && (*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType == SERVICE_AUTO_START
    }
}

const fn state(state: u32) -> &'static str {
    match state {
        SERVICE_RUNNING => "running",
        SERVICE_START_PENDING | SERVICE_CONTINUE_PENDING => "starting",
        SERVICE_STOP_PENDING => "stopping",
        SERVICE_PAUSED | SERVICE_PAUSE_PENDING => "paused",
        _ => "stopped",
    }
}

fn list() -> Result<Vec<Service>, Problem> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE)?;
    let mut buffer = vec![0u64; 32 * 1024];
    let mut resume = 0;
    let mut services = Vec::new();
    loop {
        let (mut needed, mut returned) = (0, 0);
        // SAFETY: the buffer has the stated size; every out pointer is valid for the call.
        let done = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                &mut needed,
                &mut returned,
                &mut resume,
                ptr::null(),
            )
        } != 0;
        // SAFETY: reads the error of the call above on this thread.
        if !done && unsafe { GetLastError() } != ERROR_MORE_DATA {
            return Err(last());
        }
        // SAFETY: the call wrote `returned` aligned entries at the start of the buffer.
        let entries = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                returned as usize,
            )
        };
        for entry in entries {
            // SAFETY: both names are NUL-terminated strings inside the buffer.
            let (name, label) = unsafe {
                (
                    from_wide(entry.lpServiceName),
                    from_wide(entry.lpDisplayName),
                )
            };
            services.push(Service {
                automatic: automatic(&manager, &name),
                state: state(entry.ServiceStatusProcess.dwCurrentState).into(),
                name,
                label,
            });
        }
        if done {
            return Ok(services);
        }
        if returned == 0 {
            return Err(Problem::Unavailable);
        }
    }
}

fn settled(service: &Handle, wanted: u32) -> Result<(), Problem> {
    let until = Instant::now() + SETTLE;
    loop {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the service is open for its status; the output is valid.
        if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
            return Err(last());
        }
        if status.dwCurrentState == wanted {
            return Ok(());
        }
        // It gave up instead of starting.
        let failed = wanted == SERVICE_RUNNING && status.dwCurrentState == SERVICE_STOPPED;
        if failed || Instant::now() >= until {
            return Err(Problem::Unavailable);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The agent's own service: ending it here would end the session that asked, for good.
fn own(name: &str) -> bool {
    name.eq_ignore_ascii_case(super::service::NAME)
}

fn change(name: &str, action: Action) -> Result<(), Problem> {
    if own(name) {
        return Err(Problem::Protected);
    }
    let access = SERVICE_QUERY_STATUS
        | match action {
            Action::Start => SERVICE_START,
            Action::Stop => SERVICE_STOP,
            Action::Restart => SERVICE_START | SERVICE_STOP,
        };
    let service = service(&manager(SC_MANAGER_CONNECT)?, name, access)?;
    if matches!(action, Action::Stop | Action::Restart) {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the service is open for stopping; the output is valid. The error is read next.
        let failed = unsafe {
            ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) == 0
                && GetLastError() != ERROR_SERVICE_NOT_ACTIVE
        };
        if failed {
            return Err(last());
        }
        settled(&service, SERVICE_STOPPED)?;
    }
    if matches!(action, Action::Start | Action::Restart) {
        // SAFETY: the service is open for starting, without arguments. The error is read next.
        let failed = unsafe {
            StartServiceW(service.0, 0, ptr::null()) == 0
                && GetLastError() != ERROR_SERVICE_ALREADY_RUNNING
        };
        if failed {
            return Err(last());
        }
        settled(&service, SERVICE_RUNNING)?;
    }
    Ok(())
}

impl System for Here {
    fn services(&self) -> Result<Vec<Service>, Problem> {
        list()
    }
    fn service(&self, name: &str, action: Action) -> Result<(), Problem> {
        change(name, action)
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::{
        Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    use super::*;

    // Nothing here starts or stops a service.
    #[test]
    fn services_are_listed_with_their_state() {
        let services = list().unwrap();
        let find = |name: &str| services.iter().find(|service| service.name == name);
        let events = find("EventLog").unwrap();
        assert!(events.automatic);
        assert_eq!(events.state, "running");
        assert!(!events.label.is_empty());
        assert!(services.len() > 50);
    }

    #[test]
    fn the_agents_own_service_is_recognised() {
        assert!(own(super::super::service::NAME));
        assert!(own(&super::super::service::NAME.to_uppercase()));
        assert!(!own("EventLog"));
    }

    /// The test's own user stands in for the signed-in one.
    #[test]
    fn the_thread_takes_on_an_identity_and_gives_it_back() {
        let mut token = ptr::null_mut();
        // SAFETY: the pseudo handle is valid, and the output receives one owned token.
        check(unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_IMPERSONATE | TOKEN_QUERY,
                &mut token,
            )
        })
        .unwrap();
        let token = super::super::user_run::owned(token).unwrap();
        let here = Here::enter(Some(token)).unwrap();
        assert!(!here.services().unwrap().is_empty());
        drop(here);
        assert!(super::super::scripts::account().unwrap().contains('\\'));
    }
}
