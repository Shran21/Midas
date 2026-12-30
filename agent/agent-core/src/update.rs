//! The agent's own updates. A release counts only with its publisher's signature. The package of
//! the running version is kept beside the new one, and a process of its own puts it back unless
//! the new version proves itself in time.

use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use midas_protocol::{
    Body,
    patches::Package as Wanted,
    update::{Offer, Outcome, Report},
};
use midas_release::{Error as Bad, Key, Package, Platform, Release, Signed, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::packages::Fetch;

/// How long the new version has until the old one is put back.
pub const PATIENCE: Duration = Duration::from_secs(900);
/// A connection that lasts this long is the proof.
pub const PROOF: Duration = Duration::from_secs(120);
/// How long a way back that did not work waits for the next attempt.
pub const RETRY: Duration = Duration::from_secs(600);
const STATE: &str = "state.json";

/// What only the operating system can do.
/// The version in what a program of ours prints for `--version`.
pub fn spoken(output: &[u8]) -> Option<Version> {
    let text = std::str::from_utf8(output).ok()?;
    text.split_whitespace().last()?.parse().ok()
}

pub trait System: Send + Sync + 'static {
    fn platform(&self) -> Platform;
    /// Whether the system itself vouches for the installer, where it has a say.
    fn trusted(&self, file: &Path) -> bool;
    /// The version of the installed program, which is not always the one that asks.
    fn installed(&self) -> Option<Version>;
    /// Has `undo` called by another process after this time and then every `RETRY`, whatever
    /// happens to this one.
    fn arm(&self, after: Duration) -> io::Result<()>;
    fn disarm(&self);
    /// Starts the installer, which ends this process. `back` permits an older version.
    fn install(&self, file: &Path, back: bool) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// Everything is checked; the installer has not been started.
    Ready,
    Installing,
    /// The old version was put back.
    Returned,
    /// Nothing could be put back, or nothing had to be.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    phase: Phase,
    from: Version,
    to: Version,
    reason: String,
    offer: Documents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Documents {
    new: Signed,
    /// Missing when the publisher does not allow a return to the running version.
    current: Option<Signed>,
}

/// Why nothing was installed, as the server and the panel know it.
pub type Refusal = &'static str;

pub struct Updates {
    folder: PathBuf,
    publishers: Vec<Key>,
    current: Version,
    system: Arc<dyn System>,
    turn: Mutex<()>,
}

fn named(error: Bad) -> Refusal {
    match error {
        Bad::Signature => "signature",
        Bad::Contents => "contents",
        Bad::Platform => "platform",
        Bad::NotNewer => "not_newer",
        Bad::TooOld => "too_old",
    }
}

/// Byte for byte what the publisher signed.
fn genuine(package: &Package, path: &Path) -> io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let (mut size, mut buffer) = (0, vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => {
                hash.update(&buffer[..read]);
                size += read as u64;
            }
        }
    }
    let hash: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(size == package.size && hash == package.sha256)
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .filter_map(|at| u8::from_str_radix(hex.get(2 * at..2 * at + 2)?, 16).ok())
        .collect()
}

/// Its own hash and extension only, never a name somebody else chose.
pub fn file_name(package: &Package) -> String {
    let extension = match package.platform {
        Platform::Windows => "msi",
        Platform::Debian => "deb",
        Platform::RedHat => "rpm",
    };
    format!("{}.{extension}", package.sha256)
}

/// What an offer means for a device, once both signatures hold.
pub struct Plan {
    pub version: Version,
    pub package: Package,
    /// The package of the running version; missing when the publisher rules a return out.
    pub back: Option<Package>,
    new: Signed,
    current: Signed,
}

impl Plan {
    pub fn of(
        offer: &Offer,
        publishers: &[Key],
        running: Version,
        platform: Platform,
    ) -> Result<Self, Refusal> {
        let new = Signed {
            release: offer.release.clone(),
            signature: offer.signature.clone(),
        };
        let release = new.open(publishers).map_err(named)?;
        let package = release.step_from(running, platform).map_err(named)?.clone();
        let current = Signed {
            release: offer.current_release.clone(),
            signature: offer.current_signature.clone(),
        };
        let previous = current.open(publishers).map_err(|_| "no_return")?;
        if previous.version != running {
            return Err("no_return");
        }
        let back = previous.package(platform).map_err(|_| "no_return")?.clone();
        Ok(Self {
            version: release.version,
            package,
            back: release.allows_return_to(running).is_ok().then_some(back),
            new,
            current,
        })
    }
}

