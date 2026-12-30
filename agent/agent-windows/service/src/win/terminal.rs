//! Interactive shells in a pseudo console, as the service's own account or as the signed-in user
//! with their ordinary rights. Each starts inside a job object, so whatever it started ends with
//! it, also when the service itself goes away.

use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr,
    sync::{Mutex, OnceLock},
};

use midas_agent_core::terminal::{Console, Consoles, Control, Offer};
use midas_protocol::terminal::{Refusal, Size};
use midas_remote_auth::{
    script::Language,
    terminal::{Program, RunAs},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Console::{COORD, HPCON},
        JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Pipes::CreatePipe,
        RemoteDesktop::{
            WTS_CURRENT_SERVER_HANDLE, WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW,
            WTSQueryUserToken, WTSUserName,
        },
        Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, CreateProcessW,
            EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, STARTUPINFOW, WaitForSingleObject,
        },
    },
    UI::Shell::GetUserProfileDirectoryW,
};

use super::{
    user_run::{Attributes, Environment, check, owned},
    wide,
};

pub struct Terminals {
    identity: String,
    windows: PathBuf,
}

impl Terminals {
    pub fn new() -> io::Result<Self> {
        functions()?;
        Ok(Self {
            identity: super::scripts::account()?,
            windows: super::scripts::windows()?,
        })
    }

    /// The shells this device has, at their fixed places.
    fn shell(&self, shell: Language) -> Option<(PathBuf, &'static str)> {
        let system = self.windows.join("System32");
        let (program, arguments) = match shell {
            Language::Powershell7 => (
                PathBuf::from(std::env::var_os("ProgramFiles")?).join("PowerShell\\7\\pwsh.exe"),
                "-NoLogo -NoProfile",
            ),
            Language::Powershell51 => (
                system.join("WindowsPowerShell\\v1.0\\powershell.exe"),
                "-NoLogo -NoProfile",
            ),
            Language::Cmd => (system.join("cmd.exe"), "/d"),
            Language::Bash => return None,
        };
        program.is_file().then_some((program, arguments))
    }
}

/// `DOMAIN\name` of the user signed in to a session.
fn user(session: u32) -> Option<String> {
    let text = |class| {
        let (mut buffer, mut bytes) = (ptr::null_mut(), 0);
        // SAFETY: both outputs are valid; the buffer is freed below.
        if unsafe {
            WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                session,
                class,
                &mut buffer,
                &mut bytes,
            )
        } == 0
        {
            return None;
        }
        // SAFETY: the call returned that many bytes of UTF-16 text.
        let units = unsafe { std::slice::from_raw_parts(buffer, bytes as usize / 2) };
        let end = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units.len());
        let text = String::from_utf16_lossy(&units[..end]);
        // SAFETY: frees the buffer the call allocated, once.
        unsafe { WTSFreeMemory(buffer.cast()) };
        (!text.is_empty()).then_some(text)
    };
    let name = text(WTSUserName)?;
    Some(match text(WTSDomainName) {
        Some(domain) => format!("{domain}\\{name}"),
        None => name,
    })
}

/// The first active session with a user.
pub(super) fn signed_in() -> Option<(u32, String)> {
    super::restart::active()
        .into_iter()
        .find_map(|session| Some((session, user(session)?)))
}

/// The ordinary, filtered token of the signed-in user, when it is still the one named.
pub(super) fn user_token(identity: &str) -> Result<OwnedHandle, Refusal> {
    let (session, _) = signed_in()
        .filter(|(_, name)| name == identity)
        .ok_or(Refusal::Unavailable)?;
    let mut token = ptr::null_mut();
    // SAFETY: the output receives one owned token.
    check(unsafe { WTSQueryUserToken(session, &mut token) })
        .and_then(|()| owned(token))
        .map_err(failed)
}

