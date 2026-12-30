use std::{io::Write, path::Path};

use super::{Access, system};

/// Replaces a file as a whole; it is private to the administrators until its owner is set.
pub fn write(path: &Path, bytes: &[u8], access: Access) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{} cannot be written: {error}", path.display());
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let fresh = path.with_file_name(name);
    match std::fs::remove_file(&fresh) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(failed(error)),
        _ => {}
    }
    let mut file = private(&fresh).map_err(failed)?;
    file.write_all(bytes).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    system::permit(&fresh, false, access)?;
    std::fs::rename(&fresh, path).map_err(failed)
}

/// Copies a file that may be large, with the same care.
pub fn take(from: &Path, to: &Path, access: Access) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{} cannot be written: {error}", to.display());
    let mut source = std::fs::File::open(from).map_err(failed)?;
    let mut name = to.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let fresh = to.with_file_name(name);
    let _ = std::fs::remove_file(&fresh);
    let mut file = private(&fresh).map_err(failed)?;
    std::io::copy(&mut source, &mut file).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    system::permit(&fresh, false, access)?;
    std::fs::rename(&fresh, to).map_err(failed)
}

/// A new file only this account can read.
pub fn private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub fn directory(path: &Path, access: Access) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|error| format!("{} cannot be created: {error}", path.display()))?;
    system::permit(path, true, access)
}