impl Updates {
    /// The folder has to be out of reach for everybody but the administrators.
    pub fn open(
        folder: PathBuf,
        publishers: Vec<Key>,
        current: Version,
        system: Arc<dyn System>,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(&folder)?;
        Ok(Self {
            folder,
            publishers,
            current,
            system,
            turn: Mutex::default(),
        })
    }

    fn state(&self) -> Option<State> {
        serde_json::from_slice(&std::fs::read(self.folder.join(STATE)).ok()?).ok()
    }

    fn keep(&self, state: &State) -> io::Result<()> {
        let fresh = self.folder.join("state.new");
        let mut file = std::fs::File::create(&fresh)?;
        serde_json::to_writer(&mut file, state)?;
        file.sync_all()?;
        std::fs::rename(fresh, self.folder.join(STATE))
    }

    fn open_release(&self, signed: &Signed) -> Result<Release, Refusal> {
        signed.open(&self.publishers).map_err(named)
    }

    fn place(&self, package: &Package) -> PathBuf {
        self.folder.join(file_name(package))
    }

    fn bring(&self, package: &Package, fetch: &Fetch) -> Result<PathBuf, Refusal> {
        let path = self.place(package);
        if genuine(package, &path).unwrap_or(false) {
            return Ok(path);
        }
        let partial = path.with_extension("part");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&partial);
        let wanted = Wanted {
            sha256: bytes(&package.sha256),
            size: package.size,
            name: package.name.clone(),
            ..Wanted::default()
        };
        if let Err(error) = fetch(&wanted, &partial) {
            tracing::warn!(%error, "a release could not be downloaded");
            let _ = std::fs::remove_file(&partial);
            return Err("download");
        }
        if !genuine(package, &partial).unwrap_or(false) {
            let _ = std::fs::remove_file(&partial);
            return Err("package");
        }
        std::fs::rename(&partial, &path).map_err(|_| "storage")?;
        if !self.system.trusted(&path) {
            let _ = std::fs::remove_file(&path);
            return Err("publisher");
        }
        Ok(path)
    }

    fn sweep(&self, keep: &[PathBuf]) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return;
        };
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let ours = path
                .extension()
                .is_some_and(|kind| ["msi", "deb", "rpm", "part"].iter().any(|own| kind == *own));
            if ours && !keep.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Checks and stores everything. Afterwards only `launch` is left.
    pub fn prepare(&self, offer: &Offer, fetch: &Fetch) -> Result<(), Refusal> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        if self.state().is_some() {
            return Err("busy");
        }
        let plan = Plan::of(
            offer,
            &self.publishers,
            self.current,
            self.system.platform(),
        )?;
        let mut kept = Vec::new();
        if let Some(back) = &plan.back {
            kept.push(self.bring(back, fetch).map_err(|reason| match reason {
                "package" | "publisher" => "no_return",
                other => other,
            })?);
        }
        kept.push(self.bring(&plan.package, fetch)?);
        self.sweep(&kept);
        self.keep(&State {
            phase: Phase::Ready,
            from: self.current,
            to: plan.version,
            reason: String::new(),
            offer: Documents {
                new: plan.new,
                current: plan.back.is_some().then_some(plan.current),
            },
        })
        .map_err(|_| "storage")
    }

    /// Hands over to the installer. The way back is arranged before anything changes.
    pub fn launch(&self) -> Result<(), Refusal> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = self.state().ok_or("busy")?;
        if state.phase != Phase::Ready {
            return Err("busy");
        }
        let started = self.start(&mut state);
        if started.is_err() {
            self.system.disarm();
            let _ = std::fs::remove_file(self.folder.join(STATE));
        }
        started
    }

    fn start(&self, state: &mut State) -> Result<(), Refusal> {
        // Whatever happened to the file meanwhile, only the signed one is started.
        let release = self.open_release(&state.offer.new)?;
        let package = release
            .step_from(self.current, self.system.platform())
            .map_err(named)?;
        let path = self.place(package);
        if !genuine(package, &path).unwrap_or(false) {
            return Err("package");
        }
        self.system.arm(PATIENCE).map_err(|error| {
            tracing::error!(%error, "the way back could not be arranged");
            "no_return"
        })?;
        state.phase = Phase::Installing;
        self.keep(state).map_err(|_| "storage")?;
        self.system.install(&path, false).map_err(|error| {
            tracing::error!(%error, "the installer could not be started");
            "installer"
        })
    }

    /// The new version has proved itself.
    pub fn confirm(&self) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = self.state()
            && state.phase == Phase::Installing
            && state.to == self.current
        {
            let _ = std::fs::remove_file(self.folder.join(STATE));
            self.system.disarm();
            self.sweep(&[]);
            tracing::info!(version = %self.current, "agent update confirmed");
        }
    }

    /// Called by the process that was armed; does nothing once the new version is confirmed.
    pub fn undo(&self) -> io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut state) = self.state().filter(|state| match state.phase {
            Phase::Installing => true,
            // The installer failed or was cut off on the way back.
            Phase::Returned => self
                .system
                .installed()
                .is_some_and(|version| version != state.from),
            Phase::Ready | Phase::Failed => false,
        }) else {
            return Ok(());
        };
        state.reason = "unproven".into();
        let back = state.offer.current.as_ref().and_then(|current| {
            let release = self.open_release(&state.offer.new).ok()?;
            release.allows_return_to(state.from).ok()?;
            let previous = self.open_release(current).ok()?;
            let package = previous.package(self.system.platform()).ok()?.clone();
            let path = self.place(&package);
            (previous.version == state.from && genuine(&package, &path).unwrap_or(false))
                .then_some(path)
        });
        let Some(path) = back else {
            state.phase = Phase::Failed;
            return self.keep(&state);
        };
        state.phase = Phase::Returned;
        self.keep(&state)?;
        self.system.install(&path, true).inspect_err(|_| {
            state.phase = Phase::Installing;
            let _ = self.keep(&state);
        })
    }

    /// What there is to tell about the last attempt, once this process runs again.
    pub fn last(&self) -> Option<Report> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let state = self.state()?;
        let (outcome, reason) = match state.phase {
            // The installer gave up and left the old version; or it never began.
            Phase::Installing if state.from == self.current => (Outcome::Failed, "installer"),
            Phase::Ready => (Outcome::Refused, "interrupted"),
            Phase::Returned if state.from == self.current => {
                (Outcome::Returned, state.reason.as_str())
            }
            Phase::Failed => (Outcome::Failed, state.reason.as_str()),
            // On trial, or the way back is still under way.
            Phase::Installing | Phase::Returned => return None,
        };
        Some(Report {
            version: state.to.to_string(),
            outcome: outcome as i32,
            reason: reason.to_owned(),
        })
    }

    /// The server knows; the next offer may come.
    pub fn told(&self) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let _ = std::fs::remove_file(self.folder.join(STATE));
        self.system.disarm();
        self.sweep(&[]);
    }
}