impl Consoles for Terminals {
    fn offers(&self) -> Vec<Offer> {
        let user = signed_in().map(|(_, name)| name);
        [Language::Powershell7, Language::Powershell51, Language::Cmd]
            .into_iter()
            .filter(|shell| self.shell(*shell).is_some())
            .flat_map(|shell| {
                let offer = move |run_as, identity: &String| Offer {
                    program: Program::Shell(shell),
                    run_as,
                    identity: identity.clone(),
                };
                std::iter::once(offer(RunAs::Service, &self.identity))
                    .chain(user.iter().map(move |user| offer(RunAs::User, user)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn open(&self, offer: &Offer, size: Size) -> Result<Console, Refusal> {
        let Program::Shell(shell) = offer.program else {
            return Err(Refusal::Unavailable);
        };
        let (program, arguments) = self.shell(shell).ok_or(Refusal::Unavailable)?;
        let token = match offer.run_as {
            RunAs::Service => None,
            RunAs::User => Some(user_token(&offer.identity)?),
            RunAs::Root => return Err(Refusal::Unavailable),
        };
        open(
            token.as_ref(),
            &program,
            arguments,
            &self.windows.join("System32"),
            size,
        )
        .map_err(failed)
    }
}

pub(super) fn failed(error: io::Error) -> Refusal {
    tracing::warn!(%error, "terminal could not be opened");
    Refusal::Failed
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: both outputs are valid; neither handle is inheritable.
    check(unsafe { CreatePipe(&mut read, &mut write, ptr::null(), 0) })?;
    Ok((owned(read)?, owned(write)?))
}

fn coordinates(size: Size) -> COORD {
    COORD {
        X: size.columns as i16,
        Y: size.rows as i16,
    }
}

fn succeeded(result: i32) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> i32;
type Close = unsafe extern "system" fn(HPCON);

/// The pseudo console came with Windows 10 1809 and Windows Server 2019. An ordinary import would
/// keep the whole agent from starting on anything older.
struct Functions {
    create: Create,
    resize: Resize,
    close: Close,
}

fn functions() -> io::Result<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    let found = FUNCTIONS.get_or_init(|| {
        // SAFETY: kernel32 stays loaded, the names end with a zero, and each function is called
        // only with the signature Windows documents for it.
        unsafe {
            let kernel = GetModuleHandleW(wide("kernel32.dll").as_ptr());
            if kernel.is_null() {
                return None;
            }
            let find = |name: &std::ffi::CStr| GetProcAddress(kernel, name.as_ptr().cast());
            Some(Functions {
                create: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(find(
                    c"CreatePseudoConsole",
                )?),
                resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, Resize>(find(
                    c"ResizePseudoConsole",
                )?),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(
                    c"ClosePseudoConsole",
                )?),
            })
        }
    });
    found.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "this version of Windows has no pseudo console",
        )
    })
}

/// The pseudo console; closing it ends its output once what was printed has been read.
struct Pseudo(HPCON, &'static Functions);

impl Drop for Pseudo {
    fn drop(&mut self) {
        // SAFETY: this owner closes the console it created, once.
        unsafe { (self.1.close)(self.0) };
    }
}

struct Held {
    console: Mutex<Option<Pseudo>>,
    process: OwnedHandle,
    job: OwnedHandle,
}

impl Control for Held {
    fn resize(&self, size: Size) -> io::Result<()> {
        match &*self.console.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(console) => {
                // SAFETY: the console is open while its owner is held.
                succeeded(unsafe { (console.1.resize)(console.0, coordinates(size)) })
            }
            None => Ok(()),
        }
    }

    fn exited(&mut self) -> io::Result<Option<Option<i32>>> {
        // SAFETY: the owned process handle allows waiting and reading the exit code.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: as above; the output is valid.
                check(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) })?;
                Ok(Some(Some(code as i32)))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn finish(&mut self) {
        // SAFETY: the owned job holds the shell and everything it started.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
        drop(
            self.console
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take(),
        );
    }
}

