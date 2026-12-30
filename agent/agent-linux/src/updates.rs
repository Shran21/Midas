//! Package updates through apt or dnf. The agent's own account may not install anything, so a
//! small helper runs as root for the length of one request. It lists what the device's configured
//! repositories offer and installs exactly the packages and versions named, never more: when
//! something else would have to be installed or removed, it changes nothing.

use std::{
    collections::HashMap,
    io::{BufRead, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

use midas_agent_core::{
    applications::{valid_package, valid_version},
    host::config::Config,
};
use midas_protocol::patches::{MAX_ITEMS, MAX_MISSING};
use serde::{Deserialize, Serialize};

const APT: &str = "/usr/bin/apt-get";
const APT_MARK: &str = "/usr/bin/apt-mark";
const DNF: &str = "/usr/bin/dnf";
const RPM: &str = "/usr/bin/rpm";
const REBOOT_REQUIRED: &str = "/run/reboot-required";
/// One request or answer, a line of JSON.
const MAX_LINE: u64 = 1024 * 1024;
const MAX_OUTPUT: u64 = 8 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Search,
    Install { packages: Vec<Named> },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub package: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub package: String,
    pub version: String,
    /// Empty for a package that would be new.
    pub installed: String,
    pub security: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Answer {
    /// Set when the package manager could not do its work: its exit code.
    pub failed: Option<i32>,
    pub offers: Vec<Offer>,
    /// `installed`, `failed`, `not_offered` or `needs_more`, in the order asked.
    pub outcomes: Vec<String>,
    pub restart: bool,
}

impl Answer {
    fn failed(code: i32) -> Self {
        Self {
            failed: Some(code),
            ..Self::default()
        }
    }
}

/// What a package manager would do.
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    installs: Vec<Offer>,
    /// Whether anything would be removed or replaced by an older version.
    loses: bool,
}

impl Plan {
    /// Exactly the packages asked for, and nothing else.
    fn is(&self, wanted: &[Named]) -> bool {
        !self.loses
            && self.installs.len() == wanted.len()
            && wanted.iter().all(|named| self.offers(named))
    }

    fn offers(&self, named: &Named) -> bool {
        self.installs
            .iter()
            .any(|offer| offer.package == named.package && offer.version == named.version)
    }
}

/// Lines such as `Inst libc6 [2.39-1] (2.39-2 Ubuntu:24.04/noble-security [amd64])`.
fn apt_plan(output: &str) -> Plan {
    let mut plan = Plan::default();
    for line in output.lines() {
        if line.starts_with("Remv ") || line.starts_with("Purg ") {
            plan.loses = true;
        }
        let Some(rest) = line.strip_prefix("Inst ") else {
            continue;
        };
        let Some((head, details)) = rest.split_once('(') else {
            continue;
        };
        let mut head = head.split_whitespace();
        let package = head.next().unwrap_or_default().to_owned();
        let installed = head
            .next()
            .map(|old| old.trim_matches(['[', ']']).to_owned())
            .unwrap_or_default();
        let version = details.split_whitespace().next().unwrap_or_default();
        plan.installs.push(Offer {
            package,
            version: version.trim_end_matches(')').to_owned(),
            installed,
            security: details.contains("-security") || details.contains("Debian-Security"),
        });
    }
    plan
}

/// The transaction table of dnf: sections with rows of name, architecture, version, repository
/// and size. A long name stands alone on its line, and the rest follows on the next one.
fn dnf_plan(output: &str) -> Plan {
    let mut plan = Plan::default();
    let mut section = "";
    let mut name = None;
    for line in output.lines() {
        if line.starts_with("Transaction Summary") {
            break;
        }
        if !line.starts_with(' ') {
            section = line.trim();
            name = None;
            continue;
        }
        let mut fields: Vec<&str> = line.split_whitespace().collect();
        match (name.take(), fields.len()) {
            (None, 1) => {
                name = Some(fields[0]);
                continue;
            }
            (Some(first), _) => fields.insert(0, first),
            _ => {}
        }
        // `     replacing  old.x86_64 1.0` belongs to the row above it.
        if fields.len() < 5 {
            continue;
        }
        match section {
            "Installing:"
            | "Upgrading:"
            | "Installing dependencies:"
            | "Installing weak dependencies:" => plan.installs.push(Offer {
                package: format!("{}.{}", fields[0], fields[1]),
                version: fields[2].to_owned(),
                installed: String::new(),
                security: false,
            }),
            _ if section.starts_with("Removing") || section == "Downgrading:" => {
                plan.loses = true;
            }
            _ => {}
        }
    }
    plan
}

/// Updates of `dnf updateinfo list --security`, as `name-version-release.arch`.
fn dnf_security(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields.len() == 3 && fields[1].contains("Sec")).then(|| fields[2].to_owned())
        })
        .collect()
}