/// The privileged side, which may be another process.
pub trait Backend: Send + Sync + 'static {
    fn prepare(&self, offer: &Offer, fetch: &Fetch) -> Result<(), Refusal>;
    fn launch(&self) -> Result<(), Refusal>;
    fn confirm(&self);
    fn last(&self) -> Option<Report>;
    fn told(&self);
}

impl Backend for Updates {
    fn prepare(&self, offer: &Offer, fetch: &Fetch) -> Result<(), Refusal> {
        Self::prepare(self, offer, fetch)
    }
    fn launch(&self) -> Result<(), Refusal> {
        Self::launch(self)
    }
    fn confirm(&self) {
        Self::confirm(self);
    }
    fn last(&self) -> Option<Report> {
        Self::last(self)
    }
    fn told(&self) {
        Self::told(self);
    }
}

#[derive(Clone)]
pub struct Host {
    pub backend: Arc<dyn Backend>,
    pub fetch: Fetch,
}

/// The updates of one connection.
pub(crate) struct Engine {
    host: Host,
    messages: mpsc::UnboundedSender<Step>,
    waiting: mpsc::UnboundedReceiver<Step>,
    working: bool,
}

enum Step {
    Told(Report),
    Ready(String),
    Refused(String, Refusal),
}

impl Engine {
    pub fn new(host: Host) -> Self {
        let (messages, waiting) = mpsc::unbounded_channel();
        let (sender, backend) = (messages.clone(), host.backend.clone());
        tokio::task::spawn_blocking(move || {
            if let Some(report) = backend.last() {
                let _ = sender.send(Step::Told(report));
            }
        });
        Self {
            host,
            messages,
            waiting,
            working: false,
        }
    }

