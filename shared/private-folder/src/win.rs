#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr,
    time::{SystemTime, UNIX_EPOCH},
};

use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_OWNER, ERROR_SUCCESS, LocalFree},
    Security::{
        ACL,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
        },
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        CreateDirectoryW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, READ_CONTROL, WRITE_DAC,
    },
};

/// Only the system and its administrators, also for everything inside.
pub const PRIVATE: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// The same, and users may see what the folder itself contains.
pub const VISIBLE: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;BU)";

const SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// A security descriptor made from its text, freed on drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(sddl: &str) -> io::Result<Self> {
        let text = wide(sddl.as_ref());
        let mut descriptor = ptr::null_mut();
        // SAFETY: the text ends with a zero and outlives the call; the output is valid.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if converted == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }

    fn dacl(&self) -> io::Result<*const ACL> {
        let (mut present, mut defaulted, mut dacl) = (0, 0, ptr::null_mut());
        // SAFETY: the descriptor is valid while it is owned here; the outputs are valid.
        let read =
            unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted) };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(dacl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the conversion documents LocalFree as its release, called once.
        unsafe { LocalFree(self.0) };
    }
}

/// The folder itself, never what a link in its place points to.
fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn owner(folder: &File) -> io::Result<String> {
    let (mut sid, mut descriptor): (PSID, PSECURITY_DESCRIPTOR) =
        (ptr::null_mut(), ptr::null_mut());
    // SAFETY: the handle allows reading its descriptor; the outputs are valid.
    let error = unsafe {
        GetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if error != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let _descriptor = Descriptor(descriptor);
    let mut text = ptr::null_mut();
    // SAFETY: the identifier lies in the descriptor held above; the output is freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut length = 0;
    // SAFETY: Windows ends the text with a zero, and it is freed once, after it was copied.
    let name = unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast::<c_void>());
        name
    };
    Ok(name)
}

fn restrict(folder: &File, descriptor: &Descriptor) -> io::Result<()> {
    let dacl = descriptor.dacl()?;
    // SAFETY: the handle allows changing the list, which outlives the call.
    let error = unsafe {
        SetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            dacl,
            ptr::null(),
        )
    };
    match error {
        ERROR_SUCCESS => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

fn create(path: &Path, descriptor: &Descriptor) -> io::Result<()> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let name = wide(path.as_os_str());
    // SAFETY: the name ends with a zero; the attributes and their descriptor outlive the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Creates the folder with these rights. One that is there already gets them when `again` says
/// so, and is refused with `PermissionDenied` when a stranger owns it or a link stands in its
/// place. The folder above has to be safe before.
pub fn claim(path: &Path, sddl: &str, again: bool) -> io::Result<()> {
    let descriptor = Descriptor::new(sddl)?;
    // Some administrators' folders would be their own; everybody else cannot give one away.
    let created = match create(path, &Descriptor::new(&format!("O:BA{sddl}"))?) {
        Err(error) if error.raw_os_error() == Some(ERROR_INVALID_OWNER as i32) => {
            create(path, &descriptor)
        }
        result => result,
    };
    match created {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        result => return result,
    }
    let folder = open(path)?;
    if !folder.metadata()?.file_type().is_dir() {
        return Err(refused(path, "is not a plain folder"));
    }
    let owner = owner(&folder)?;
    if ![SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER].contains(&owner.as_str()) {
        return Err(refused(path, &format!("belongs to {owner}")));
    }
    match again {
        true => restrict(&folder, &descriptor),
        false => Ok(()),
    }
}

fn refused(path: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} {why}, not to the administrators", path.display()),
    )
}

/// Renames what is in the way, without looking into it, and returns its new name.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".untrusted-{now:x}"));
    let aside = path.with_file_name(name);
    std::fs::rename(path, &aside)?;
    Ok(aside)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("midas-folder-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Everybody named in the list of who may do what.
    fn rights(path: &Path) -> String {
        let output = std::process::Command::new("icacls").arg(path).output();
        String::from_utf8_lossy(&output.unwrap().stdout).into_owned()
    }

    #[test]
    fn a_folder_counts_only_when_the_administrators_own_it() {
        let place = Place::new();
        let path = place.0.join("agent");
        // The folder of whoever runs this: an administrator on CI machines, a user elsewhere.
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("config.json"), "planted").unwrap();
        let ours =
            [SYSTEM, ADMINISTRATORS].contains(&owner(&open(&path).unwrap()).unwrap().as_str());
        let claimed = claim(&path, PRIVATE, true);
        assert_eq!(claimed.is_ok(), ours, "{claimed:?}");
        if ours {
            assert!(
                !rights(&path).contains("(I)"),
                "nothing is inherited any more"
            );
            return;
        }
        assert_eq!(claimed.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let aside = set_aside(&path).unwrap();
        assert!(!path.exists() && aside.join("config.json").exists());
        assert!(
            aside
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("agent.untrusted-")
        );
    }

    #[test]
    fn a_link_is_never_followed() {
        let place = Place::new();
        let (target, link) = (place.0.join("target"), place.0.join("link"));
        std::fs::create_dir(&target).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([&link, &target])
            .output()
            .unwrap();
        assert!(made.status.success());
        let before = rights(&target);
        assert_eq!(
            claim(&link, PRIVATE, true).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(rights(&target), before);
        let aside = set_aside(&link).unwrap();
        assert!(target.exists() && !link.exists() && aside.exists());
        std::fs::remove_dir(aside).unwrap();
    }

    #[test]
    fn descriptors_are_what_windows_understands() {
        for text in [PRIVATE, VISIBLE] {
            assert!(Descriptor::new(text).unwrap().dacl().is_ok());
        }
        assert!(Descriptor::new("nonsense").is_err());
    }
}
