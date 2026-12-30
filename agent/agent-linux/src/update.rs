//! Replaces this agent with a newer one. The agent's own account downloads; a helper that runs as
//! root for the length of one request checks everything again in a folder only root can reach,
//! installs, and has systemd put the old agent back unless the new one proves itself.

use std::{
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use midas_agent_core::{
    packages::Fetch,
    update::{Plan, RETRY, Refusal, System, Updates, file_name, spoken},
};
use midas_protocol::update::{Offer, Report};
use midas_release::{Key, Platform, Version};
use serde::{Deserialize, Serialize};

const ROOT: &str = "/var/lib/midas-agent-update";
/// Where the agent leaves what it downloaded.
const INCOMING: &str = "/var/lib/midas-agent/agent-update";
/// A copy of the old program. SELinux lets systemd start programs from here, not from /var/lib.
const RETURN: &str = "/usr/local/libexec/midas-agent-return";
const UNIT: &str = "midas-agent-return";
const UNITS: &str = "/etc/systemd/system";
const MAX_LINE: u64 = 1 << 20;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Prepare {
        release: String,
        signature: String,
        current_release: String,
        current_signature: String,
    },
    Launch,
    Confirm,
    Last,
    Told,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Answer {
    /// Why nothing was done.
    refused: Option<String>,
    /// The last attempt: version, outcome and reason.
    last: Option<(String, i32, String)>,
}

fn succeeds(program: &str, arguments: &[&str]) -> bool {
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

const PROGRAM: &str = "/usr/bin/midas-agent";

/// Whichever package manager owns the installed program; nothing for one that was only copied.
fn installed_by() -> Option<Platform> {
    if succeeds("/usr/bin/dpkg-query", &["-S", PROGRAM]) {
        Some(Platform::Debian)
    } else if succeeds("/usr/bin/rpm", &["-qf", PROGRAM]) {
        Some(Platform::RedHat)
    } else {
        None
    }
}

/// The same in the words of a release.
pub fn package() -> &'static str {
    match installed_by() {
        Some(Platform::Debian) => "linux-x64-deb",
        Some(Platform::RedHat) => "linux-x64-rpm",
        _ => "",
    }
}

fn running() -> io::Result<Version> {
    env!("CARGO_PKG_VERSION").parse().map_err(io::Error::other)
}

struct Root {
    platform: Platform,
}

/// Counted from the start of the timer, which is also when the machine starts: `OnBootSec` would be
/// over at once on a machine that has been running for longer.
fn timer(after: Duration) -> [(String, String); 2] {
    [
        (
            format!("{UNIT}.service"),
            format!(
                "[Unit]\nDescription=Puts the previous MIDAS agent back\n\n\
                 [Service]\nType=oneshot\nExecStart={RETURN} update-return\n"
            ),
        ),
        (
            format!("{UNIT}.timer"),
            format!(
                "[Unit]\nDescription=Puts the previous MIDAS agent back unless the new one works\n\n\
                 [Timer]\nOnActiveSec={}\nOnUnitInactiveSec={}\n\n[Install]\nWantedBy=timers.target\n",
                after.as_secs(),
                RETRY.as_secs()
            ),
        ),
    ]
}

impl System for Root {
    fn platform(&self) -> Platform {
        self.platform
    }

    /// Packages on Linux carry no signature of their own that would say more than the release's.
    fn trusted(&self, _: &Path) -> bool {
        true
    }

    fn installed(&self) -> Option<Version> {
        let output = Command::new(PROGRAM).arg("--version").output().ok()?;
        spoken(&output.stdout)
    }

    fn arm(&self, after: Duration) -> io::Result<()> {
        let copy = Path::new(RETURN);
        if let Some(folder) = copy.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let _ = std::fs::remove_file(copy);
        std::fs::copy(std::env::current_exe()?, copy)?;
        for (name, text) in timer(after) {
            std::fs::write(Path::new(UNITS).join(name), text)?;
        }
        let name = format!("{UNIT}.timer");
        match succeeds("systemctl", &["daemon-reload"])
            && succeeds("systemctl", &["enable", "--now", &name])
        {
            true => Ok(()),
            false => Err(io::Error::other("the timer could not be started")),
        }
    }

    fn disarm(&self) {
        let _ = succeeds("systemctl", &["disable", "--now", &format!("{UNIT}.timer")]);
        for (name, _) in timer(Duration::ZERO) {
            let _ = std::fs::remove_file(Path::new(UNITS).join(name));
        }
        let _ = std::fs::remove_file(RETURN);
        let _ = succeeds("systemctl", &["daemon-reload"]);
    }

    fn install(&self, file: &Path, back: bool) -> io::Result<()> {
        // A unit of its own outlives this helper and the agent, which the package restarts.
        let mut command = Command::new("systemd-run");
        command
            .args([
                "--unit=midas-agent-install",
                "--collect",
                "--quiet",
                "--setenv=DEBIAN_FRONTEND=noninteractive",
            ])
            .args(installer(self.platform, back))
            .arg(file)
            .stdin(Stdio::null());
        match command.status()?.success() {
            true => Ok(()),
            false => Err(io::Error::other("the installer could not be started")),
        }
    }
}

fn installer(platform: Platform, back: bool) -> &'static [&'static str] {
    match (platform, back) {
        (Platform::RedHat, false) => &["/usr/bin/rpm", "-U"],
        (Platform::RedHat, true) => &["/usr/bin/rpm", "-U", "--oldpackage", "--replacepkgs"],
        (_, false) => &[
            "/usr/bin/apt-get",
            "install",
            "-y",
            "--no-install-recommends",
            "-oDPkg::Lock::Timeout=600",
        ],
        (_, true) => &[
            "/usr/bin/apt-get",
            "install",
            "-y",
            "--no-install-recommends",
            "--allow-downgrades",
            "--reinstall",
            "-oDPkg::Lock::Timeout=600",
        ],
    }
}

