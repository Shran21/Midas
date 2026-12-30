use std::{sync::Arc, time::Duration};

use ldap3::{
    LdapConnAsync, LdapConnSettings, Scope, SearchEntry,
    adapters::{Adapter, EntriesOnly, PagedResults},
};
use midas_protocol::{
    DIRECTORY_CHUNK_BYTES, DirectoryAssignment, DirectoryChunk, DirectoryComputer, DirectoryReport,
    MAX_DIRECTORY_CHUNK, MAX_DIRECTORY_DN, MAX_DIRECTORY_TEXT,
    directory::{domain_dn, valid_bases, within},
    domain::{Existing, MAX_UNITS, MAX_UNITS_BYTES, Units, UnitsFound, valid_computer_name},
};
use prost::Message;
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use zeroize::Zeroizing;

const PAGE_SIZE: i32 = 500;
const TIMEOUT: Duration = Duration::from_secs(30);
const COMPUTERS: &str = "(objectClass=computer)";
const ATTRIBUTES: [&str; 7] = [
    "objectGUID",
    "cn",
    "dNSHostName",
    "operatingSystem",
    "operatingSystemVersion",
    "lastLogonTimestamp",
    "userAccountControl",
];
/// Seconds between 1601-01-01 (Windows file time) and the Unix epoch.
const FILETIME_EPOCH: i64 = 11_644_473_600;
const ACCOUNT_DISABLED: u32 = 0x2;

/// Read-only directory account, held only in the local agent configuration.
#[derive(Clone)]
pub struct Credentials {
    pub user: String,
    pub password: Zeroizing<String>,
}

/// A finished scan: the computer objects inside the boundary and the closing report.
pub struct Scan {
    pub computers: Vec<DirectoryComputer>,
    pub report: DirectoryReport,
}

impl Scan {
    /// Chunks bounded by count and encoded size; the report follows the last one.
    pub fn chunks(&self) -> Vec<DirectoryChunk> {
        let mut chunks = Vec::new();
        let mut current = DirectoryChunk {
            revision: self.report.revision,
            scan: self.report.scan,
            computers: Vec::new(),
        };
        for computer in &self.computers {
            let size =
                1 + prost::length_delimiter_len(computer.encoded_len()) + computer.encoded_len();
            if !current.computers.is_empty()
                && (current.computers.len() == MAX_DIRECTORY_CHUNK
                    || current.encoded_len() + size > DIRECTORY_CHUNK_BYTES)
            {
                let next = DirectoryChunk {
                    computers: Vec::new(),
                    ..current.clone()
                };
                chunks.push(std::mem::replace(&mut current, next));
            }
            current.computers.push(computer.clone());
        }
        if !current.computers.is_empty() {
            chunks.push(current);
        }
        chunks
    }
}

/// Connects to the assigned directory and reads the computer objects inside its boundary.
pub async fn check(assignment: &DirectoryAssignment, credentials: &Credentials) -> Scan {
    let (computers, error) = match scan(assignment, credentials).await {
        Ok(computers) => (computers, String::new()),
        Err(code) => (Vec::new(), code.to_owned()),
    };
    if !error.is_empty() {
        tracing::warn!(error, "directory check failed");
    }
    let mut id = [0u8; 8];
    let _ = getrandom::fill(&mut id);
    let report = DirectoryReport {
        revision: assignment.revision,
        ok: error.is_empty(),
        objects: u32::try_from(computers.len()).unwrap_or(u32::MAX),
        error,
        scan: if computers.is_empty() {
            0
        } else {
            u64::from_le_bytes(id).max(1)
        },
    };
    Scan { computers, report }
}

fn text(value: Option<&String>, limit: usize) -> String {
    value
        .map(|value| {
            value
                .chars()
                .filter(|c| *c != '\u{0}')
                .take(limit)
                .collect()
        })
        .unwrap_or_default()
}

/// Only what identifies and describes the computer; everything else stays in the directory.
fn computer(entry: SearchEntry) -> Option<DirectoryComputer> {
    let first = |name: &str| entry.attrs.get(name).and_then(|values| values.first());
    let object_guid = entry
        .bin_attrs
        .get("objectGUID")
        .and_then(|values| values.first().cloned())
        .or_else(|| first("objectGUID").map(|value| value.as_bytes().to_vec()))
        .filter(|guid| guid.len() == 16)?;
    let last_logon = first("lastLogonTimestamp")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|ticks| *ticks > 0)
        .map_or(0, |ticks| ticks / 10_000_000 - FILETIME_EPOCH);
    let disabled = first("userAccountControl")
        .and_then(|value| value.parse::<u32>().ok())
        .is_some_and(|flags| flags & ACCOUNT_DISABLED != 0);
    Some(DirectoryComputer {
        object_guid,
        name: text(first("cn"), MAX_DIRECTORY_TEXT),
        dns_host_name: text(first("dNSHostName"), MAX_DIRECTORY_TEXT),
        distinguished_name: text(Some(&entry.dn), MAX_DIRECTORY_DN),
        operating_system: text(first("operatingSystem"), MAX_DIRECTORY_TEXT),
        operating_system_version: text(first("operatingSystemVersion"), MAX_DIRECTORY_TEXT),
        last_logon: last_logon.max(0),
        disabled,
    })
}