/// `name.arch` and `[epoch:]version-release` as rpm writes them in one word.
fn nevra(package: &str, version: &str, epoch: bool) -> Option<String> {
    let (name, arch) = package.rsplit_once('.')?;
    let version = if epoch {
        version
    } else {
        version.split_once(':').map_or(version, |(_, rest)| rest)
    };
    Some(format!("{name}-{version}.{arch}"))
}

/// Runs a program at its fixed place with the C locale; `None` when it cannot start.
fn run(program: &str, arguments: &[&str]) -> Option<(i32, String)> {
    let mut child = Command::new(program)
        .args(arguments)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("HOME", "/root")
        .env("LC_ALL", "C")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .ok()?;
    let mut output = Vec::new();
    let mut stdout = child.stdout.take()?;
    let _ = stdout.by_ref().take(MAX_OUTPUT).read_to_end(&mut output);
    // Whatever is beyond the limit is read too, or the program would wait forever.
    let _ = std::io::copy(&mut stdout, &mut std::io::sink());
    // Never cut off: a package manager stopped halfway leaves a broken system.
    let status = child.wait().ok()?;
    Some((
        status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output).into_owned(),
    ))
}

#[derive(Clone, Copy)]
enum Manager {
    Apt,
    Dnf,
}

const APT_OPTIONS: [&str; 5] = [
    "-q",
    "-o",
    "DPkg::Lock::Timeout=600",
    "-o",
    "APT::Install-Recommends=false",
];

impl Manager {
    fn here() -> Option<Self> {
        if Path::new(APT).exists() {
            Some(Self::Apt)
        } else if Path::new(DNF).exists() {
            Some(Self::Dnf)
        } else {
            None
        }
    }

    fn refresh(self) -> Result<(), i32> {
        let result = match self {
            Self::Apt => {
                let mut arguments = APT_OPTIONS.to_vec();
                // Without this an unreachable repository is only a warning.
                arguments.extend(["-o", "APT::Update::Error-Mode=any", "update"]);
                run(APT, &arguments)
            }
            Self::Dnf => run(
                DNF,
                &["-q", "-y", "--color=never", "--refresh", "makecache"],
            ),
        };
        match result {
            Some((0, _)) => Ok(()),
            Some((code, _)) => Err(code),
            None => Err(-1),
        }
    }

    /// What a full upgrade would do now, or, with packages, what installing those would.
    fn plan(self, packages: Option<&[Named]>) -> Result<Plan, i32> {
        match self {
            Self::Apt => {
                let mut arguments = APT_OPTIONS.to_vec();
                arguments.push("-s");
                let named = packages.map(apt_names);
                match &named {
                    None => arguments.extend(["--with-new-pkgs", "upgrade"]),
                    Some(named) => {
                        arguments.extend(["install", "--"]);
                        arguments.extend(named.iter().map(String::as_str));
                    }
                }
                match run(APT, &arguments) {
                    Some((0, output)) => Ok(apt_plan(&output)),
                    Some((code, _)) => Err(code),
                    None => Err(-1),
                }
            }
            Self::Dnf => {
                let mut arguments = vec![
                    "--color=never",
                    "--setopt=install_weak_deps=False",
                    "--assumeno",
                    "upgrade",
                ];
                let named = packages.map(dnf_names).unwrap_or_default();
                arguments.extend(named.iter().map(String::as_str));
                // Declining the shown transaction ends with 1; an empty one with 0.
                match run(DNF, &arguments) {
                    Some((0 | 1, output)) if dnf_understood(&output) => Ok(dnf_plan(&output)),
                    Some((code, _)) => Err(code),
                    None => Err(-1),
                }
            }
        }
    }