fn updates() -> Result<Updates, String> {
    let publishers = midas_release::publishers();
    if publishers.is_empty() {
        return Err("this agent was built without a publisher's key".into());
    }
    let platform = installed_by().ok_or("this agent was not installed from a package")?;
    let failed = |error: io::Error| format!("{ROOT}: {error}");
    let updates = Updates::open(
        ROOT.into(),
        publishers,
        running().map_err(failed)?,
        Arc::new(Root { platform }),
    );
    private(Path::new(ROOT)).map_err(failed)?;
    updates.map_err(failed)
}

#[cfg(unix)]
fn private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn private(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Copies what the agent downloaded. Whatever lies there, only the signed bytes are used later.
fn collect(folder: PathBuf, names: Vec<(Vec<u8>, String)>) -> Fetch {
    Arc::new(move |wanted, target| {
        let name = names
            .iter()
            .find(|(hash, _)| *hash == wanted.sha256)
            .map(|(_, name)| name)
            .ok_or(io::ErrorKind::NotFound)?;
        let path = folder.join(name);
        let mut from = regular(&path)?.take(wanted.size + 1);
        io::copy(&mut from, &mut std::fs::File::create(target)?).map(|_| ())
    })
}

/// Neither a pipe that would hold root up nor a link to somewhere else, also when the agent's
/// account exchanges the file at this moment.
#[cfg(unix)]
fn regular(path: &Path) -> io::Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = std::fs::File::from(open(path, flags, Mode::empty())?);
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(io::ErrorKind::InvalidInput.into()),
    }
}

#[cfg(not(unix))]
fn regular(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(path)
}

fn named(plan: &Plan) -> Vec<(Vec<u8>, String)> {
    std::iter::once(&plan.package)
        .chain(&plan.back)
        .map(|package| {
            let hash = (0..32)
                .filter_map(|at| {
                    u8::from_str_radix(package.sha256.get(2 * at..2 * at + 2)?, 16).ok()
                })
                .collect();
            (hash, file_name(package))
        })
        .collect()
}