fn profile(token: &OwnedHandle) -> io::Result<PathBuf> {
    let mut path = vec![0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the token is owned; the buffer has the stated writable capacity.
    check(unsafe {
        GetUserProfileDirectoryW(token.as_raw_handle(), path.as_mut_ptr(), &mut length)
    })?;
    path.truncate(length.saturating_sub(1) as usize);
    Ok(PathBuf::from(String::from_utf16_lossy(&path)))
}

fn open(
    token: Option<&OwnedHandle>,
    program: &std::path::Path,
    arguments: &str,
    system: &std::path::Path,
    size: Size,
) -> io::Result<Console> {
    let directory = match token {
        Some(token) => profile(token)?,
        None => system.to_owned(),
    };
    let environment = token.map(Environment::of).transpose()?;
    let mut command = wide(&format!("\"{}\" {arguments}", program.display()));
    let program = wide(&program.to_string_lossy());
    let directory = wide(&directory.to_string_lossy());
    let mut desktop = wide("winsta0\\default");

    let (typed, input) = pipe()?;
    let (output, printed) = pipe()?;
    let functions = functions()?;
    let mut console: HPCON = 0;
    // SAFETY: the console duplicates both pipe ends, which stay owned here; the output is valid.
    succeeded(unsafe {
        (functions.create)(
            coordinates(size),
            typed.as_raw_handle(),
            printed.as_raw_handle(),
            0,
            &mut console,
        )
    })?;
    let console = Pseudo(console, functions);
    drop((typed, printed));

    // SAFETY: an unnamed job with default security.
    let job = owned(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the structure and its size belong to the information class.
    check(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )
    })?;
    let tied: HANDLE = job.as_raw_handle();
    let mut attributes = Attributes::new(2)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &tied)?;
    attributes.set_value(
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        console.0 as HANDLE,
        size_of::<HPCON>(),
    )?;
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            lpDesktop: if token.is_some() {
                desktop.as_mut_ptr()
            } else {
                ptr::null_mut()
            },
            // Empty standard handles, so the shell takes the console's and never the service's.
            dwFlags: STARTF_USESTDHANDLES,
            ..Default::default()
        },
        lpAttributeList: attributes.list(),
    };
    let mut information = PROCESS_INFORMATION::default();
    let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    let block = environment
        .as_ref()
        .map_or(ptr::null_mut(), |block| block.0);
    // SAFETY: every buffer, the token, the environment and the attribute values outlive the
    // call, and no handle is inherited.
    check(unsafe {
        match token {
            Some(token) => CreateProcessAsUserW(
                token.as_raw_handle(),
                program.as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                flags,
                block,
                directory.as_ptr(),
                &startup.StartupInfo,
                &mut information,
            ),
            None => CreateProcessW(
                program.as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                flags,
                block,
                directory.as_ptr(),
                &startup.StartupInfo,
                &mut information,
            ),
        }
    })?;
    // SAFETY: the successful call returned two owned handles.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.hProcess),
            OwnedHandle::from_raw_handle(information.hThread),
        )
    };
    drop(thread);
    Ok(Console {
        output: Box::new(File::from(output)),
        input: Box::new(File::from(input)),
        control: Box::new(Held {
            console: Mutex::new(Some(console)),
            process,
            job,
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use windows_sys::Win32::{
        Security::{TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    use super::*;

    struct Trial {
        console: Console,
        seen: Arc<Mutex<String>>,
        reader: std::thread::JoinHandle<()>,
    }

    const SIZE: Size = Size {
        columns: 120,
        rows: 30,
    };

    impl Trial {
        fn new(mut console: Console) -> Self {
            let seen = Arc::new(Mutex::new(String::new()));
            let mut output = std::mem::replace(&mut console.output, Box::new(io::empty()));
            let text = seen.clone();
            let reader = std::thread::spawn(move || {
                let mut block = [0; 4096];
                while let Ok(length @ 1..) = output.read(&mut block) {
                    let part = String::from_utf8_lossy(&block[..length]);
                    text.lock().unwrap().push_str(&part);
                }
            });
            Self {
                console,
                seen,
                reader,
            }
        }
        fn shows(&self, expected: &str) {
            let until = Instant::now() + Duration::from_secs(60);
            while !self.seen.lock().unwrap().contains(expected) {
                assert!(
                    Instant::now() < until,
                    "{expected:?} is not in {:?}",
                    self.seen.lock().unwrap()
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        fn types(&mut self, text: &str) {
            self.console.input.write_all(text.as_bytes()).unwrap();
        }
        fn exit(&mut self) -> Option<i32> {
            let until = Instant::now() + Duration::from_secs(60);
            loop {
                if let Some(code) = self.console.control.exited().unwrap() {
                    return code;
                }
                assert!(Instant::now() < until, "the shell did not end");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        fn finish(mut self) {
            self.console.control.finish();
            self.reader.join().unwrap();
        }
    }

    fn service(shell: Language) -> Trial {
        let terminals = Terminals::new().unwrap();
        let offer = terminals
            .offers()
            .into_iter()
            .find(|offer| offer.program == Program::Shell(shell) && offer.run_as == RunAs::Service)
            .unwrap();
        assert!(offer.identity.contains('\\'));
        Trial::new(terminals.open(&offer, SIZE).unwrap())
    }

    #[test]
    fn a_shell_talks_back_resizes_and_returns_its_code() {
        let mut trial = service(Language::Cmd);
        trial.types("set /a 6*7*1000\r");
        trial.shows("42000");
        trial
            .console
            .control
            .resize(Size {
                columns: 101,
                rows: 40,
            })
            .unwrap();
        trial.types("mode con\r");
        trial.shows("101");
        trial.types("exit 9\r");
        assert_eq!(trial.exit(), Some(9));
        trial.finish();
    }

    #[test]
    fn closing_ends_what_the_shell_started() {
        let mut trial = service(Language::Cmd);
        trial.types("ping -n 300 127.0.0.1\r");
        trial.shows("127.0.0.1");
        let started = Instant::now();
        trial.finish();
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    /// The test's own user stands in for the signed-in one.
    #[test]
    fn a_users_shell_starts_in_their_profile() {
        let mut token = ptr::null_mut();
        // SAFETY: the pseudo handle is valid, and the output receives one owned token.
        check(unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_QUERY,
                &mut token,
            )
        })
        .unwrap();
        let token = owned(token).unwrap();
        let terminals = Terminals::new().unwrap();
        let (program, arguments) = terminals.shell(Language::Powershell51).unwrap();
        let system = terminals.windows.join("System32");
        let mut trial = Trial::new(open(Some(&token), &program, arguments, &system, SIZE).unwrap());
        trial.types("\"[$([Environment]::UserName)|$($PWD.Path)]\"\r");
        trial.shows(&format!(
            "[{}|{}]",
            std::env::var("USERNAME").unwrap(),
            std::env::var("USERPROFILE").unwrap()
        ));
        trial.types("exit 3\r");
        assert_eq!(trial.exit(), Some(3));
        trial.finish();
    }
}
