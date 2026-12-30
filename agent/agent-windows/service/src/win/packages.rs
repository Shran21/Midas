//! Installing MSI and EXE packages with the service's account. A file runs only when Windows
//! trusts its signature and the signer is the one the package names, unless the operator
//! expressly allowed an unsigned file.

use std::{
    ffi::c_void,
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    ptr,
    time::{Duration, Instant},
};

use midas_agent_core::packages::Installer;
use midas_protocol::patches::{Format, Outcome, Package};
use windows_sys::Win32::Security::{
    Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW},
    WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_WHOLECHAIN,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
        WTHelperProvDataFromStateData, WinVerifyTrust,
    },
};

use super::{inventory, wide};

/// An installer that waits for an answer nobody gives would wait forever.
const LIMIT: Duration = Duration::from_secs(2 * 3600);
const POLL: Duration = Duration::from_millis(500);
const SUCCESS: i32 = 0;
const RESTART_STARTED: i32 = 1641;
const RESTART_REQUIRED: i32 = 3010;
const ANOTHER_INSTALLATION: i32 = 1618;

pub struct Packages;

/// The name of whoever validly signed the file, or the error of the verification.
pub(super) fn signer(file: &Path) -> Result<String, i32> {
    let path = wide(&file.to_string_lossy());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: every structure outlives both calls, and the state is closed below.
    let verified = unsafe {
        WinVerifyTrust(
            ptr::null_mut(),
            &mut action,
            ptr::from_mut(&mut data).cast::<c_void>(),
        )
    };
    let name = if verified == 0 { chain(&data) } else { None };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: closes the state the verification above opened.
    unsafe {
        WinVerifyTrust(
            ptr::null_mut(),
            &mut action,
            ptr::from_mut(&mut data).cast::<c_void>(),
        );
    }
    if verified != 0 {
        return Err(verified);
    }
    name.ok_or(0)
}

/// The subject of the signing certificate in an open verification state.
fn chain(data: &WINTRUST_DATA) -> Option<String> {
    // SAFETY: the state is open; the returned pointers belong to it and are only read here.
    unsafe {
        let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
            return None;
        }
        let certificate = (*(*signer).pasCertChain).pCert;
        let mut name = [0u16; 512];
        let length = CertGetNameStringW(
            certificate,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            ptr::null(),
            name.as_mut_ptr(),
            name.len() as u32,
        );
        (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
    }
}

/// `NAME=value` as msiexec reads it, with the value in quotes of its own.
fn property(argument: &str) -> Option<String> {
    let (name, value) = argument.split_once('=')?;
    let valid = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'.');
    valid.then(|| format!("{name}=\"{}\"", value.replace('"', "\"\"")))
}

fn command(package: &Package, file: &Path) -> io::Result<Command> {
    if package.format() == Format::Exe {
        let mut command = Command::new(file);
        command.args(&package.arguments);
        return Ok(command);
    }
    let mut command = Command::new(super::scripts::windows()?.join("System32\\msiexec.exe"));
    command
        .arg("/i")
        .arg(file)
        .args(["/qn", "/norestart", "REBOOT=ReallySuppress"]);
    for argument in &package.arguments {
        command.raw_arg(
            property(argument)
                .ok_or_else(|| io::Error::other("not a Windows Installer property"))?,
        );
    }
    Ok(command)
}

/// Runs the installer to its end and returns its exit code.
fn run(mut command: Command, limit: Duration) -> io::Result<i32> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(-1));
        }
        if started.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(POLL);
    }
}

fn outcome(code: i32, success: &[i32]) -> (Outcome, i32, bool) {
    match code {
        SUCCESS => (Outcome::Installed, code, false),
        RESTART_REQUIRED | RESTART_STARTED => (Outcome::Installed, code, true),
        ANOTHER_INSTALLATION => (Outcome::Busy, code, false),
        _ if success.contains(&code) => (Outcome::Installed, code, false),
        _ => (Outcome::Failed, code, false),
    }
}

impl Installer for Packages {
    fn installed(&self, package: &Package) -> bool {
        if package.product_code.is_empty() {
            inventory::has_program(&package.detect_name, &package.detect_version)
        } else {
            inventory::has_product(&package.product_code)
        }
    }

    fn install(&self, package: &Package, file: &Path) -> (Outcome, i32, bool) {
        if !package.signer.is_empty() {
            match signer(file) {
                Ok(name) if name == package.signer => {}
                Ok(name) => {
                    tracing::error!(package = %package.name, signer = %name, "signed by somebody else");
                    return (Outcome::Signature, 0, false);
                }
                Err(code) => {
                    tracing::error!(package = %package.name, code, "signature not trusted");
                    return (Outcome::Signature, code, false);
                }
            }
        }
        match command(package, file).and_then(|command| run(command, LIMIT)) {
            Ok(code) => {
                tracing::info!(package = %package.name, code, "installer ended");
                outcome(code, &package.success_codes)
            }
            Err(error) => {
                tracing::error!(package = %package.name, %error, "installer did not finish");
                (Outcome::Failed, error.raw_os_error().unwrap_or(-1), false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(name: &str) -> std::path::PathBuf {
        super::super::scripts::windows()
            .unwrap()
            .join("System32")
            .join(name)
    }

    #[test]
    fn an_unsigned_or_changed_file_has_no_signer() {
        let path = std::env::temp_dir().join(format!("midas-package-{}.exe", uuid::Uuid::new_v4()));
        // This test program itself carries no signature.
        std::fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        assert!(signer(&path).is_err());
        let package = Package {
            signer: "Somebody".into(),
            format: Format::Exe as i32,
            ..Package::default()
        };
        assert_eq!(Packages.install(&package, &path).0, Outcome::Signature);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn exit_codes_are_kept_and_named() {
        let package = |code: &str, success: Vec<i32>| Package {
            format: Format::Exe as i32,
            arguments: vec!["/d".into(), "/c".into(), format!("exit {code}")],
            success_codes: success,
            ..Package::default()
        };
        let cmd = system("cmd.exe");
        for (code, success, expected) in [
            ("0", vec![], (Outcome::Installed, 0, false)),
            ("3010", vec![], (Outcome::Installed, 3010, true)),
            ("1618", vec![], (Outcome::Busy, 1618, false)),
            ("1603", vec![], (Outcome::Failed, 1603, false)),
            ("5", vec![5], (Outcome::Installed, 5, false)),
        ] {
            assert_eq!(Packages.install(&package(code, success), &cmd), expected);
        }
    }

    #[test]
    fn msi_arguments_are_properties_only() {
        assert_eq!(
            property("INSTALLDIR=C:\\Program Files\\X").as_deref(),
            Some("INSTALLDIR=\"C:\\Program Files\\X\"")
        );
        assert_eq!(
            property("A=say \"hi\"").as_deref(),
            Some("A=\"say \"\"hi\"\"\"")
        );
        for refused in ["/x", "lower=1", "=1", "TRANSFORMS", "A B=1"] {
            assert_eq!(property(refused), None, "{refused}");
        }
    }

    #[test]
    fn an_installer_that_never_ends_is_stopped() {
        let mut command = Command::new(system("ping.exe"));
        command.args(["-n", "300", "127.0.0.1"]);
        let error = run(command, Duration::from_millis(600)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
