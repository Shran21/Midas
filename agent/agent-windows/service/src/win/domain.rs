//! What this computer tells before it joins a domain. It only reads local settings and asks DNS
//! for a domain controller.

use std::{
    net::IpAddr,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr,
};

use midas_agent_core::{
    directory::Credentials,
    domain::{Local, Provisioner, Target},
};
use midas_protocol::domain::{Checked, Details, Membership, Verified};
use windows_sys::Win32::{
    Foundation::GetLastError,
    NetworkManagement::NetManagement::{
        I_NetLogonControl2, NETLOGON_CONTROL_TC_VERIFY, NETLOGON_INFO_2, NETSETUP_JOIN_STATUS,
        NETSETUP_PROVISION_ONLINE_CALLER, NETSETUP_PROVISION_REUSE_ACCOUNT, NetApiBufferFree,
        NetGetJoinInformation, NetProvisionComputerAccount, NetRequestOfflineDomainJoin,
        NetSetupDomainName, NetSetupUnjoined, NetSetupWorkgroupName,
    },
    Networking::ActiveDirectory::{
        DOMAIN_CONTROLLER_INFOW, DS_DIRECTORY_SERVICE_REQUIRED, DS_FORCE_REDISCOVERY,
        DS_IS_DNS_NAME, DS_RETURN_DNS_NAME, DsGetDcNameW,
    },
    Security::{
        ImpersonateLoggedOnUser, LOGON32_LOGON_NEW_CREDENTIALS, LOGON32_PROVIDER_WINNT50,
        LogonUserW, RevertToSelf,
    },
    System::SystemInformation::{ComputerNamePhysicalNetBIOS, GetComputerNameExW},
};
use zeroize::{Zeroize, Zeroizing};

use super::{from_wide, health, inventory, scripts, user_run::owned, wide};

/// NERR_SetupAlreadyJoined: this computer is in a domain, and nothing moves it from there.
const ALREADY_JOINED: u32 = 2691;
/// NERR_SetupNotJoined.
const NOT_A_MEMBER: u32 = 2692;
/// ERROR_INTERNAL_ERROR, when Windows reports success without a result.
const NOTHING_RETURNED: u32 = 1359;

pub struct Computer;

/// Creates computers in the domain over the network as the joining account.
pub struct Directory;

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

/// The name the computer has been running under since it started.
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

    fn apply(&self, package: &[u8]) -> Result<(), u32> {
        if membership().0 != Membership::Workgroup {
            return Err(ALREADY_JOINED);
        }
        let windows = scripts::windows().map_err(|error| code(&error))?;
        let windows = wide(&windows.to_string_lossy());
        let size = u32::try_from(package.len()).map_err(|_| NOTHING_RETURNED)?;
        // SAFETY: the package has the stated size and the path is NUL-terminated; both outlive
        // the call. It changes this very installation at its next start.
        let result = unsafe {
            NetRequestOfflineDomainJoin(
                package.as_ptr(),
                size,
                NETSETUP_PROVISION_ONLINE_CALLER,
                windows.as_ptr(),
            )
        };
        if result == 0 { Ok(()) } else { Err(result) }
    }

    fn verify(&self, domain: &str) -> Verified {
        let (membership, current) = membership();
        let trust = if membership == Membership::Domain {
            trust(domain)
        } else {
            Err(NOT_A_MEMBER)
        };
        Verified {
            membership: membership as i32,
            domain: current,
            host_name: host_name(),
            trusted: trust.is_ok(),
            trust_error: trust.err().unwrap_or(0),
            uptime_seconds: super::restart::uptime(),
            ..Default::default()
        }
    }
}

/// Asks a domain controller, over the computer's own secure channel, whether it still accepts
/// the computer's account.
fn trust(domain: &str) -> Result<(), u32> {
    let domain = wide(domain);
    let name = domain.as_ptr();
    let mut answer: *mut u8 = ptr::null_mut();
    // SAFETY: this function takes a pointer to the pointer of the NUL-terminated name; both and
    // the output outlive the call.
    let result = unsafe {
        I_NetLogonControl2(
            ptr::null(),
            NETLOGON_CONTROL_TC_VERIFY,
            2,
            ptr::from_ref(&name).cast(),
            &mut answer,
        )
    };
    if answer.is_null() {
        return Err(if result == 0 {
            NOTHING_RETURNED
        } else {
            result
        });
    }
    // SAFETY: on success the buffer holds this level's structure until it is freed, once.
    let status = unsafe {
        let info = answer.cast::<NETLOGON_INFO_2>().read_unaligned();
        NetApiBufferFree(answer.cast());
        if info.netlog2_tc_connection_status == 0 {
            info.netlog2_pdc_connection_status
        } else {
            info.netlog2_tc_connection_status
        }
    };
    match (result, status) {
        (0, 0) => Ok(()),
        (0, status) => Err(status),
        (result, _) => Err(result),
    }
}

