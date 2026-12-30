//! What this computer tells before it joins a domain. It only reads local settings and asks DNS
//! for a domain controller.

use std::{net::IpAddr, ptr};

use midas_agent_core::domain::{Local, Target};
use midas_protocol::domain::{Checked, Membership};
use windows_sys::Win32::{
    NetworkManagement::NetManagement::{
        NETSETUP_JOIN_STATUS, NetApiBufferFree, NetGetJoinInformation, NetSetupDomainName,
        NetSetupUnjoined, NetSetupWorkgroupName,
    },
    Networking::ActiveDirectory::{
        DOMAIN_CONTROLLER_INFOW, DS_DIRECTORY_SERVICE_REQUIRED, DS_FORCE_REDISCOVERY,
        DS_IS_DNS_NAME, DS_RETURN_DNS_NAME, DsGetDcNameW,
    },
    System::SystemInformation::{ComputerNamePhysicalNetBIOS, GetComputerNameExW},
};

use super::{from_wide, health, inventory, wide};

pub struct Computer;

fn membership() -> (Membership, String) {
    let mut name = ptr::null_mut();
    let mut status: NETSETUP_JOIN_STATUS = 0;
    // SAFETY: both are valid out pointers; a returned name buffer is freed exactly once below.
    let result = unsafe { NetGetJoinInformation(ptr::null(), &mut name, &mut status) };
    let short = if name.is_null() {
        String::new()
    } else {
        // SAFETY: the call returned a NUL-terminated name it allocated.
        unsafe {
            let short = from_wide(name);
            NetApiBufferFree(name.cast());
            short
        }
    };
    if result != 0 {
        return (Membership::Unknown, String::new());
    }
    if status == NetSetupDomainName {
        // The short name when the full one is not set.
        let domain = inventory::dns_domain().unwrap_or(short.to_lowercase());
        (Membership::Domain, domain)
    } else if status == NetSetupWorkgroupName || status == NetSetupUnjoined {
        (Membership::Workgroup, String::new())
    } else {
        (Membership::Unknown, String::new())
    }
}

/// The name set for the computer, also when it only counts after a restart.
fn host_name() -> String {
    let mut name = [0u16; 64];
    let mut size = name.len() as u32;
    // SAFETY: the buffer holds the stated number of units.
    let done =
        unsafe { GetComputerNameExW(ComputerNamePhysicalNetBIOS, name.as_mut_ptr(), &mut size) };
    if done == 0 {
        return String::new();
    }
    String::from_utf16_lossy(&name[..(size as usize).min(name.len())])
}

/// Home editions, and the ones for schools without a domain, cannot join.
fn joinable(edition: &str) -> bool {
    !edition.is_empty() && !edition.starts_with("Core") && !edition.starts_with("Cloud")
}

/// The controller's name and address, or the Windows error.
fn controller(domain: &str) -> Result<(String, Option<IpAddr>), u32> {
    let domain = wide(domain);
    let mut found: *mut DOMAIN_CONTROLLER_INFOW = ptr::null_mut();
    let flags =
        DS_DIRECTORY_SERVICE_REQUIRED | DS_FORCE_REDISCOVERY | DS_IS_DNS_NAME | DS_RETURN_DNS_NAME;
    // SAFETY: the name is NUL-terminated, the output valid, and everything else optional.
    let result = unsafe {
        DsGetDcNameW(
            ptr::null(),
            domain.as_ptr(),
            ptr::null(),
            ptr::null(),
            flags,
            &mut found,
        )
    };
    if result != 0 || found.is_null() {
        return Err(result);
    }
    // SAFETY: on success the structure and its NUL-terminated strings are valid until freed.
    let (name, address) = unsafe {
        let info = &*found;
        let texts = (
            from_wide(info.DomainControllerName),
            from_wide(info.DomainControllerAddress),
        );
        NetApiBufferFree(found.cast());
        texts
    };
    let bare = |text: &str| text.trim_start_matches('\\').to_owned();
    Ok((bare(&name), bare(&address).parse().ok()))
}

impl Target for Computer {
    fn look(&self, domain: &str) -> Local {
        let edition = inventory::edition().unwrap_or_default();
        let (membership, current) = membership();
        let (found, address, error) = match controller(domain) {
            Ok((name, address)) => (name, address, 0),
            Err(error) => (String::new(), None, error),
        };
        Local {
            checked: Checked {
                host_name: host_name(),
                joinable: joinable(&edition),
                edition,
                membership: membership as i32,
                domain: current,
                restart_pending: health::restart_pending(),
                controller: found,
                controller_error: error,
                ..Default::default()
            },
            controller: address,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_editions_cannot_join() {
        for edition in ["Professional", "Enterprise", "Education", "ServerStandard"] {
            assert!(joinable(edition), "{edition}");
        }
        for edition in ["Core", "CoreSingleLanguage", "CloudEdition", ""] {
            assert!(!joinable(edition), "{edition}");
        }
    }

    #[test]
    fn this_computer_tells_about_itself_and_a_missing_domain() {
        let local = Computer.look("midas-no-such-domain.invalid");
        assert!(!local.checked.host_name.is_empty());
        assert!(!local.checked.edition.is_empty());
        assert_ne!(local.checked.membership(), Membership::Unknown);
        assert_eq!(local.checked.controller, "");
        assert_ne!(local.checked.controller_error, 0);
        assert_eq!(local.controller, None);
    }
}
