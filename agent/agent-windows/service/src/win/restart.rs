//! Restarting Windows. Signed-in users get a system message in their own session, which a service
//! can show without a process there; the restart itself needs the shutdown privilege of the
//! service's account.

use std::{
    io, ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use midas_agent_core::restart::{Answer, Restarter};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID},
    Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    },
    System::{
        RemoteDesktop::{
            WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSEnumerateSessionsW,
            WTSFreeMemory, WTSSendMessageW,
        },
        Shutdown::{
            InitiateSystemShutdownExW, SHTDN_REASON_FLAG_PLANNED,
            SHTDN_REASON_MAJOR_OPERATINGSYSTEM, SHTDN_REASON_MINOR_RECONFIG,
        },
        SystemInformation::GetTickCount64,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
    UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    },
};

const CHECK: Duration = Duration::from_millis(250);

pub struct Windows;

/// Seconds since Windows started.
pub fn uptime() -> Option<u64> {
    // SAFETY: takes no arguments and cannot fail.
    Some(unsafe { GetTickCount64() } / 1000)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Sessions with a user at a connected desktop.
pub(super) fn active() -> Vec<u32> {
    let mut sessions: *mut WTS_SESSION_INFOW = ptr::null_mut();
    let mut count = 0;
    // SAFETY: both out parameters are valid; the returned array is freed below.
    let listed = unsafe {
        WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut sessions, &mut count)
    };
    if listed == 0 || sessions.is_null() {
        return Vec::new();
    }
    // SAFETY: WTS returned `count` complete entries.
    let ids = unsafe { std::slice::from_raw_parts(sessions, count as usize) }
        .iter()
        .filter(|session| session.State == WTSActive && session.SessionId != 0)
        .map(|session| session.SessionId)
        .collect();
    // SAFETY: allocated by WTSEnumerateSessionsW and not used after this.
    unsafe { WTSFreeMemory(sessions.cast()) };
    ids
}

fn message(notice: Duration, may_postpone: bool) -> String {
    let minutes = notice.as_secs().div_ceil(60);
    let (hu, en) = if may_postpone {
        (
            "Elhalasztja az újraindítást?",
            "Do you want to postpone the restart?",
        )
    } else {
        (
            "Az újraindítás nem halasztható tovább.",
            "The restart cannot be postponed any more.",
        )
    };
    format!(
        "A rendszergazda {minutes} percen belül újraindítja ezt a számítógépet. Mentse el a munkáját. {hu}\n\nYour administrator restarts this computer within {minutes} minutes. Save your work. {en}"
    )
}

/// Shows the message in one session and returns whether the user asked for later. Blocks until
/// the user answers or the notice ends.
fn ask(session: u32, text: &[u16], notice: Duration, may_postpone: bool) -> bool {
    let title = wide("MIDAS");
    let style = MB_ICONWARNING
        | MB_SETFOREGROUND
        | if may_postpone {
            MB_YESNO | MB_DEFBUTTON2
        } else {
            MB_OK
        };
    let mut response = 0;
    // SAFETY: both texts outlive the call, and their lengths are in bytes without the terminator.
    let shown = unsafe {
        WTSSendMessageW(
            WTS_CURRENT_SERVER_HANDLE,
            session,
            title.as_ptr(),
            ((title.len() - 1) * 2) as u32,
            text.as_ptr(),
            ((text.len() - 1) * 2) as u32,
            style,
            notice.as_secs() as u32,
            &mut response,
            1,
        )
    };
    shown != 0 && may_postpone && response == IDYES
}

impl Restarter for Windows {
    fn warn(&self, notice: Duration, may_postpone: bool, stop: &AtomicBool) -> Answer {
        let sessions = active();
        if sessions.is_empty() {
            return Answer::Proceed;
        }
        let text = wide(&message(notice, may_postpone));
        let (sender, answers) = mpsc::channel();
        for session in sessions {
            let (sender, text) = (sender.clone(), text.clone());
            std::thread::spawn(move || {
                let _ = sender.send(ask(session, &text, notice, may_postpone));
            });
        }
        drop(sender);
        // Reading the message does not shorten the notice; only asking for later ends it.
        let end = Instant::now() + notice;
        while !stop.load(Ordering::Acquire) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match answers.recv_timeout(left.min(CHECK)) {
                Ok(true) => return Answer::Postpone,
                Ok(false) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(left.min(CHECK)),
            }
        }
        Answer::Proceed
    }

    fn restart(&self) -> io::Result<()> {
        allow_shutdown()?;
        // SAFETY: a null machine is this one, and no message is given.
        let accepted = unsafe {
            InitiateSystemShutdownExW(
                ptr::null(),
                ptr::null(),
                0,
                1,
                1,
                SHTDN_REASON_MAJOR_OPERATINGSYSTEM
                    | SHTDN_REASON_MINOR_RECONFIG
                    | SHTDN_REASON_FLAG_PLANNED,
            )
        };
        if accepted == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Enables the shutdown privilege, which the account holds but which is off by default.
fn allow_shutdown() -> io::Result<()> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: the pseudo handle is always valid, and `token` receives an owned handle.
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut luid = LUID::default();
    // SAFETY: `luid` is writable; the constant is a terminated string.
    let mut result =
        if unsafe { LookupPrivilegeValueW(ptr::null(), SE_SHUTDOWN_NAME, &mut luid) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
    if result.is_ok() {
        let wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // SAFETY: the token allows adjusting, and the previous state is not requested.
        let adjusted = unsafe {
            AdjustTokenPrivileges(token, 0, &wanted, 0, ptr::null_mut(), ptr::null_mut())
        };
        // SAFETY: reads the calling thread's last error; success can still mean "not held".
        let error = unsafe { GetLastError() };
        if adjusted == 0 || error == ERROR_NOT_ALL_ASSIGNED {
            result = Err(io::Error::from_raw_os_error(error as i32));
        }
    }
    // SAFETY: the owned token handle is closed once.
    unsafe { CloseHandle(token) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // `restart` is never called in a test: it would restart the machine.

    #[test]
    fn the_message_says_when_and_whether_it_can_wait() {
        let text = message(Duration::from_secs(301), true);
        assert!(text.contains("6 percen belül") && text.contains("within 6 minutes"));
        assert!(text.contains("Elhalasztja"));
        assert!(!message(Duration::from_secs(60), false).contains("Elhalasztja"));
    }
}