fn code(error: &std::io::Error) -> u32 {
    error
        .raw_os_error()
        .map_or(NOTHING_RETURNED, i32::cast_unsigned)
}

/// The joining account for what this thread asks of other computers; locally nothing changes.
struct Outbound(#[allow(dead_code)] OwnedHandle);

impl Outbound {
    fn begin(account: &Credentials) -> Result<Self, u32> {
        // `DOMAIN\\name` goes in two parts, `name@domain` in one.
        let (domain, user) = match account.user.split_once('\\') {
            Some((domain, user)) => (Some(wide(domain)), wide(user)),
            None => (None, wide(&account.user)),
        };
        let password = Zeroizing::new(wide(&account.password));
        let mut token = ptr::null_mut();
        // SAFETY: every text is NUL-terminated and outlives the call; the output receives one
        // owned token. This kind of logon checks nothing until the network is used.
        let done = unsafe {
            LogonUserW(
                user.as_ptr(),
                domain
                    .as_ref()
                    .map_or(ptr::null(), |domain| domain.as_ptr()),
                password.as_ptr(),
                LOGON32_LOGON_NEW_CREDENTIALS,
                LOGON32_PROVIDER_WINNT50,
                &mut token,
            )
        };
        if done == 0 {
            // SAFETY: reads the error of the call above on this thread.
            return Err(unsafe { GetLastError() });
        }
        let token = owned(token).map_err(|error| code(&error))?;
        // SAFETY: the token is owned; the identity is given back when this is dropped.
        if unsafe { ImpersonateLoggedOnUser(token.as_raw_handle()) } == 0 {
            // SAFETY: as above.
            return Err(unsafe { GetLastError() });
        }
        Ok(Self(token))
    }
}

impl Drop for Outbound {
    fn drop(&mut self) {
        // SAFETY: ends the identity this thread took on.
        if unsafe { RevertToSelf() } == 0 {
            // Going on would do the service's work with somebody else's rights.
            tracing::error!("the joining account could not be given back");
            std::process::abort();
        }
    }
}

impl Provisioner for Directory {
    fn provision(
        &self,
        account: &Credentials,
        details: &Details,
    ) -> Result<Zeroizing<Vec<u8>>, u32> {
        let (domain, name, unit) = (
            wide(&details.domain),
            wide(&details.name),
            wide(&details.unit),
        );
        let options = if details.reuse {
            NETSETUP_PROVISION_REUSE_ACCOUNT
        } else {
            0
        };
        let (mut package, mut size) = (ptr::null_mut(), 0);
        let identity = Outbound::begin(account)?;
        // SAFETY: every text is NUL-terminated and outlives the call; both outputs are valid,
        // and the text form is not asked for.
        let result = unsafe {
            NetProvisionComputerAccount(
                domain.as_ptr(),
                name.as_ptr(),
                unit.as_ptr(),
                ptr::null(),
                options,
                &mut package,
                &mut size,
                ptr::null_mut(),
            )
        };
        drop(identity);
        if package.is_null() {
            return Err(if result == 0 {
                NOTHING_RETURNED
            } else {
                result
            });
        }
        // SAFETY: the call returned a buffer of the stated size; it is copied, wiped and freed
        // once.
        let kept = unsafe {
            let kept = std::slice::from_raw_parts(package, size as usize).to_vec();
            std::slice::from_raw_parts_mut(package, size as usize).zeroize();
            NetApiBufferFree(package.cast());
            Zeroizing::new(kept)
        };
        if result == 0 { Ok(kept) } else { Err(result) }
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

    #[test]
    fn no_domain_that_does_not_exist_accepts_this_computer() {
        assert!(trust("midas-no-such-domain.invalid").is_err());
        let verified = Computer.verify("midas-no-such-domain.invalid");
        assert!(!verified.trusted);
        assert_ne!(verified.trust_error, 0);
        assert!(!verified.host_name.is_empty());
        assert!(verified.uptime_seconds.is_some());
    }

    // Nothing here applies a package: that would change this very computer.
    #[test]
    fn a_missing_domain_creates_nothing_and_the_identity_is_given_back() {
        let account = Credentials {
            user: "nobody@midas-no-such-domain.invalid".into(),
            password: "Not a password 1!".to_owned().into(),
        };
        let details = Details {
            domain: "midas-no-such-domain.invalid".into(),
            unit: "OU=X,DC=midas-no-such-domain,DC=invalid".into(),
            name: "MIDAS-TEST".into(),
            reuse: false,
        };
        let before = scripts::account().unwrap();
        assert_ne!(Directory.provision(&account, &details).unwrap_err(), 0);
        assert_eq!(scripts::account().unwrap(), before);
    }
}
