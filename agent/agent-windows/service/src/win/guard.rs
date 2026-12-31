//! Watches the user's desktop for sign-in surfaces while a session is recorded. It says "clean"
//! only after it has looked; when it cannot look, it says nothing, and the recorder stops keeping
//! pictures by itself.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::sync::mpsc;
use windows::Win32::{
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::{CUIAutomation, IUIAutomation},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM},
    Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel,
    },
    System::{
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop,
            UOI_NAME,
        },
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
    UI::WindowsAndMessaging::{
        ES_PASSWORD, EnumChildWindows, EnumWindows, GWL_STYLE, GetClassNameW, GetForegroundWindow,
        GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible,
    },
};

/// How often the desktop is looked at; well within the recorder's limits.
const LOOK: Duration = Duration::from_millis(250);

/// Windows' own prompts for a password, a PIN or a permission, wherever they show.
const PROMPTS: [&str; 4] = [
    "credentialuibroker.exe",
    "consent.exe",
    "logonui.exe",
    "lockapp.exe",
];
const PROMPT_CLASS: &str = "Credential Dialog Xaml Host";

struct Process(HANDLE);

impl Process {
    fn open(id: u32) -> Option<Self> {
        // SAFETY: a plain open; the handle is closed on drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn name(&self) -> Option<String> {
        let mut text = [0u16; 1024];
        let mut length = text.len() as u32;
        // SAFETY: the handle is open and the buffer has the stated length.
        if unsafe { QueryFullProcessImageNameW(self.0, 0, text.as_mut_ptr(), &mut length) } == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&text[..length as usize]);
        path.rsplit('\\').next().map(str::to_ascii_lowercase)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the process handle is valid and the output is checked.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    // Aligned for the structure at its start.
    let mut buffer = [0u64; 16];
    let mut length = 0;
    // SAFETY: the token is open, the buffer has the stated length, and the label's identifier
    // lies within the buffer as long as the call succeeded.
    unsafe {
        let read = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        CloseHandle(token);
        if read == 0 {
            return None;
        }
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let count = *GetSidSubAuthorityCount(sid);
        (count > 0).then(|| *GetSidSubAuthority(sid, u32::from(count) - 1))
    }
}

/// Whether the user's ordinary desktop is the one that shows.
fn ordinary_desktop() -> bool {
    // SAFETY: the desktop is checked, asked for its name with a buffer of the stated length, and
    // closed.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let mut name = [0u16; 64];
        let mut length = 0;
        let read = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut length,
        );
        CloseDesktop(desktop);
        let end = name.iter().position(|unit| *unit == 0).unwrap_or(0);
        read != 0 && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("default")
    }
}

fn class(window: HWND) -> String {
    let mut text = [0u16; 128];
    // SAFETY: the buffer has the stated length; a window that is gone gives nothing.
    let length = unsafe { GetClassNameW(window, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or(0)])
}

fn owner(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: the output is valid; a window that is gone leaves zero.
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process
}

/// Stops at the first visible password field. `found` is a `bool`.
unsafe extern "system" fn child(window: HWND, found: LPARAM) -> i32 {
    // SAFETY: plain questions about a window.
    let (visible, style) = unsafe {
        (
            IsWindowVisible(window) != 0,
            GetWindowLongW(window, GWL_STYLE),
        )
    };
    // The style means something else for other kinds of windows.
    if visible && style & ES_PASSWORD != 0 && class(window).to_ascii_lowercase().contains("edit") {
        // SAFETY: `found` points to the caller's `bool` for the whole enumeration.
        unsafe { *(found as *mut bool) = true };
        return 0;
    }
    1
}

struct Seen {
    windows: Vec<HWND>,
}

unsafe extern "system" fn top(window: HWND, seen: LPARAM) -> i32 {
    // SAFETY: `seen` points to the caller's `Seen` for the whole enumeration.
    unsafe {
        if IsWindowVisible(window) != 0 {
            (*(seen as *mut Seen)).windows.push(window);
        }
    }
    1
}