    pub fn offered(&mut self, offer: Offer) {
        if self.working {
            return;
        }
        self.working = true;
        let (host, messages) = (self.host.clone(), self.messages.clone());
        tokio::task::spawn_blocking(move || {
            // Only for the answer; what counts is checked with the signature.
            let version = serde_json::from_str::<Release>(&offer.release)
                .map(|release| release.version.to_string())
                .unwrap_or_default();
            let step = match host.backend.prepare(&offer, &host.fetch) {
                Ok(()) => Step::Ready(version),
                Err(reason) => Step::Refused(version, reason),
            };
            let _ = messages.send(step);
        });
    }

    /// The next message, and whether the installer is to be started once it is sent.
    pub async fn next(&mut self) -> Option<(Body, After)> {
        let report = |version, outcome: Outcome, reason: &str| {
            Body::AgentReport(Report {
                version,
                outcome: outcome as i32,
                reason: reason.to_owned(),
            })
        };
        Some(match self.waiting.recv().await? {
            Step::Told(last) => (Body::AgentReport(last), After::Forget),
            Step::Ready(version) => (report(version, Outcome::Installing, ""), After::Launch),
            Step::Refused(version, reason) => {
                self.working = false;
                tracing::warn!(version, reason, "agent release refused");
                (report(version, Outcome::Refused, reason), After::Nothing)
            }
        })
    }

    pub async fn after(&self, after: After) {
        let backend = self.host.backend.clone();
        let work = move || match after {
            After::Nothing => {}
            After::Forget => backend.told(),
            After::Launch => {
                if let Err(reason) = backend.launch() {
                    tracing::error!(reason, "the agent update could not be started");
                }
            }
        };
        let _ = tokio::task::spawn_blocking(work).await;
    }