    /// The offers of a full upgrade with what is known about each.
    fn offers(self) -> Result<Vec<Offer>, i32> {
        let mut offers = self.plan(None)?.installs;
        if matches!(self, Self::Dnf) {
            let installed: HashMap<String, String> = run(
                RPM,
                &[
                    "-qa",
                    "--qf",
                    "%{NAME}.%{ARCH} %{EPOCHNUM}:%{VERSION}-%{RELEASE}\\n",
                ],
            )
            .map(|(_, output)| rpm_versions(&output))
            .unwrap_or_default();
            let security = run(
                DNF,
                &["-q", "--color=never", "updateinfo", "list", "--security"],
            )
            .map(|(_, output)| dnf_security(&output))
            .unwrap_or_default();
            for offer in &mut offers {
                if let Some(version) = installed.get(&offer.package) {
                    offer.installed.clone_from(version);
                }
                offer.security = nevra(&offer.package, &offer.version, false)
                    .is_some_and(|nevra| security.contains(&nevra));
            }
        }
        Ok(offers)
    }

    fn install(self, packages: &[Named]) -> i32 {
        let result = match self {
            Self::Apt => {
                // Naming a package marks it as wanted by a person; dependencies stay marked as
                // such, or they would never be cleaned up.
                let automatic = self.automatic(packages);
                let mut arguments = APT_OPTIONS.to_vec();
                arguments.extend([
                    "-y",
                    "-o",
                    "Dpkg::Options::=--force-confdef",
                    "-o",
                    "Dpkg::Options::=--force-confold",
                    "install",
                    "--",
                ]);
                let named = apt_names(packages);
                arguments.extend(named.iter().map(String::as_str));
                let result = run(APT, &arguments);
                if !automatic.is_empty() {
                    let mut arguments = vec!["auto"];
                    arguments.extend(automatic);
                    run(APT_MARK, &arguments);
                }
                result
            }
            Self::Dnf => {
                let mut arguments = vec![
                    "-y",
                    "--color=never",
                    "--setopt=install_weak_deps=False",
                    "upgrade",
                ];
                let named = dnf_names(packages);
                arguments.extend(named.iter().map(String::as_str));
                run(DNF, &arguments)
            }
        };
        result.map_or(-1, |(code, _)| code)
    }

    /// Those of the packages nobody asked for: marked automatic, or not installed yet.
    fn automatic(self, packages: &[Named]) -> Vec<&str> {
        let manual = run(APT_MARK, &["showmanual"])
            .map(|(_, output)| output)
            .unwrap_or_default();
        packages
            .iter()
            .map(|named| named.package.as_str())
            .filter(|package| !manual.lines().any(|line| line == *package))
            .collect()
    }

    /// Whether the device has to restart to use what is installed.
    fn restart(self) -> bool {
        match self {
            Self::Apt => Path::new(REBOOT_REQUIRED).exists(),
            Self::Dnf => match run(DNF, &["-q", "--color=never", "needs-restarting", "-r"]) {
                Some((0, _)) => false,
                Some((1, output)) if output.contains("Reboot is required") => true,
                // The plugin is not installed: a newer kernel than the running one tells.
                _ => newer_kernel(),
            },
        }
    }
}

fn apt_names(packages: &[Named]) -> Vec<String> {
    packages
        .iter()
        .map(|named| format!("{}={}", named.package, named.version))
        .collect()
}

fn dnf_names(packages: &[Named]) -> Vec<String> {
    packages
        .iter()
        .filter_map(|named| nevra(&named.package, &named.version, true))
        .collect()
}

/// Either nothing to do or a complete transaction table; anything else is not a plan.
fn dnf_understood(output: &str) -> bool {
    output.contains("Nothing to do.") || output.contains("Transaction Summary")
}

fn rpm_versions(output: &str) -> HashMap<String, String> {
    output
        .lines()
        .filter_map(|line| {
            let (package, version) = line.split_once(' ')?;
            let version = version.strip_prefix("0:").unwrap_or(version);
            Some((package.to_owned(), version.to_owned()))
        })
        .collect()
}

fn newer_kernel() -> bool {
    let Ok(running) = std::fs::read_to_string("/proc/sys/kernel/osrelease") else {
        return false;
    };
    // The newest installation comes first: `kernel-core-6.12.0-55.el10.x86_64  Tue ...`.
    run(RPM, &["-q", "--last", "kernel-core"]).is_some_and(|(code, output)| {
        code == 0
            && output
                .split_whitespace()
                .next()
                .and_then(|newest| newest.strip_prefix("kernel-core-"))
                .is_some_and(|newest| newest != running.trim())
    })
}