fn trust(ca_pem: &str) -> Option<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(ca_pem.as_bytes()) {
        roots.add(certificate.ok()?).ok()?;
    }
    if roots.is_empty() {
        return None;
    }
    let config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(roots)
            .with_no_client_auth();
    Some(Arc::new(config))
}

/// A connection bound with the account, to a directory whose certificate the assignment trusts.
async fn connect(
    assignment: &DirectoryAssignment,
    credentials: &Credentials,
) -> Result<ldap3::Ldap, &'static str> {
    if !assignment.url.to_ascii_lowercase().starts_with("ldaps://") {
        return Err("insecure");
    }
    if !valid_bases(&assignment.domain, &assignment.base_dns) {
        return Err("boundary");
    }
    // An empty password would be an unauthenticated bind, which many directories accept.
    if credentials.user.is_empty() || credentials.password.is_empty() {
        return Err("bind");
    }
    let tls = trust(&assignment.ca_pem).ok_or("tls")?;
    let settings = LdapConnSettings::new()
        .set_config(tls)
        .set_conn_timeout(TIMEOUT);
    let (connection, mut ldap) = LdapConnAsync::with_settings(settings, &assignment.url)
        .await
        .map_err(|_| "connect")?;
    ldap3::drive!(connection);
    ldap.with_timeout(TIMEOUT)
        .simple_bind(&credentials.user, &credentials.password)
        .await
        .map_err(|_| "connect")?
        .success()
        .map_err(|_| "bind")?;
    Ok(ldap)
}

async fn scan(
    assignment: &DirectoryAssignment,
    credentials: &Credentials,
) -> Result<Vec<DirectoryComputer>, &'static str> {
    let mut ldap = connect(assignment, credentials).await?;
    let mut computers = Vec::new();
    // Overlapping boundaries must not list a computer twice.
    let mut seen = std::collections::HashSet::new();
    for base in &assignment.base_dns {
        let adapters: Vec<Box<dyn Adapter<_, _>>> = vec![
            Box::new(EntriesOnly::new()),
            Box::new(PagedResults::new(PAGE_SIZE)),
        ];
        let mut search = ldap
            .with_timeout(TIMEOUT)
            .streaming_search_with(
                adapters,
                base,
                Scope::Subtree,
                COMPUTERS,
                ATTRIBUTES.to_vec(),
            )
            .await
            .map_err(|_| "search")?;
        while let Some(entry) = search.next().await.map_err(|_| "search")? {
            let entry = SearchEntry::construct(entry);
            // A distinguished name longer than the limit could not be checked against the boundary.
            if entry.dn.chars().count() <= MAX_DIRECTORY_DN
                && within(&entry.dn, base)
                && let Some(computer) = computer(entry)
                && seen.insert(computer.object_guid.clone())
            {
                computers.push(computer);
            }
        }
        search.finish().await.success().map_err(|_| "search")?;
    }
    let _ = ldap.unbind().await;
    Ok(computers)
}

/// Which units there are inside the boundary, or what the account may do in one of them. The
/// directory itself computes the account's effective rights.
pub async fn units(asked: &Units, account: &Credentials) -> Result<UnitsFound, &'static str> {
    let assignment = asked.directory.as_ref().ok_or("boundary")?;
    if asked.unit.is_empty() {
        let mut ldap = connect(assignment, account).await?;
        let found = list_units(&mut ldap, assignment).await;
        let _ = ldap.unbind().await;
        return found;
    }
    let inside = asked.unit.chars().count() <= MAX_DIRECTORY_DN
        && assignment
            .base_dns
            .iter()
            .any(|base| within(&asked.unit, base));
    if !inside || !valid_computer_name(&asked.name) {
        return Err("boundary");
    }
    let mut ldap = connect(assignment, account).await?;
    let found = look(&mut ldap, assignment, &asked.unit, &asked.name).await;
    let _ = ldap.unbind().await;
    found
}

async fn list_units(
    ldap: &mut ldap3::Ldap,
    assignment: &DirectoryAssignment,
) -> Result<UnitsFound, &'static str> {
    let mut found = UnitsFound::default();
    let mut bytes = 0;
    for base in &assignment.base_dns {
        let adapters: Vec<Box<dyn Adapter<_, _>>> = vec![
            Box::new(EntriesOnly::new()),
            Box::new(PagedResults::new(PAGE_SIZE)),
        ];
        let filter = "(objectClass=organizationalUnit)";
        let mut search = ldap
            .with_timeout(TIMEOUT)
            .streaming_search_with(adapters, base, Scope::Subtree, filter, vec!["ou"])
            .await
            .map_err(|_| "search")?;
        while let Some(entry) = search.next().await.map_err(|_| "search")? {
            let dn = SearchEntry::construct(entry).dn;
            let fits = dn.chars().count() <= MAX_DIRECTORY_DN && within(&dn, base);
            if !fits || found.units.contains(&dn) {
                continue;
            }
            bytes += dn.len() + 8;
            if found.units.len() == MAX_UNITS || bytes > MAX_UNITS_BYTES {
                found.truncated = true;
                return Ok(found);
            }
            found.units.push(dn);
        }
        search.finish().await.success().map_err(|_| "search")?;
    }
    found.units.sort_by_cached_key(|dn| dn.to_lowercase());
    Ok(found)
}

