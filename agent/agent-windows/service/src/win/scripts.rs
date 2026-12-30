//! Scripts on Windows run as the service's own account, LocalSystem when installed. Each runs in
//! a job object, so whatever it started ends with it, also when the service itself goes away.

use std::{
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr,
    sync::atomic::AtomicBool,
};

use midas_agent_core::script::{
    Event, Exit, Job, Runner,
    process::{self, Shell, Tree},
};
use midas_protocol::script::Refusal;
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        SystemInformation::GetSystemWindowsDirectoryW,
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
        },
    },
};

pub struct Scripts {
    root: PathBuf,
    identity: String,
    windows: PathBuf,
}

/// The job object that holds the script and its children.
struct Tied(OwnedHandle);

impl Tree for Tied {
    fn kill(&self) {
        // SAFETY: this owner retains the job handle.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Scripts {
    pub fn new(root: PathBuf) -> io::Result<Self> {
        process::sweep(&root);
        Ok(Self {
            root,
            identity: account()?,
            windows: windows()?,
        })
    }

    /// The interpreter of a language at its fixed place, never looked up through `PATH`.
    fn shell(&self, language: &str) -> Option<Shell> {
        let system = self.windows.join("System32");
        let powershell = |program: PathBuf| {
            program.is_file().then(|| {
                format!(
                    "\"{}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File",
                    program.display()
                )
            })
        };
        let (runner, extension, prefix): (String, _, &'static [u8]) = match language {
            // Windows PowerShell reads a file without a byte order mark in the ANSI code page.
            "powershell51" => (
                powershell(system.join("WindowsPowerShell\\v1.0\\powershell.exe"))?,
                "ps1",
                b"\xef\xbb\xbf",
            ),
            "powershell7" => {
                let programs = std::env::var_os("ProgramFiles").map(PathBuf::from)?;
                (
                    powershell(programs.join("PowerShell\\7\\pwsh.exe"))?,
                    "ps1",
                    b"",
                )
            }
            "cmd" => ("call".into(), "cmd", b""),
            _ => return None,
        };
        let program = system.join("cmd.exe");
        Some(Shell {
            extension,
            prefix,
            // The console's code page decides what the interpreters write; set to UTF-8 first.
            command: Box::new(move |file| {
                let mut command = Command::new(&program);
                command.raw_arg(format!(
                    "/d /s /c \"chcp 65001 >nul & {runner} \"{}\"\"",
                    file.display()
                ));
                command
            }),
        })
    }
}

pub(super) fn windows() -> io::Result<PathBuf> {
    let mut path = vec![0u16; 1024];
    // SAFETY: the buffer has the stated writable capacity.
    let length = unsafe { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) };
    if length == 0 || length as usize >= path.len() {
        return Err(io::Error::last_os_error());
    }
    path.truncate(length as usize);
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&path)))
}

/// `DOMAIN\name` of the account this process runs as.
pub(super) fn account() -> io::Result<String> {
    let mut name = vec![0u16; 512];
    let mut length = name.len() as u32;
    // SAFETY: the buffer and its length are valid and writable.
    if !unsafe { GetUserNameExW(NameSamCompatible, name.as_mut_ptr(), &mut length) } {
        return Err(io::Error::last_os_error());
    }
    name.truncate(length as usize);
    String::from_utf16(&name).map_err(io::Error::other)
}

/// Starts the process suspended, ties it to its job and only then lets it run, so nothing it
/// starts can escape.
fn spawn(mut command: Command) -> io::Result<(Child, Box<dyn Tree>)> {
    // SAFETY: an unnamed job with default security and non-inheritable ownership.
    let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateJobObjectW returned one owned non-null handle.
    let job = Tied(unsafe { OwnedHandle::from_raw_handle(job) });
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: limits has exactly the structure and size selected by the information class.
    check(unsafe {
        SetInformationJobObject(
            job.0.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )
    })?;
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()?;
    // SAFETY: both handles stay owned for the call.
    let tied =
        check(unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) })
            .and_then(|()| resume(child.id()));
    if let Err(error) = tied {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, Box::new(job)))
}

/// Resumes the single thread of a process created suspended. Its id cannot be reused while the
/// caller holds the process.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: takes a snapshot owned by the returned handle.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful call returned one owned handle.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: entry names its own size and stays writable through the walk.
    let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while found != 0 {
        if entry.th32OwnerProcessID == process {
            // SAFETY: opens only the thread just listed for this process.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if thread.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the successful call returned one owned handle.
            let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
            // SAFETY: the thread handle is owned and allows resuming.
            if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            return Ok(());
        }
        // SAFETY: as above.
        found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    Err(io::Error::other("the script has no thread"))
}

/// The path goes into a command line, so characters `cmd.exe` interprets are refused.
fn plain(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|text| !text.contains(['"', '%', '^', '&', '|', '<', '>', '!']))
}