fn search(manager: Manager) -> Answer {
    let offers = manager.refresh().and_then(|()| manager.offers());
    match offers {
        Ok(mut offers) => {
            offers.retain(|offer| valid_package(&offer.package) && valid_version(&offer.version));
            offers.truncate(MAX_MISSING);
            Answer {
                offers,
                restart: manager.restart(),
                ..Answer::default()
            }
        }
        Err(code) => Answer::failed(code),
    }
}

fn install(manager: Manager, packages: &[Named]) -> Answer {
    let all = |outcome: &str| vec![outcome.to_owned(); packages.len()];
    let offered = match manager.refresh().and_then(|()| manager.plan(None)) {
        Ok(plan) => plan,
        Err(code) => return Answer::failed(code),
    };
    let current: Vec<Named> = packages
        .iter()
        .filter(|named| offered.offers(named))
        .cloned()
        .collect();
    let mut answer = Answer::default();
    if current.is_empty() {
        answer.outcomes = all("not_offered");
        answer.restart = manager.restart();
        return answer;
    }
    match manager.plan(Some(&current)) {
        Ok(plan) if plan.is(&current) => {}
        Ok(_) => {
            answer.outcomes = packages
                .iter()
                .map(|named| {
                    if current.contains(named) {
                        "needs_more"
                    } else {
                        "not_offered"
                    }
                })
                .map(str::to_owned)
                .collect();
            answer.restart = manager.restart();
            return answer;
        }
        Err(code) => return Answer::failed(code),
    }
    let code = manager.install(&current);
    // The package manager's word is not enough: what it still offers is not installed.
    let left = manager.plan(None).ok();
    answer.outcomes = packages
        .iter()
        .map(|named| {
            if !current.contains(named) {
                "not_offered"
            } else if left.as_ref().is_some_and(|left| !left.offers(named)) {
                "installed"
            } else {
                "failed"
            }
        })
        .map(str::to_owned)
        .collect();
    if code != 0 && !answer.outcomes.iter().any(|one| one == "installed") {
        return Answer::failed(code);
    }
    answer.restart = manager.restart();
    answer
}

/// Whether the administrator of this device turned updates on. The file decides only when nobody
/// but root can change it, so the agent's account cannot turn them on by itself.
fn turned_on(config: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let safe = |path: &Path| {
            std::fs::metadata(path).is_ok_and(|meta| meta.uid() == 0 && meta.mode() & 0o022 == 0)
        };
        if !safe(config) || !config.parent().is_some_and(safe) {
            return false;
        }
    }
    midas_agent_core::host::config::read_json::<Config>(config)
        .ok()
        .flatten()
        .is_some_and(|config| config.updates)
}

fn answer(line: &str, config: &Path) -> Result<Answer, &'static str> {
    let request: Request = serde_json::from_str(line).map_err(|_| "not a request")?;
    if !turned_on(config) {
        return Err("updates are not turned on for this device");
    }
    let manager = Manager::here().ok_or("neither apt nor dnf is here")?;
    match request {
        Request::Search => Ok(search(manager)),
        Request::Install { packages } => {
            let valid =
                |named: &Named| valid_package(&named.package) && valid_version(&named.version);
            if !(1..=MAX_ITEMS).contains(&packages.len()) || !packages.iter().all(valid) {
                return Err("not a list of packages");
            }
            Ok(install(manager, &packages))
        }
    }
}

/// The helper: one request on standard input, one answer on standard output.
pub fn help(config: &Path) -> Result<(), String> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .take(MAX_LINE)
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    let answer = answer(&line, config)?;
    let mut text = serde_json::to_string(&answer).map_err(|error| error.to_string())?;
    text.push('\n');
    std::io::stdout()
        .write_all(text.as_bytes())
        .map_err(|error| error.to_string())
}

#[cfg(unix)]
pub mod client {
    use std::{collections::HashMap, os::unix::net::UnixStream};

    use midas_agent_core::patches::{Installed, Searched, Updater, item};
    use midas_protocol::patches::{Access, ItemResult, Kind, Missing, Outcome, Restart, Source};
    use midas_remote_auth::patches::{Whose, application_id};
    use uuid::Uuid;

    use super::*;

    const SOCKET: &str = "/run/midas-updates.sock";

    fn outcome(name: &str) -> Outcome {
        match name {
            "installed" => Outcome::Installed,
            "not_offered" => Outcome::NotOffered,
            "needs_more" => Outcome::NeedsMore,
            _ => Outcome::Failed,
        }
    }

    /// Asks the helper; systemd starts it for this one connection.
    pub struct Helper;