async fn look(
    ldap: &mut ldap3::Ldap,
    assignment: &DirectoryAssignment,
    unit: &str,
    name: &str,
) -> Result<UnitsFound, &'static str> {
    const NO_SUCH_OBJECT: u32 = 32;
    let filter = "(|(objectClass=organizationalUnit)(objectClass=container))";
    let result = ldap
        .with_timeout(TIMEOUT)
        .search(
            unit,
            Scope::Base,
            filter,
            vec!["allowedChildClassesEffective"],
        )
        .await
        .map_err(|_| "search")?;
    if result.1.rc == NO_SUCH_OBJECT {
        return Ok(UnitsFound::default());
    }
    let (entries, _) = result.success().map_err(|_| "search")?;
    let Some(entry) = entries
        .into_iter()
        .map(SearchEntry::construct)
        .find(|entry| within(&entry.dn, unit) && within(unit, &entry.dn))
    else {
        return Ok(UnitsFound::default());
    };
    let may_create = entry.attrs.iter().any(|(attribute, classes)| {
        attribute.eq_ignore_ascii_case("allowedChildClassesEffective")
            && classes
                .iter()
                .any(|class| class.eq_ignore_ascii_case("computer"))
    });
    // The name is unique in the whole domain, not only inside the boundary.
    let domain = domain_dn(&assignment.domain).ok_or("boundary")?;
    let filter = format!("(&(objectClass=computer)(sAMAccountName={name}$))");
    let adapters: Vec<Box<dyn Adapter<_, _>>> = vec![Box::new(EntriesOnly::new())];
    let mut search = ldap
        .with_timeout(TIMEOUT)
        .streaming_search_with(adapters, &domain, Scope::Subtree, &filter, vec!["cn"])
        .await
        .map_err(|_| "search")?;
    let mut existing = Existing::None;
    while let Some(entry) = search.next().await.map_err(|_| "search")? {
        let dn = SearchEntry::construct(entry).dn;
        let parent = dn.split_once(',').map_or("", |(_, parent)| parent);
        existing = if within(parent, unit) && within(unit, parent) {
            Existing::Here
        } else {
            Existing::Elsewhere
        };
    }
    search.finish().await.success().map_err(|_| "search")?;
    Ok(UnitsFound {
        found: true,
        may_create,
        existing: existing as i32,
        ..Default::default()
    })
}

/// How far this device's clock is ahead of a domain controller's, in seconds. The controller
/// tells its time to anybody, and nothing but this comparison depends on the answer.
pub async fn clock_ahead(url: &str) -> Option<i64> {
    let settings = LdapConnSettings::new().set_conn_timeout(TIMEOUT);
    let (connection, mut ldap) = LdapConnAsync::with_settings(settings, url).await.ok()?;
    ldap3::drive!(connection);
    let (entries, _) = ldap
        .with_timeout(TIMEOUT)
        .search("", Scope::Base, "(objectClass=*)", vec!["currentTime"])
        .await
        .ok()?
        .success()
        .ok()?;
    let _ = ldap.unbind().await;
    let entry = SearchEntry::construct(entries.into_iter().next()?);
    let (_, values) = entry
        .attrs
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("currentTime"))?;
    let theirs = generalized_time(values.first()?)?;
    let ours = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(i64::try_from(ours).ok()? - theirs)
}

/// Unix seconds of `20261230053000.0Z`.
fn generalized_time(text: &str) -> Option<i64> {
    let digits = text.strip_suffix('Z')?.split('.').next()?;
    if digits.len() != 14 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize, to: usize| digits[from..to].parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(4, 6)?, part(6, 8)?);
    let (hour, minute, second) = (part(8, 10)?, part(10, 12)?, part(12, 14)?);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970 with years that begin in March, so the leap day comes last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days =
        365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 719_469;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controllers_time_is_read() {
        for (text, seconds) in [
            ("19700101000000.0Z", 0),
            ("20000229120000.0Z", 951_825_600),
            ("20261230053000.0Z", 1_798_608_600),
        ] {
            assert_eq!(generalized_time(text), Some(seconds), "{text}");
        }
        for text in ["", "2026", "20261330053000.0Z", "20261230053000", "x"] {
            assert_eq!(generalized_time(text), None, "{text}");
        }
    }
}