impl Runner for Scripts {
    fn identity(&self) -> String {
        self.identity.clone()
    }
    fn run(
        &self,
        job: &Job,
        stop: &AtomicBool,
        event: &(dyn Fn(Event<'_>) + Sync),
    ) -> Result<Exit, Refusal> {
        if !plain(&self.root) {
            return Err(Refusal::Failed);
        }
        let shell = self
            .shell(job.language.as_str())
            .ok_or(Refusal::Interpreter)?;
        process::run(&self.root, &shell, &spawn, job, stop, event)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };

    use midas_protocol::script::Ending;
    use midas_remote_auth::script::Language;

    use super::*;

    const VALUE: &str = "árvíztűrő %PATH% & \"x\" $(1)";

    struct Outcome {
        exit: Exit,
        output: String,
        errors: String,
    }

    fn run(
        language: Language,
        body: &str,
        timeout: Duration,
        stop: &AtomicBool,
    ) -> Result<Outcome, Refusal> {
        run_watched(language, body, timeout, stop, &|_| {})
    }

    /// Shows `watch` the output so far whenever more arrives.
    fn run_watched(
        language: Language,
        body: &str,
        timeout: Duration,
        stop: &AtomicBool,
        watch: &(dyn Fn(&[u8]) + Sync),
    ) -> Result<Outcome, Refusal> {
        let root = std::env::temp_dir().join(format!("midas-scripts-{}", uuid::Uuid::new_v4()));
        let scripts = Scripts::new(root.clone()).unwrap();
        let job = Job {
            run: uuid::Uuid::new_v4(),
            language,
            body: body.into(),
            parameters: vec![("Name".into(), VALUE.into())],
            timeout,
        };
        let seen = Mutex::new((Vec::new(), Vec::new()));
        let exit = scripts.run(&job, stop, &|event| {
            if let Event::Output { error, data } = event {
                let mut seen = seen.lock().unwrap();
                let part = if error { &mut seen.1 } else { &mut seen.0 };
                part.extend_from_slice(data);
                watch(&seen.0);
            }
        });
        let left = std::fs::read_dir(&root).map_or(0, |entries| entries.count());
        assert_eq!(left, 0, "nothing stays behind");
        let _ = std::fs::remove_dir_all(&root);
        let (output, errors) = seen.into_inner().unwrap();
        Ok(Outcome {
            exit: exit?,
            output: String::from_utf8(output).expect("UTF-8 output"),
            errors: String::from_utf8(errors).expect("UTF-8 output"),
        })
    }

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn the_account_is_named() {
        let name = account().unwrap();
        assert!(name.contains('\\'), "{name}");
    }

    #[test]
    fn windows_powershell_gets_parameters_and_returns_text_and_code() {
        let outcome = run(
            Language::Powershell51,
            "Write-Output $env:MIDAS_PARAM_Name\n[Console]::Error.WriteLine('gond ő')\nexit 7",
            LONG,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            (outcome.exit.ending, outcome.exit.code),
            (Ending::Exited, Some(7))
        );
        assert_eq!(
            outcome.output.trim_start_matches('\u{feff}').trim_end(),
            VALUE
        );
        assert_eq!(
            outcome.errors.trim_start_matches('\u{feff}').trim_end(),
            "gond ő"
        );
    }

    #[test]
    fn powershell_7_runs_where_it_is_installed() {
        let outcome = match run(
            Language::Powershell7,
            "Write-Output $env:MIDAS_PARAM_Name\nWrite-Output $PSVersionTable.PSVersion.Major\nexit 7",
            LONG,
            &AtomicBool::new(false),
        ) {
            Ok(outcome) => outcome,
            Err(refusal) => {
                assert_eq!(refusal, Refusal::Interpreter);
                println!("skipped: PowerShell 7 is not installed");
                return;
            }
        };
        assert_eq!(outcome.exit.code, Some(7), "{}", outcome.errors);
        let output = outcome.output.trim_start_matches('\u{feff}');
        assert_eq!(output.lines().collect::<Vec<_>>(), [VALUE, "7"]);
    }

    #[test]
    fn a_failing_powershell_script_does_not_look_successful() {
        let outcome = run(
            Language::Powershell51,
            "throw 'baj'",
            LONG,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(outcome.exit.code, Some(1), "{}", outcome.errors);
    }

    #[test]
    fn cmd_runs_a_batch_file_and_returns_its_code() {
        let outcome = run(
            Language::Cmd,
            "@echo off\r\necho kész ő\r\nexit /b 3\r\n",
            LONG,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(outcome.exit.code, Some(3));
        assert_eq!(outcome.output.trim_end(), "kész ő");
    }

    #[test]
    fn a_language_without_an_interpreter_is_refused() {
        let refused = run(Language::Bash, "id", LONG, &AtomicBool::new(false));
        assert_eq!(refused.err(), Some(Refusal::Interpreter));
    }

    #[test]
    fn a_script_ends_with_everything_it_started() {
        // Stopped once the child runs, however long PowerShell takes to start.
        let stop = AtomicBool::new(false);
        let outcome = run_watched(
            Language::Powershell51,
            "$p = Start-Process ping -ArgumentList '-n','300','127.0.0.1' -PassThru -WindowStyle Hidden\nWrite-Output $p.Id\nStart-Sleep 300",
            LONG,
            &stop,
            &|output| {
                if output.ends_with(b"\n") {
                    stop.store(true, Ordering::Release);
                }
            },
        )
        .unwrap();
        assert_eq!(
            (outcome.exit.ending, outcome.exit.code),
            (Ending::Cancelled, None)
        );
        let pid: u32 = outcome
            .output
            .trim_start_matches('\u{feff}')
            .trim()
            .parse()
            .expect("the child's id");
        let listed = Command::new("tasklist")
            .args(["/fi", &format!("PID eq {pid}"), "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let listed = String::from_utf8_lossy(&listed.stdout).to_lowercase();
        assert!(!listed.contains("ping.exe"), "{listed}");
    }

    #[test]
    fn a_script_ends_at_its_time_limit() {
        let started = Instant::now();
        let outcome = run(
            Language::Powershell51,
            "Start-Sleep 300",
            Duration::from_secs(2),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            (outcome.exit.ending, outcome.exit.code),
            (Ending::TimedOut, None)
        );
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_request_to_stop_ends_the_script() {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                stop.store(true, Ordering::Release);
            });
            let outcome = run(Language::Powershell51, "Start-Sleep 300", LONG, &stop).unwrap();
            assert_eq!(outcome.exit.ending, Ending::Cancelled);
        });
    }
}