/// Whether a window of the desktop is, or holds, a known place for a password.
fn prompt_shows() -> io::Result<bool> {
    let mut seen = Seen {
        windows: Vec::new(),
    };
    // SAFETY: `seen` outlives the enumeration, which is synchronous.
    if unsafe { EnumWindows(Some(top), &raw mut seen as LPARAM) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut asked: Vec<(u32, bool)> = Vec::new();
    for window in seen.windows {
        if class(window) == PROMPT_CLASS {
            return Ok(true);
        }
        let id = owner(window);
        let known = asked.iter().find(|(one, _)| *one == id).map(|(_, is)| *is);
        let prompt = known.unwrap_or_else(|| {
            let is = Process::open(id)
                .and_then(|process| process.name())
                .is_some_and(|name| PROMPTS.contains(&name.as_str()));
            asked.push((id, is));
            is
        });
        if prompt {
            return Ok(true);
        }
        let mut found = false;
        // SAFETY: `found` outlives the enumeration, which is synchronous.
        unsafe { EnumChildWindows(window, Some(child), &raw mut found as LPARAM) };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the window in front runs with more rights than this process, which then cannot see
/// what is in it.
fn beyond_reach(own: u32) -> bool {
    // SAFETY: a plain query.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return false;
    }
    Process::open(owner(window))
        .and_then(|process| integrity(process.0))
        .is_none_or(|level| level > own)
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the matching initialization succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

struct Watch {
    automation: IUIAutomation,
    own: u32,
    _com: Com,
}

impl Watch {
    fn new() -> io::Result<Self> {
        // SAFETY: balanced by `Com` on the same thread; the pseudo handle needs no closing.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(io::Error::other)?;
            let com = Com;
            Ok(Self {
                automation: CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                    .map_err(io::Error::other)?,
                own: integrity(GetCurrentProcess())
                    .ok_or_else(|| io::Error::other("own rights not readable"))?,
                _com: com,
            })
        }
    }

    /// Whether nothing on the desktop asks for a password; an error when that is unknown.
    fn clean(&self) -> io::Result<bool> {
        if !ordinary_desktop() || beyond_reach(self.own) || prompt_shows()? {
            return Ok(false);
        }
        // Browsers and newer programs draw their fields themselves and only tell about them.
        // SAFETY: documented calls on a live object.
        let password = unsafe {
            self.automation
                .GetFocusedElement()
                .and_then(|element| element.CurrentIsPassword())
        }
        .map_err(io::Error::other)?;
        Ok(!password.as_bool())
    }
}

/// Watches until it is dropped.
pub struct Guard(Arc<AtomicBool>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Sends what it sees, every time it has looked.
pub fn watch(out: mpsc::Sender<bool>) -> Guard {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let watch = match Watch::new() {
            Ok(watch) => watch,
            Err(error) => {
                tracing::warn!(%error, "the desktop cannot be watched; nothing is recorded");
                return;
            }
        };
        while !stopped.load(Ordering::Acquire) {
            match watch.clean() {
                Ok(clean) => {
                    // An old word may be lost, but never the word that something has to stay out.
                    let sent = if clean {
                        !matches!(
                            out.try_send(clean),
                            Err(mpsc::error::TrySendError::Closed(_))
                        )
                    } else {
                        out.blocking_send(clean).is_ok()
                    };
                    if !sent {
                        return;
                    }
                }
                Err(error) => tracing::debug!(%error, "the desktop could not be judged"),
            }
            std::thread::sleep(LOOK);
        }
    });
    Guard(stop)
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WS_CHILD, WS_POPUP,
        WS_VISIBLE,
    };

    use super::*;
    use crate::win::wide;

    /// The password field of an ordinary dialog, in a window that never takes the focus.
    #[test]
    fn a_visible_password_field_is_seen_and_a_hidden_one_is_not() {
        let class = wide("Static");
        let edit = wide("Edit");
        let text = wide("MIDAS test");
        // SAFETY: standard classes; the texts outlive the calls and the window is destroyed.
        unsafe {
            let window = CreateWindowExW(
                0x0800_0000 | 0x80, // no activation, no task bar button
                class.as_ptr(),
                text.as_ptr(),
                WS_POPUP,
                0,
                0,
                40,
                20,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let field = CreateWindowExW(
                0,
                edit.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | ES_PASSWORD as u32,
                0,
                0,
                40,
                20,
                window,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!field.is_null());
            let holds = || {
                let mut found = false;
                EnumChildWindows(window, Some(child), &raw mut found as LPARAM);
                found
            };
            assert!(!holds(), "its window is hidden");
            ShowWindow(window, SW_SHOWNOACTIVATE);
            assert!(holds());
            assert!(prompt_shows().unwrap());
            ShowWindow(window, SW_HIDE);
            assert!(!holds());
            DestroyWindow(window);
        }
    }

    #[test]
    fn own_rights_are_known_and_the_guard_stops() {
        // SAFETY: the pseudo handle of this process.
        let own = integrity(unsafe { GetCurrentProcess() }).unwrap();
        assert!((0x1000..=0x4000).contains(&own), "{own:#x}");
        let (sender, mut words) = mpsc::channel(4);
        let guard = watch(sender);
        std::thread::sleep(Duration::from_millis(700));
        drop(guard);
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !matches!(
            words.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected)
        ) {
            assert!(std::time::Instant::now() < until, "the thread goes on");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