    pub fn confirm(&self) {
        let backend = self.host.backend.clone();
        tokio::task::spawn_blocking(move || backend.confirm());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    Nothing,
    Forget,
    Launch,
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Fake {
        did: Mutex<Vec<String>>,
        distrusts: AtomicBool,
        broken: AtomicBool,
        installed: Mutex<Option<Version>>,
    }

    impl Fake {
        fn note(&self, what: String) {
            self.did.lock().unwrap().push(what);
        }
        fn took(&self) -> Vec<String> {
            std::mem::take(&mut *self.did.lock().unwrap())
        }
    }

    impl System for Fake {
        fn platform(&self) -> Platform {
            Platform::Debian
        }
        fn trusted(&self, _: &Path) -> bool {
            !self.distrusts.load(Ordering::Relaxed)
        }
        fn installed(&self) -> Option<Version> {
            *self.installed.lock().unwrap()
        }
        fn arm(&self, after: Duration) -> io::Result<()> {
            assert_eq!(after, PATIENCE);
            self.note("arm".into());
            Ok(())
        }
        fn disarm(&self) {
            self.note("disarm".into());
        }
        fn install(&self, file: &Path, back: bool) -> io::Result<()> {
            if self.broken.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let text = std::fs::read_to_string(file)?;
            self.note(format!("install {text}{}", if back { " back" } else { "" }));
            Ok(())
        }
    }

    struct Trial {
        folder: PathBuf,
        pair: Ed25519KeyPair,
        system: Arc<Fake>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn text(version: Version) -> String {
        format!("package {version}")
    }

    impl Trial {
        fn new() -> Self {
            Self {
                folder: std::env::temp_dir().join(format!("midas-update-{}", uuid::Uuid::new_v4())),
                pair: Ed25519KeyPair::from_seed_unchecked(&[5; 32]).unwrap(),
                system: Arc::default(),
                asked: Arc::default(),
            }
        }

        fn running(&self, current: Version) -> Updates {
            let key = BASE64.encode(self.pair.public_key()).parse().unwrap();
            Updates::open(self.folder.clone(), vec![key], current, self.system.clone()).unwrap()
        }

        fn signed(&self, version: Version, rollback_to: Version) -> Signed {
            let content = text(version);
            let hash = Sha256::digest(content.as_bytes());
            let package = Package {
                platform: Platform::Debian,
                name: format!("midas-agent_{version}.deb"),
                size: content.len() as u64,
                sha256: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
            };
            let created = "2026-12-31T10:00:00Z".to_owned();
            let release = Release::new(version, rollback_to, created, vec![package]).unwrap();
            let text = serde_json::to_string(&release).unwrap();
            let signature = self.pair.sign(&midas_release::to_sign(&text));
            Signed::new(text, signature.as_ref())
        }

        fn offer(&self, to: Version, rollback_to: Version, from: Version) -> Offer {
            let (new, current) = (self.signed(to, rollback_to), self.signed(from, from));
            Offer {
                release: new.release,
                signature: new.signature,
                current_release: current.release,
                current_signature: current.signature,
            }
        }

        /// A server that has these versions, or something else in their place.
        fn fetch(&self, instead: Option<&'static str>) -> Fetch {
            let asked = self.asked.clone();
            Arc::new(move |package, path| {
                asked.lock().unwrap().push(package.name.clone());
                let version = package.name.replace("midas-agent_", "").replace(".deb", "");
                let content = text(version.parse().unwrap());
                std::fs::write(path, instead.map_or(content, Into::into))
            })
        }
    }

    const OLD: Version = Version(1, 0, 0);
    const NEW: Version = Version(1, 1, 0);

    #[test]
    fn a_good_release_is_installed_and_confirmed() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        old.prepare(&trial.offer(NEW, OLD, OLD), &trial.fetch(None))
            .unwrap();
        assert_eq!(
            old.prepare(&trial.offer(NEW, OLD, OLD), &trial.fetch(None)),
            Err("busy")
        );
        old.launch().unwrap();
        assert_eq!(trial.system.took(), ["arm", "install package 1.1.0"]);
        assert_eq!(trial.asked.lock().unwrap().len(), 2, "the way back as well");
        let new = trial.running(NEW);
        assert_eq!(new.last(), None, "still on trial");
        new.confirm();
        assert_eq!(trial.system.took(), ["disarm"]);
        assert!(new.state().is_none());
        // The armed process may come all the same.
        old.undo().unwrap();
        assert_eq!(trial.system.took(), Vec::<String>::new());
    }

    #[test]
    fn a_release_that_does_not_prove_itself_gives_way_to_the_old_one() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        old.prepare(&trial.offer(NEW, OLD, OLD), &trial.fetch(None))
            .unwrap();
        old.launch().unwrap();
        trial.system.took();
        old.undo().unwrap();
        assert_eq!(trial.system.took(), ["install package 1.0.0 back"]);
        assert_eq!(trial.running(NEW).last(), None, "not there yet");
        let report = old.last().unwrap();
        assert_eq!(report.outcome(), Outcome::Returned);
        assert_eq!(
            (report.version.as_str(), report.reason.as_str()),
            ("1.1.0", "unproven")
        );
        old.told();
        assert_eq!(old.last(), None);
        assert_eq!(std::fs::read_dir(&trial.folder).unwrap().count(), 0);
    }

