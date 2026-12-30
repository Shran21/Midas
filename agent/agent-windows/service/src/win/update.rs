//! Replaces this agent with a newer one through the Windows Installer, and has a scheduled task
//! put the old one back unless the new one proves itself.

use std::{
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use midas_agent_core::update::{RETRY, System, Updates, spoken};
use midas_release::{Platform, Version};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
};

use super::{packages, scripts};

const TASK: &str = r"\MIDAS\Agent return";
/// A copy of the old program, because the one in the program folder is exchanged.
const RETURN: &str = "return.exe";
/// The name on the publisher's certificate, for builds that know it.
const SIGNER: Option<&str> = option_env!("MIDAS_RELEASE_SIGNER");

pub struct Installer {
    folder: PathBuf,
}

/// Nothing when this program was built without a publisher's key.
pub fn open(folder: PathBuf) -> io::Result<Option<Arc<Updates>>> {
    let publishers = midas_release::publishers();
    if publishers.is_empty() {
        return Ok(None);
    }
    let current: Version = env!("CARGO_PKG_VERSION")
        .parse()
        .map_err(io::Error::other)?;
    let system = Arc::new(Installer {
        folder: folder.clone(),
    });
    Updates::open(folder, publishers, current, system).map(|updates| Some(Arc::new(updates)))
}

/// What the scheduled task runs, from the folder of the updates itself.
pub fn undo() -> io::Result<()> {
    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or(io::ErrorKind::NotFound)?;
    match open(folder.to_path_buf())? {
        Some(updates) => updates.undo(),
        None => Err(io::Error::other("this program has no publisher's key")),
    }
}

fn system(program: &str) -> io::Result<Command> {
    let mut command = Command::new(scripts::windows()?.join("System32").join(program));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

/// Seconds since the epoch as the task scheduler reads them, in UTC.
fn stamp(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Counted from March 1st of the year 0, so that a leap day is the last one of its year.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

fn task(program: &Path, at: &str) -> String {
    let program = program.to_string_lossy().replace('&', "&amp;");
    let minutes = RETRY.as_secs() / 60;
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Puts the previous MIDAS agent back</Description></RegistrationInfo>
  <Triggers><TimeTrigger><Repetition><Interval>PT{minutes}M</Interval></Repetition><StartBoundary>{at}</StartBoundary></TimeTrigger></Triggers>
  <Principals>
    <Principal id="System"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT1H</ExecutionTimeLimit>
  </Settings>
  <Actions Context="System">
    <Exec><Command>{program}</Command><Arguments>update-return</Arguments></Exec>
  </Actions>
</Task>
"#
    )
}

impl System for Installer {
    fn platform(&self) -> Platform {
        Platform::Windows
    }

    fn trusted(&self, file: &Path) -> bool {
        match packages::signer(file) {
            Ok(name) if SIGNER.is_none_or(|signer| signer == name) => true,
            Ok(name) => {
                tracing::error!(signer = %name, "the release is signed by somebody else");
                false
            }
            Err(code) => {
                tracing::error!(code, "Windows does not trust the release");
                false
            }
        }
    }

    fn installed(&self) -> Option<Version> {
        let program =
            PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"MIDAS\Agent\midas-agent.exe");
        let output = Command::new(program)
            .arg("--version")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        spoken(&output.stdout)
    }

    fn arm(&self, after: Duration) -> io::Result<()> {
        let program = self.folder.join(RETURN);
        std::fs::copy(std::env::current_exe()?, &program)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let file = self.folder.join("task.xml");
        let text = task(&program, &stamp((now + after).as_secs()));
        // The task scheduler wants UTF-16 with its mark.
        let bytes: Vec<u8> = std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&file, bytes)?;
        let status = system("schtasks.exe")?
            .args(["/create", "/tn", TASK, "/f", "/xml"])
            .arg(&file)
            .status();
        let _ = std::fs::remove_file(&file);
        match status?.success() {
            true => Ok(()),
            false => Err(io::Error::other("the task could not be created")),
        }
    }

    fn disarm(&self) {
        let _ = system("schtasks.exe")
            .and_then(|mut tool| tool.args(["/delete", "/tn", TASK, "/f"]).status());
        let _ = std::fs::remove_file(self.folder.join(RETURN));
    }

    fn install(&self, file: &Path, back: bool) -> io::Result<()> {
        let mut command = system("msiexec.exe")?;
        command
            .arg("/i")
            .arg(file)
            .args(["/qn", "/norestart", "REBOOT=ReallySuppress", "/l*v"])
            .arg(self.folder.join("install.log"));
        if back {
            // The newer files are there when the installer decides what it has to copy.
            command.args(["MIDAS_RETURN=1", "REINSTALLMODE=amus"]);
        }
        // It outlives this service, which it stops.
        command
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_the_return_is_a_calendar_date() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_798_640_784, "2026-12-30T14:26:24Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(stamp(seconds), text);
        }
        let text = task(Path::new(r"C:\A & B\return.exe"), "2026-12-31T00:00:00Z");
        assert!(text.contains(r"<Command>C:\A &amp; B\return.exe</Command>"));
    }

    #[test]
    fn an_installer_windows_does_not_trust_is_refused() {
        let installer = Installer {
            folder: std::env::temp_dir(),
        };
        assert!(!installer.trusted(&std::env::current_exe().unwrap()));
    }
}
