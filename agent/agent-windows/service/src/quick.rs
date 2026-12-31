//! Support without installation. It is started by hand, by somebody who is on the phone.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    // Only for servers with a private root, and for trials: `--ca root.pem`.
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let ca = match arguments.as_slice() {
        [name, path] if name == "--ca" => Some(std::path::PathBuf::from(path)),
        _ => None,
    };
    match midas_agent_windows::win::quick::run(ca.as_deref()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("midas-quick runs on Windows only");
    std::process::ExitCode::from(2)
}