    #[test]
    fn a_way_back_that_fails_is_tried_again_until_the_old_version_is_there() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        old.prepare(&trial.offer(NEW, OLD, OLD), &trial.fetch(None))
            .unwrap();
        old.launch().unwrap();
        trial.system.took();
        trial.system.broken.store(true, Ordering::Relaxed);
        assert!(old.undo().is_err(), "another installer is at work");
        trial.system.broken.store(false, Ordering::Relaxed);
        for installed in [NEW, NEW, OLD] {
            *trial.system.installed.lock().unwrap() = Some(installed);
            old.undo().unwrap();
        }
        assert_eq!(
            trial.system.took(),
            ["install package 1.0.0 back", "install package 1.0.0 back"]
        );
        assert_eq!(old.last().unwrap().outcome(), Outcome::Returned);
        assert_eq!(spoken(b"midas-agent-linux 1.0.0\n"), Some(OLD));
        assert_eq!(spoken(b""), None);
    }

    #[test]
    fn nothing_goes_back_further_than_the_publisher_allows() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        old.prepare(&trial.offer(NEW, NEW, OLD), &trial.fetch(None))
            .unwrap();
        assert_eq!(*trial.asked.lock().unwrap(), ["midas-agent_1.1.0.deb"]);
        old.launch().unwrap();
        trial.system.took();
        old.undo().unwrap();
        assert_eq!(trial.system.took(), Vec::<String>::new());
        assert_eq!(
            trial.running(NEW).last().unwrap().outcome(),
            Outcome::Failed
        );
    }

    #[test]
    fn whatever_is_not_the_publishers_changes_nothing() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        let good = || trial.offer(NEW, OLD, OLD);
        let refused = |offer: &Offer, instead| {
            let refusal = old.prepare(offer, &trial.fetch(instead)).unwrap_err();
            assert!(old.state().is_none());
            assert_eq!(old.launch(), Err("busy"));
            refusal
        };
        let mut changed = good();
        changed.release = changed.release.replace("1.1.0", "1.2.0");
        assert_eq!(refused(&changed, None), "signature");
        let mut stranger = Trial::new();
        stranger.pair = Ed25519KeyPair::from_seed_unchecked(&[6; 32]).unwrap();
        assert_eq!(refused(&stranger.offer(NEW, OLD, OLD), None), "signature");
        assert_eq!(refused(&good(), Some("another program")), "no_return");
        assert_eq!(
            refused(&trial.offer(NEW, NEW, OLD), Some("another")),
            "package"
        );
        assert_eq!(refused(&trial.offer(OLD, OLD, OLD), None), "not_newer");
        let older = trial.offer(Version(0, 9, 0), Version(0, 9, 0), OLD);
        assert_eq!(refused(&older, None), "not_newer", "a stale release");
        let mut without = good();
        without.current_signature.clear();
        assert_eq!(refused(&without, None), "no_return");
        let other = trial.offer(NEW, OLD, Version(0, 9, 0));
        assert_eq!(refused(&other, None), "no_return", "not what runs here");
        trial.system.distrusts.store(true, Ordering::Relaxed);
        assert_eq!(refused(&trial.offer(NEW, NEW, OLD), None), "publisher");
        assert_eq!(trial.system.took(), Vec::<String>::new());
        assert_eq!(std::fs::read_dir(&trial.folder).unwrap().count(), 0);
    }

    #[test]
    fn an_installer_that_fails_leaves_the_old_version_and_says_so() {
        let trial = Trial::new();
        let old = trial.running(OLD);
        let offer = trial.offer(NEW, OLD, OLD);
        old.prepare(&offer, &trial.fetch(None)).unwrap();
        // Somebody exchanged the file after it was checked.
        let new = trial.signed(NEW, OLD).open(&old.publishers).unwrap();
        std::fs::write(old.place(&new.packages[0]), "another").unwrap();
        assert_eq!(old.launch(), Err("package"));
        assert_eq!(trial.system.took(), ["disarm"]);

        old.prepare(&offer, &trial.fetch(None)).unwrap();
        trial.system.broken.store(true, Ordering::Relaxed);
        assert_eq!(old.launch(), Err("installer"));
        assert_eq!(trial.system.took(), ["arm", "disarm"]);
        trial.system.broken.store(false, Ordering::Relaxed);

        // It began, took everything back, and the old version starts again.
        old.prepare(&offer, &trial.fetch(None)).unwrap();
        old.launch().unwrap();
        let report = trial.running(OLD).last().unwrap();
        assert_eq!(report.outcome(), Outcome::Failed);
        assert_eq!(report.reason, "installer");
    }
}