    fn ask(request: &Request) -> std::io::Result<Answer> {
        let mut stream = UnixStream::connect(SOCKET)?;
        let mut line = serde_json::to_string(request)?;
        line.push('\n');
        stream.write_all(line.as_bytes())?;
        // No time limit: a large installation takes long, and the helper ends by itself.
        let mut answer = String::new();
        std::io::BufReader::new(stream.take(MAX_LINE)).read_line(&mut answer)?;
        if answer.is_empty() {
            return Err(std::io::Error::other("the helper refused the request"));
        }
        Ok(serde_json::from_str(&answer)?)
    }

    fn id(package: &str, version: &str) -> Uuid {
        application_id(Whose::System, package, version)
    }

    impl Updater for Helper {
        fn search(&self) -> Searched {
            let (access, code, offers) = match ask(&Request::Search) {
                Ok(Answer {
                    failed: Some(code), ..
                }) => (Access::Failed, code, Vec::new()),
                Ok(answer) => (Access::Available, 0, answer.offers),
                Err(error) => {
                    tracing::warn!(%error, "the update helper did not answer");
                    let missing = [
                        std::io::ErrorKind::NotFound,
                        std::io::ErrorKind::ConnectionRefused,
                    ]
                    .contains(&error.kind());
                    let access = if missing {
                        Access::NoHelper
                    } else {
                        Access::Failed
                    };
                    (access, error.raw_os_error().unwrap_or(0), Vec::new())
                }
            };
            Searched {
                sources: vec![Source {
                    kind: Kind::Linux as i32,
                    access: access as i32,
                    code,
                }],
                missing: offers
                    .into_iter()
                    .map(|offer| Missing {
                        item: Some(item(id(&offer.package, &offer.version), 0)),
                        title: format!("{} {}", offer.package, offer.version),
                        severity: if offer.security {
                            "security".into()
                        } else {
                            String::new()
                        },
                        restart: Restart::Unknown as i32,
                        kind: Kind::Linux as i32,
                        package: offer.package,
                        installed: offer.installed,
                        version: offer.version,
                        ..Missing::default()
                    })
                    .collect(),
                ..Searched::default()
            }
        }