fn serve(request: Request, config: &Path) -> Result<Answer, String> {
    if !crate::updates::trusted(config).is_some_and(|config| config.agent_updates) {
        return Err(
            "agent updates are off, or others than root can change the configuration".into(),
        );
    }
    let updates = updates()?;
    let refused = |result: Result<(), Refusal>| Answer {
        refused: result.err().map(Into::into),
        ..Answer::default()
    };
    Ok(match request {
        Request::Prepare {
            release,
            signature,
            current_release,
            current_signature,
        } => {
            let offer = Offer {
                release,
                signature,
                current_release,
                current_signature,
            };
            let platform = installed_by().ok_or("not installed from a package")?;
            let version = running().map_err(|error| error.to_string())?;
            let plan = Plan::of(&offer, &midas_release::publishers(), version, platform);
            refused(
                plan.and_then(|plan| {
                    updates.prepare(&offer, &collect(INCOMING.into(), named(&plan)))
                }),
            )
        }
        Request::Launch => refused(updates.launch()),
        Request::Confirm => {
            updates.confirm();
            Answer::default()
        }
        Request::Last => Answer {
            last: updates
                .last()
                .map(|report| (report.version, report.outcome, report.reason)),
            ..Answer::default()
        },
        Request::Told => {
            updates.told();
            Answer::default()
        }
    })
}

/// The helper: one request on standard input, one answer on standard output.
pub fn help(config: &Path) -> Result<(), String> {
    let failed = |error: io::Error| error.to_string();
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(MAX_LINE)
        .read_line(&mut line)
        .map_err(failed)?;
    let request = serde_json::from_str(&line).map_err(|error| error.to_string())?;
    let answer = serve(request, config)?;
    let text = serde_json::to_string(&answer).map_err(|error| error.to_string())? + "\n";
    io::stdout().write_all(text.as_bytes()).map_err(failed)
}

/// What the timer runs.
pub fn undo(_: &Path) -> Result<(), String> {
    updates()?.undo().map_err(|error| error.to_string())
}

/// The agent's side: it downloads and asks.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct Client<A> {
    folder: PathBuf,
    publishers: Vec<Key>,
    platform: Platform,
    ask: A,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl<A: Fn(&[u8]) -> io::Result<Vec<u8>> + Send + Sync + 'static> Client<A> {
    fn send(&self, request: &Request) -> io::Result<Answer> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        let answer = (self.ask)(&line)?;
        if answer.is_empty() {
            return Err(io::Error::other("the helper refused the request"));
        }
        Ok(serde_json::from_slice(&answer)?)
    }

    fn asked(&self, request: &Request) -> Result<(), Refusal> {
        match self.send(request) {
            Ok(Answer { refused: None, .. }) => Ok(()),
            Ok(Answer {
                refused: Some(reason),
                ..
            }) => {
                tracing::warn!(reason, "the update helper refused");
                Err("helper_refused")
            }
            Err(error) => {
                tracing::error!(%error, "the update helper did not answer");
                Err("no_helper")
            }
        }
    }

    fn download(&self, plan: &Plan, fetch: &Fetch) -> Result<(), Refusal> {
        std::fs::create_dir_all(&self.folder).map_err(|_| "storage")?;
        for ((sha256, name), package) in named(plan)
            .into_iter()
            .zip(std::iter::once(&plan.package).chain(&plan.back))
        {
            let wanted = midas_protocol::patches::Package {
                sha256,
                size: package.size,
                name: package.name.clone(),
                ..Default::default()
            };
            fetch(&wanted, &self.folder.join(name)).map_err(|error| {
                tracing::warn!(%error, "a release could not be downloaded");
                "download"
            })?;
        }
        Ok(())
    }
}

impl<A: Fn(&[u8]) -> io::Result<Vec<u8>> + Send + Sync + 'static> midas_agent_core::update::Backend
    for Client<A>
{
    fn prepare(&self, offer: &Offer, fetch: &Fetch) -> Result<(), Refusal> {
        let version = running().map_err(|_| "contents")?;
        // The helper checks it again; this only spares a useless download.
        let plan = Plan::of(offer, &self.publishers, version, self.platform)?;
        let result = self.download(&plan, fetch).and_then(|()| {
            self.asked(&Request::Prepare {
                release: offer.release.clone(),
                signature: offer.signature.clone(),
                current_release: offer.current_release.clone(),
                current_signature: offer.current_signature.clone(),
            })
        });
        let _ = std::fs::remove_dir_all(&self.folder);
        result
    }

    fn launch(&self) -> Result<(), Refusal> {
        self.asked(&Request::Launch)
    }

    fn confirm(&self) {
        let _ = self.asked(&Request::Confirm);
    }

    fn last(&self) -> Option<Report> {
        let (version, outcome, reason) = self.send(&Request::Last).ok()?.last?;
        Some(Report {
            version,
            outcome,
            reason,
        })
    }

    fn told(&self) {
        let _ = self.asked(&Request::Told);
    }
}

