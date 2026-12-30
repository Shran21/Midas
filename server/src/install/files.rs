use std::{io::Write, path::Path};

/// Replaces a file as a whole; it is private to root until its owner is set.
pub fn write(path: &Path, bytes: &[u8], mode: u32, owner: &str) -> Result<(), String> {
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
    permit(&fresh, mode, owner)?;
    std::fs::rename(&fresh, path).map_err(failed)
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

pub fn directory(path: &Path, mode: u32, owner: &str) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|error| format!("{} cannot be created: {error}", path.display()))?;
    permit(path, mode, owner)
}

#[cfg(unix)]
fn permit(path: &Path, mode: u32, owner: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    super::run("chown", &[owner, &path.to_string_lossy()], None)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(not(unix))]
fn permit(_: &Path, _: u32, _: &str) -> Result<(), String> {
    Ok(())
}
