//! One of the agent's own scripts in the session of a signed-in user, with that user's ordinary
//! token: none of the service's rights reach it. The script is fixed text of this program and
//! nothing from the server enters a command line.

use std::{
    io::{self, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr,
    sync::mpsc,
    time::Duration,
};

use base64::Engine;
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Pipes::CreatePipe,
        RemoteDesktop::WTSQueryUserToken,
        Threading::{
            CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

use super::wide;

/// Output still on its way when the script ended.
const DRAIN: Duration = Duration::from_secs(3);
const MAX_OUTPUT: u64 = 1024 * 1024;

pub(super) fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: callers pass a handle an API just handed over, exactly once.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The user's own environment, which holds their profile and module paths.
pub(super) struct Environment(pub(super) *mut core::ffi::c_void);

impl Environment {
    pub(super) fn of(token: &OwnedHandle) -> io::Result<Self> {
        let mut block = ptr::null_mut();
        // SAFETY: the token is owned; the block is an output, freed below.
        check(unsafe { CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 0) })?;
        Ok(Self(block))
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        // SAFETY: this owner frees the block CreateEnvironmentBlock returned, once.
        unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

/// Startup attributes; the values they point to must outlive this.
pub(super) struct Attributes(Vec<usize>);

impl Attributes {
    pub(super) fn new(count: u32) -> io::Result<Self> {
        let mut length = 0;
        // SAFETY: a null list only asks for the size.
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &mut length) };
        let mut words = vec![0usize; length.div_ceil(size_of::<usize>())];
        // SAFETY: the allocation is aligned and has the size just asked for.
        check(unsafe {
            InitializeProcThreadAttributeList(words.as_mut_ptr().cast(), count, 0, &mut length)
        })?;
        Ok(Self(words))
    }

    pub(super) fn list(&mut self) -> *mut core::ffi::c_void {
        self.0.as_mut_ptr().cast()
    }

    pub(super) fn set(&mut self, attribute: u32, value: &HANDLE) -> io::Result<()> {
        self.set_value(
            attribute,
            ptr::from_ref(value).cast_mut().cast(),
            size_of::<HANDLE>(),
        )
    }

    /// What `value` points to, or is, must stay valid as long as the list.
    pub(super) fn set_value(
        &mut self,
        attribute: u32,
        value: *mut core::ffi::c_void,
        size: usize,
    ) -> io::Result<()> {
        // SAFETY: the list is initialised; the caller keeps the value alive as long as the list.
        check(unsafe {
            UpdateProcThreadAttribute(
                self.0.as_mut_ptr().cast(),
                0,
                attribute as usize,
                value,
                size,
                ptr::null_mut(),
                ptr::null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: only an initialised list reaches this owner.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

/// Runs the script in the session's signed-in user's name and returns what it printed.
pub fn in_session(
    session: u32,
    windows: &Path,
    script: &str,
    limit: Duration,
) -> io::Result<String> {
    let mut token = ptr::null_mut();
    // SAFETY: the output receives one owned token. It is the user's ordinary, filtered token,
    // also when they are an administrator.
    check(unsafe { WTSQueryUserToken(session, &mut token) })?;
    with_token(&owned(token)?, windows, script, limit)
}

fn with_token(
    token: &OwnedHandle,
    windows: &Path,
    script: &str,
    limit: Duration,
) -> io::Result<String> {
    let program = windows.join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    let text =
        format!("[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n{script}");
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut command = wide(&format!(
        "\"{}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}",
        program.display()
    ));
    if command.len() > 32_000 {
        return Err(io::Error::other(
            "the script is too long for a command line",
        ));
    }
    let program = wide(&program.to_string_lossy());
    let directory = wide(&windows.join("System32").to_string_lossy());
    let mut desktop = wide("winsta0\\default");
    let environment = Environment::of(token)?;

    let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: both outputs are valid; neither handle is inheritable yet.
    check(unsafe { CreatePipe(&mut read, &mut write, ptr::null(), 0) })?;
    let (read, write) = (owned(read)?, owned(write)?);
    // SAFETY: the owned write end becomes inheritable for the one process started below.
    check(unsafe {
        SetHandleInformation(
            write.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    })?;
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
    let (output, tied) = (write.as_raw_handle(), job.as_raw_handle());
    let mut attributes = Attributes::new(2)?;
    // The process gets this one handle and starts inside the job, so nothing escapes either.
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &output)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &tied)?;
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            lpDesktop: desktop.as_mut_ptr(),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: output,
            ..Default::default()
        },
        lpAttributeList: attributes.0.as_mut_ptr().cast(),
    };
    let mut information = PROCESS_INFORMATION::default();
    // SAFETY: every buffer, the token, the environment and the attribute values outlive the call.
    check(unsafe {
        CreateProcessAsUserW(
            token.as_raw_handle(),
            program.as_ptr(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            environment.0,
            directory.as_ptr(),
            &startup.StartupInfo,
            &mut information,
        )
    })?;
    let process = owned(information.hProcess)?;
    drop(owned(information.hThread)?);
    drop(attributes);
    drop(write);

    let (sender, received) = mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut pipe = std::fs::File::from(read).take(MAX_OUTPUT);
        let result = pipe.read_to_end(&mut output).map(|_| output);
        let _ = sender.send(result);
    });
    // SAFETY: the owned process handle allows waiting.
    let ended = unsafe { WaitForSingleObject(process.as_raw_handle(), limit.as_millis() as u32) };
    let failure = (ended != WAIT_OBJECT_0).then(io::Error::last_os_error);
    // SAFETY: the owned job ends the script and whatever it started, and closes their pipe ends.
    unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
    if ended == WAIT_TIMEOUT {
        return Err(io::Error::from(io::ErrorKind::TimedOut));
    }
    if let Some(error) = failure {
        return Err(error);
    }
    let output = received
        .recv_timeout(DRAIN)
        .map_err(|_| io::Error::other("the script's output never ended"))??;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows_sys::Win32::{
        Security::{TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    use super::*;

    /// The test's own user stands in for the signed-in one.
    fn run(script: &str, limit: Duration) -> io::Result<String> {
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
        let windows = std::env::var_os("SystemRoot").unwrap();
        with_token(&owned(token).unwrap(), Path::new(&windows), script, limit)
    }

    #[test]
    fn a_script_runs_as_the_user_with_their_environment() {
        let output = run(
            "Write-Output \"árvíz $([Environment]::UserName) $env:USERPROFILE\"",
            Duration::from_secs(60),
        )
        .unwrap();
        let expected = format!(
            "árvíz {} {}",
            std::env::var("USERNAME").unwrap(),
            std::env::var("USERPROFILE").unwrap()
        );
        assert_eq!(output.trim(), expected);
    }

    #[test]
    fn a_script_that_never_ends_is_stopped() {
        let started = Instant::now();
        let error = run("Start-Sleep 300", Duration::from_secs(2)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(30));
    }
}