#[cfg(unix)]
pub fn open(folder: PathBuf) -> io::Result<Option<Arc<dyn midas_agent_core::update::Backend>>> {
    use std::os::unix::net::UnixStream;

    let publishers = midas_release::publishers();
    let Some(platform) = installed_by().filter(|_| !publishers.is_empty()) else {
        return Ok(None);
    };
    let ask = |line: &[u8]| {
        let mut stream = UnixStream::connect("/run/midas-agent-update.sock")?;
        stream.write_all(line)?;
        let mut answer = Vec::new();
        stream.take(MAX_LINE).read_to_end(&mut answer)?;
        Ok(answer)
    };
    Ok(Some(Arc::new(Client {
        folder,
        publishers,
        platform,
        ask,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use midas_agent_core::update::Backend;
    use std::sync::Mutex;

    #[test]
    fn the_old_agent_returns_after_a_restart_of_the_machine_as_well() {
        let [(service, run), (timer, when)] = timer(Duration::from_secs(900));
        assert_eq!(
            (service.as_str(), timer.as_str()),
            ("midas-agent-return.service", "midas-agent-return.timer")
        );
        assert!(run.contains("ExecStart=/usr/local/libexec/midas-agent-return update-return\n"));
        assert!(when.contains("OnActiveSec=900\nOnUnitInactiveSec=600\n"));
        assert!(when.contains("WantedBy=timers.target"));
        for platform in [Platform::Debian, Platform::RedHat] {
            assert!(
                !installer(platform, false)
                    .iter()
                    .any(|word| word.contains("down") || word.contains("old"))
            );
            assert!(
                installer(platform, true)
                    .iter()
                    .any(|word| word.contains("down") || word.contains("old"))
            );
        }
    }

    #[test]
    fn root_takes_only_plain_files_and_no_more_than_was_announced() {
        let folder = std::env::temp_dir().join(format!("midas-incoming-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("folder")).unwrap();
        std::fs::write(folder.join("file"), "x".repeat(100)).unwrap();
        let names = vec![(vec![1], "file".to_owned()), (vec![2], "folder".to_owned())];
        let fetch = collect(folder.clone(), names);
        let wanted = |hash| midas_protocol::patches::Package {
            sha256: vec![hash],
            size: 10,
            ..Default::default()
        };
        let target = folder.join("target");
        fetch(&wanted(1), &target).unwrap();
        assert_eq!(
            std::fs::metadata(&target).unwrap().len(),
            11,
            "one too many shows it"
        );
        assert!(fetch(&wanted(2), &target).is_err());
        assert!(fetch(&wanted(3), &target).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.join("file"), folder.join("link")).unwrap();
            let fetch = collect(folder.clone(), vec![(vec![4], "link".to_owned())]);
            assert!(
                fetch(&wanted(4), &target).is_err(),
                "a link is not followed"
            );
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_helper_that_refuses_or_is_missing_stops_the_update() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let client = |answer: &'static str| {
            let asked = asked.clone();
            Client {
                folder: std::env::temp_dir().join("midas-unused"),
                publishers: Vec::new(),
                platform: Platform::Debian,
                ask: move |line: &[u8]| {
                    asked
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(line).into_owned());
                    Ok(answer.as_bytes().to_vec())
                },
            }
        };
        assert_eq!(
            client("{\"refused\":null,\"last\":null}\n").launch(),
            Ok(())
        );
        assert_eq!(
            client("{\"refused\":\"busy\",\"last\":null}\n").launch(),
            Err("helper_refused")
        );
        assert_eq!(client("").launch(), Err("no_helper"));
        assert_eq!(*asked.lock().unwrap(), vec!["{\"op\":\"launch\"}\n"; 3]);
        let report = client("{\"refused\":null,\"last\":[\"1.2.0\",3,\"unproven\"]}\n")
            .last()
            .unwrap();
        assert_eq!(
            (
                report.version.as_str(),
                report.outcome,
                report.reason.as_str()
            ),
            ("1.2.0", 3, "unproven")
        );
        let fetch: Fetch = Arc::new(|_, _| panic!("nothing is downloaded without a signature"));
        assert_eq!(
            client("").prepare(&Offer::default(), &fetch),
            Err("signature")
        );
    }
}