        fn install(&self, items: &[(Uuid, i32)]) -> Result<Installed, i32> {
            let failed = |error: std::io::Error| {
                tracing::error!(%error, "the update helper did not answer");
                error.raw_os_error().unwrap_or(-1)
            };
            // The ids stand for packages only the current offer can name.
            let found = ask(&Request::Search).map_err(failed)?;
            if let Some(code) = found.failed {
                return Err(code);
            }
            let offered: HashMap<Uuid, Named> = found
                .offers
                .into_iter()
                .map(|offer| {
                    let named = Named {
                        package: offer.package,
                        version: offer.version,
                    };
                    (id(&named.package, &named.version), named)
                })
                .collect();
            let chosen: Vec<Uuid> = items
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| offered.contains_key(id))
                .collect();
            let mut outcomes = HashMap::new();
            let mut restart = found.restart;
            if !chosen.is_empty() {
                let packages = chosen.iter().map(|id| offered[id].clone()).collect();
                let answer = ask(&Request::Install { packages }).map_err(failed)?;
                if let Some(code) = answer.failed {
                    return Err(code);
                }
                restart = answer.restart;
                outcomes = chosen.into_iter().zip(answer.outcomes).collect();
            }
            Ok(Installed {
                results: items
                    .iter()
                    .map(|(id, revision)| ItemResult {
                        item: Some(item(*id, *revision)),
                        outcome: outcomes
                            .get(id)
                            .map_or(Outcome::NotOffered, |name| outcome(name))
                            as i32,
                        code: 0,
                    })
                    .collect(),
                restart,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(package: &str, version: &str) -> Named {
        Named {
            package: package.into(),
            version: version.into(),
        }
    }

    #[test]
    fn an_apt_simulation_is_read_with_new_and_removed_packages() {
        let plan = apt_plan(
            "NOTE: This is only a simulation!\n\
             Inst libc6 [2.39-0ubuntu8.3] (2.39-0ubuntu8.4 Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security [amd64]) []\n\
             Inst linux-image-6.8.0-50-generic (6.8.0-50.51 Ubuntu:24.04/noble-updates [amd64])\n\
             Conf libc6 (2.39-0ubuntu8.4 Ubuntu:24.04/noble-updates [amd64])\n",
        );
        assert!(!plan.loses);
        assert_eq!(plan.installs.len(), 2);
        assert_eq!(
            plan.installs[0],
            Offer {
                package: "libc6".into(),
                version: "2.39-0ubuntu8.4".into(),
                installed: "2.39-0ubuntu8.3".into(),
                security: true,
            }
        );
        assert_eq!(plan.installs[1].installed, "");
        let both = [
            named("libc6", "2.39-0ubuntu8.4"),
            named("linux-image-6.8.0-50-generic", "6.8.0-50.51"),
        ];
        assert!(plan.is(&both));
        assert!(!plan.is(&both[..1]), "more than was approved");
        assert!(!plan.is(&[both[0].clone(), named("other", "1")]));
        assert!(apt_plan("Remv old [1.0]\n").loses);
    }

    #[test]
    fn a_dnf_transaction_is_read_with_wrapped_rows() {
        let output = "\
Dependencies resolved.
================================================================================
 Package                 Arch     Version                 Repository       Size
================================================================================
Installing:
 kernel-core             x86_64   6.12.0-55.12.1.el10_0   baseos           18 M
Upgrading:
 openssl-libs            x86_64   1:3.2.2-16.el10         baseos          2.2 M
 python3-a-very-long-package-name-that-wraps
                         noarch   1.0-2.el10              appstream        10 k
     replacing  python3-old.noarch 0.9-1.el10
Installing dependencies:
 new-dependency          x86_64   1.0-1.el10              appstream        10 k

Transaction Summary
================================================================================
Install  2 Packages
Upgrade  2 Packages

Operation aborted.
";
        assert!(dnf_understood(output));
        let plan = dnf_plan(output);
        let found: Vec<(&str, &str)> = plan
            .installs
            .iter()
            .map(|offer| (offer.package.as_str(), offer.version.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("kernel-core.x86_64", "6.12.0-55.12.1.el10_0"),
                ("openssl-libs.x86_64", "1:3.2.2-16.el10"),
                (
                    "python3-a-very-long-package-name-that-wraps.noarch",
                    "1.0-2.el10"
                ),
                ("new-dependency.x86_64", "1.0-1.el10"),
            ]
        );
        assert!(!plan.loses);
        let removing = output.replace("Installing dependencies:", "Removing dependent packages:");
        assert!(dnf_plan(&removing).loses);
        assert!(!dnf_understood("Error: Failed to download metadata"));
        assert_eq!(dnf_plan("Nothing to do.\n"), Plan::default());
    }

    #[test]
    fn rpm_names_and_security_notices_match() {
        assert_eq!(
            nevra("openssl-libs.x86_64", "1:3.2.2-16.el10", true).as_deref(),
            Some("openssl-libs-1:3.2.2-16.el10.x86_64")
        );
        let security = dnf_security(
            "RLSA-2025:1 Important/Sec. openssl-libs-3.2.2-16.el10.x86_64\nRLBA-2025:2 bugfix bash-5.2-1.el10.x86_64\n",
        );
        assert_eq!(
            nevra("openssl-libs.x86_64", "1:3.2.2-16.el10", false).as_ref(),
            security.first()
        );
        assert_eq!(security.len(), 1);
        let versions = rpm_versions("bash.x86_64 0:5.2-1.el10\nopenssl.x86_64 1:3.2-1.el10\n");
        assert_eq!(versions["bash.x86_64"], "5.2-1.el10");
        assert_eq!(versions["openssl.x86_64"], "1:3.2-1.el10");
    }

    #[test]
    fn only_the_two_requests_are_understood() {
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"op":"search"}"#).unwrap(),
            Request::Search
        );
        for odd in [
            r#"{"op":"remove","packages":[]}"#,
            r#"{"op":"install","packages":[{"package":"a","version":"1","extra":"x"}]}"#,
            r#"{"op":"install"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(odd).is_err(), "{odd}");
        }
        for (package, valid) in [
            ("libc6:i386", true),
            ("gcc-14-base", true),
            ("libstdc++6", true),
            ("openssl-libs.x86_64", true),
            ("-o", false),
            ("--allow", false),
            ("a b", false),
            ("./local.deb", false),
            ("/tmp/x.rpm", false),
            ("a;b", false),
            ("", false),
        ] {
            assert_eq!(valid_package(package), valid, "{package}");
        }
        assert!(valid_version("1:3.2.2-16.el10_0~rc1+b2^git"));
        assert!(!valid_version("1.0 --force"));
        assert!(!valid_version("1/../x"));
    }
}
