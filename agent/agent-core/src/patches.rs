//! Updates of this device's operating system and applications. The agent searches once a day and on request, and
//! reports what is missing. It installs only what a grant signed for this connection names. An
//! installation cannot be cut off safely, so it outlives the connection that started it: its
//! result is kept on the disk and given to whoever asks later.

use std::{
    collections::VecDeque,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use midas_protocol::{
    Body, Welcome,
    patches::{
        Access, Challenge, Deliver, Item, ItemResult, MAX_ITEMS, MAX_MISSING, Missing, Outcome,
        Phase, Prepare, Progress, Query, REPORTED, Report, Source,
    },
    script,
};
use midas_remote_auth::{
    Connection, Error, SignedGrant,
    patches::{items_digest, verify},
};
use prost::Message;
use tokio::sync::{Notify, mpsc, watch};
use uuid::Uuid;

use crate::{
    packages::{Incoming, Library},
    script::journal::Journal,
};

const DELIVERY: Duration = Duration::from_secs(30);
pub const SEARCH_EVERY: Duration = Duration::from_secs(24 * 3600);
/// A failed search is tried again sooner.
const RETRY_EVERY: Duration = Duration::from_secs(3600);

pub struct Installed {
    pub results: Vec<ItemResult>,
    pub restart: bool,
}

/// What one search found. The list covers only the sources that were available.
#[derive(Default)]
pub struct Searched {
    pub sources: Vec<Source>,
    pub missing: Vec<Missing>,
    /// The installation this search followed; filled in by the engine.
    pub after: Option<Uuid>,
}

/// The platform's own update mechanisms. Both calls may take long and run on their own threads.
pub trait Updater: Send + Sync + 'static {
    /// What the device's configured sources offer and is not installed.
    fn search(&self) -> Searched;
    /// Downloads and installs exactly these.
    fn install(&self, items: &[(Uuid, i32)]) -> Result<Installed, i32>;
}

type Found = Option<Arc<(u64, Instant, Searched)>>;

#[derive(Clone)]
pub struct Host {
    updater: Arc<dyn Updater>,
    journal: Arc<Journal>,
    results: PathBuf,
    tenant: Uuid,
    device: Uuid,
    found: watch::Sender<Found>,
    /// The customer's package library, when the configuration turns it on.
    library: Option<Arc<Library>>,
    offered: watch::Sender<Found>,
    wake: Arc<Notify>,
    /// Searching and installing never overlap. Holds the last installation that ended.
    working: Arc<Mutex<Option<Uuid>>>,
}

impl Host {
    pub fn open(
        updater: Arc<dyn Updater>,
        root: PathBuf,
        tenant: Uuid,
        device: Uuid,
    ) -> io::Result<Self> {
        let results = root.join("results");
        std::fs::create_dir_all(&results)?;
        Ok(Self {
            updater,
            journal: Arc::new(Journal::open(root.join("runs"))?),
            results,
            tenant,
            device,
            found: watch::Sender::new(None),
            library: None,
            offered: watch::Sender::new(None),
            wake: Arc::default(),
            working: Arc::default(),
        })
    }

    /// Also installs packages from the customer's library.
    pub fn with_library(self, library: Library) -> Self {
        Self {
            library: Some(Arc::new(library)),
            ..self
        }
    }

    pub fn has_library(&self) -> bool {
        self.library.is_some()
    }

    /// Looks which assigned packages are not installed.
    fn compare(&self) {
        let Some(library) = &self.library else {
            return;
        };
        let after = self.working.lock().unwrap_or_else(|e| e.into_inner());
        let missing = library.missing();
        publish(
            &self.offered,
            Searched {
                after: *after,
                ..missing
            },
        );
    }

    /// Asks for a search now.
    pub fn refresh(&self) {
        self.wake.notify_one();
    }

    fn search(&self) {
        self.compare();
        let after = self.working.lock().unwrap_or_else(|e| e.into_inner());
        let mut result = self.updater.search();
        result.after = *after;
        result.missing.truncate(MAX_MISSING);
        let sources: Vec<_> = result
            .sources
            .iter()
            .map(|source| (source.kind(), source.access(), source.code))
            .collect();
        tracing::info!(
            missing = result.missing.len(),
            ?sources,
            "update search finished"
        );
        publish(&self.found, result);
    }

    /// Searches after `first`, then daily and whenever asked, until the shutdown.
    pub async fn schedule(self, first: Duration, mut shutdown: watch::Receiver<bool>) {
        let mut wait = first;
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = self.wake.notified() => {}
                _ = shutdown.wait_for(|stop| *stop) => return,
            }
            let host = self.clone();
            let searched = tokio::task::spawn_blocking(move || host.search());
            tokio::select! {
                _ = searched => {}
                _ = shutdown.wait_for(|stop| *stop) => return,
            }
            let failed = self.found.borrow().as_ref().is_none_or(|found| {
                let sources = &found.2.sources;
                sources
                    .iter()
                    .any(|source| source.access() == Access::Failed)
            });
            wait = if failed { RETRY_EVERY } else { SEARCH_EVERY };
        }
    }

    pub fn connect(&self, welcome: &Welcome) -> Result<Option<Engine>, Error> {
        let Some(context) = &welcome.patches else {
            return Ok(None);
        };
        let connection = Connection {
            tenant: self.tenant,
            device: self.device,
            id: id(&welcome.connection_id).ok_or(Error::Invalid)?,
        };
        if id(&context.tenant) != Some(self.tenant) || id(&context.device) != Some(self.device) {
            return Err(Error::Target);
        }
        let key = context
            .public_key
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid)?;
        Ok(Some(Engine::new(self.clone(), connection, key)))
    }

    /// What this device knows of an installation; an unreadable record gives no answer.
    fn progress(&self, run: Uuid) -> io::Result<Progress> {
        let path = self.results.join(run.to_string());
        match std::fs::read(&path) {
            Ok(bytes) => {
                if let Ok(mut progress) = Progress::decode(bytes.as_slice()) {
                    let kept = std::fs::metadata(&path)?.modified()?;
                    progress.age_seconds = kept.elapsed().map_or(0, |age| age.as_secs());
                    return Ok(progress);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(phase(
            run,
            match self.journal.state(run)?.phase() {
                script::Phase::Unknown => Phase::Unknown,
                script::Phase::Running => Phase::Installing,
                _ => Phase::Interrupted,
            },
        ))
    }

    fn keep(&self, run: Uuid, progress: &Progress) -> io::Result<()> {
        let path = self.results.join(run.to_string());
        let temporary = path.with_extension("tmp");
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(&progress.encode_to_vec())?;
        file.sync_all()?;
        std::fs::rename(&temporary, &path)
    }

    /// Packages of the library first, then what the platform's own sources offer.
    fn carry_out(&self, items: &[(Uuid, i32)]) -> Result<Installed, i32> {
        let (packages, others): (Vec<_>, Vec<_>) = items.iter().copied().partition(|(id, _)| {
            self.library
                .as_ref()
                .is_some_and(|library| library.knows(*id))
        });
        let mut installed = Installed {
            results: Vec::new(),
            restart: false,
        };
        if let Some(library) = &self.library {
            for (id, revision) in packages {
                let (outcome, code, restart) = library.install(id);
                installed.restart |= restart;
                installed.results.push(ItemResult {
                    item: Some(item(id, revision)),
                    outcome: outcome as i32,
                    code,
                });
            }
        }
        if !others.is_empty() {
            match self.updater.install(&others) {
                Ok(done) => {
                    installed.results.extend(done.results);
                    installed.restart |= done.restart;
                }
                Err(code) if installed.results.is_empty() => return Err(code),
                Err(code) => {
                    let failed = others.iter().map(|(id, revision)| ItemResult {
                        item: Some(item(*id, *revision)),
                        outcome: Outcome::Failed as i32,
                        code,
                    });
                    installed.results.extend(failed);
                }
            }
        }
        Ok(installed)
    }

    fn install(&self, run: Uuid, items: &[(Uuid, i32)], out: &mpsc::UnboundedSender<Body>) {
        let mut last = self.working.lock().unwrap_or_else(|e| e.into_inner());
        // Written down before anything is installed; the same run never starts again.
        let entry = match self.journal.begin(run) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::error!(%run, %error, "updates not installed: the run could not be written down");
                let _ = out.send(Body::PatchProgress(phase(run, Phase::Refused)));
                return;
            }
        };
        let _ = out.send(Body::PatchProgress(phase(run, Phase::Installing)));
        tracing::info!(%run, updates = items.len(), "installing updates");
        let progress = match self.carry_out(items) {
            Ok(installed) => Progress {
                results: installed.results,
                restart: installed.restart,
                ..phase(run, Phase::Finished)
            },
            Err(code) => Progress {
                error: Some(code),
                ..phase(run, Phase::Finished)
            },
        };
        if let Err(error) = self.keep(run, &progress) {
            tracing::error!(%run, %error, "the result of the updates could not be kept");
        }
        drop(entry);
        *last = Some(run);
        tracing::info!(%run, restart = progress.restart, error = ?progress.error, "updates finished");
        let _ = out.send(Body::PatchProgress(progress));
    }
}

fn publish(to: &watch::Sender<Found>, result: Searched) {
    to.send_modify(|found| {
        // Counted from anywhere, so a number also differs from those before a restart.
        let number = found.as_ref().map_or_else(
            || Uuid::new_v4().as_u64_pair().0,
            |found| found.0.wrapping_add(1),
        );
        *found = Some(Arc::new((number, Instant::now(), result)));
    });
}

fn id(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok().filter(|id| !id.is_nil())
}

fn phase(run: Uuid, phase: Phase) -> Progress {
    Progress {
        run: run.as_bytes().to_vec(),
        phase: phase as i32,
        ..Progress::default()
    }
}

/// The wire form of an update's identity.
pub fn item(id: Uuid, revision: i32) -> Item {
    Item {
        id: id.as_bytes().to_vec(),
        revision,
    }
}

struct Pending {
    run: Uuid,
    challenge: Uuid,
    at: Instant,
}

/// The update side of one server connection.
pub struct Engine {
    host: Host,
    connection: Connection,
    key: [u8; 32],
    pending: Option<Pending>,
    found: watch::Receiver<Found>,
    offered: watch::Receiver<Found>,
    incoming: Incoming,
    reports: VecDeque<Report>,
    out: mpsc::UnboundedSender<Body>,
    waiting: mpsc::UnboundedReceiver<Body>,
}

impl Engine {
    fn new(host: Host, connection: Connection, key: [u8; 32]) -> Self {
        let (out, waiting) = mpsc::unbounded_channel();
        let mut found = host.found.subscribe();
        // Every connection starts with the latest search, so the server never misses one.
        found.mark_changed();
        let mut offered = host.offered.subscribe();
        offered.mark_changed();
        Self {
            host,
            connection,
            key,
            pending: None,
            found,
            offered,
            incoming: Incoming::default(),
            reports: VecDeque::new(),
            out,
            waiting,
        }
    }

    /// The next message for the server.
    pub async fn next(&mut self) -> Option<Body> {
        loop {
            if let Some(report) = self.reports.pop_front() {
                return Some(Body::PatchReport(report));
            }
            tokio::select! {
                message = self.waiting.recv() => return message,
                changed = self.found.changed() => {
                    changed.ok()?;
                    let found = self.found.borrow_and_update().clone();
                    if let Some(found) = found {
                        self.reports = reports(&found, false);
                    }
                }
                changed = self.offered.changed() => {
                    changed.ok()?;
                    let offered = self.offered.borrow_and_update().clone();
                    if let Some(offered) = offered {
                        self.reports = reports(&offered, true);
                    }
                }
            }
        }
    }

    pub fn receive(&mut self, message: Body, now: Instant) -> Option<Body> {
        match message {
            Body::PatchPrepare(message) => self.prepare(&message, now),
            Body::PatchDeliver(message) => self.deliver(&message, now),
            Body::PackageAssignment(part) => {
                if let Some(library) = &self.host.library
                    && let Some(packages) = self.incoming.add(part)
                {
                    library.assign(packages);
                    let host = self.host.clone();
                    std::thread::spawn(move || host.compare());
                }
                None
            }
            Body::PatchQuery(Query { run }) => {
                let run = id(&run)?;
                match self.host.progress(run) {
                    Ok(progress) => Some(Body::PatchProgress(progress)),
                    Err(error) => {
                        tracing::error!(%run, %error, "update record not readable");
                        None
                    }
                }
            }
            _ => None,
        }
    }

    fn prepare(&mut self, message: &Prepare, now: Instant) -> Option<Body> {
        let run = id(&message.run)?;
        let known = self.host.progress(run).ok()?;
        if known.phase() != Phase::Unknown {
            return Some(Body::PatchProgress(known));
        }
        let challenge = if self.host.journal.busy() {
            Vec::new()
        } else {
            let challenge = Uuid::new_v4();
            self.pending = Some(Pending {
                run,
                challenge,
                at: now,
            });
            challenge.as_bytes().to_vec()
        };
        Some(Body::PatchChallenge(Challenge {
            run: message.run.clone(),
            challenge,
        }))
    }

    fn deliver(&mut self, message: &Deliver, now: Instant) -> Option<Body> {
        let run = id(&message.run)?;
        let pending = self.pending.take_if(|pending| pending.run == run)?;
        let items: Option<Vec<(Uuid, i32)>> = message
            .items
            .iter()
            .map(|item| id(&item.id).map(|id| (id, item.revision)))
            .collect();
        let items = items.filter(|items| (1..=MAX_ITEMS).contains(&items.len()));
        let claims =
            SignedGrant::decode_checked(&message.grant).and_then(|grant| verify(&self.key, &grant));
        let (Some(items), Ok(claims)) = (items, claims) else {
            return Some(Body::PatchProgress(phase(run, Phase::Refused)));
        };
        if claims.run != run
            || claims.challenge != pending.challenge
            || claims.connection != self.connection
            || claims.items != items_digest(&items)
            || now.duration_since(pending.at) >= DELIVERY
        {
            tracing::warn!(%run, "update installation refused");
            return Some(Body::PatchProgress(phase(run, Phase::Refused)));
        }
        let (host, out) = (self.host.clone(), self.out.clone());
        std::thread::spawn(move || {
            host.install(run, &items, &out);
            // What is missing now confirms the result.
            host.refresh();
        });
        None
    }
}

fn reports(found: &(u64, Instant, Searched), partial: bool) -> VecDeque<Report> {
    let (search, at, result) = found;
    let report = |last, missing| Report {
        search: *search,
        last,
        age_seconds: at.elapsed().as_secs(),
        sources: result.sources.clone(),
        missing,
        partial,
        after: result
            .after
            .map(|run| run.as_bytes().to_vec())
            .unwrap_or_default(),
    };
    if result.missing.is_empty() {
        return VecDeque::from([report(true, Vec::new())]);
    }
    let parts = result.missing.chunks(REPORTED);
    let count = parts.len();
    parts
        .enumerate()
        .map(|(index, part)| report(index + 1 == count, part.to_vec()))
        .collect()
}

#[cfg(test)]
mod tests {
    use midas_remote_auth::{SigningKey, patches::Claims};

    use super::*;

    #[derive(Default)]
    struct Fake {
        missing: Mutex<Vec<Missing>>,
        installed: Mutex<Vec<Vec<(Uuid, i32)>>>,
        /// Keeps an installation running until released.
        held: Mutex<()>,
    }

    impl Updater for Fake {
        fn search(&self) -> Searched {
            Searched {
                sources: vec![Source::default()],
                missing: self.missing.lock().unwrap().clone(),
                ..Searched::default()
            }
        }
        fn install(&self, items: &[(Uuid, i32)]) -> Result<Installed, i32> {
            self.installed.lock().unwrap().push(items.to_vec());
            drop(self.held.lock().unwrap());
            Ok(Installed {
                results: items
                    .iter()
                    .map(|(id, revision)| ItemResult {
                        item: Some(item(*id, *revision)),
                        outcome: Outcome::Installed as i32,
                        code: 0,
                    })
                    .collect(),
                restart: true,
            })
        }
    }

    struct Trial {
        key: SigningKey,
        fake: Arc<Fake>,
        host: Host,
        engine: Engine,
        run: Uuid,
        items: Vec<(Uuid, i32)>,
    }

    impl Trial {
        fn new() -> Self {
            let key = SigningKey::generate().unwrap();
            let fake = Arc::new(Fake::default());
            let root = std::env::temp_dir().join(format!("midas-patches-{}", Uuid::new_v4()));
            let (tenant, device) = (Uuid::new_v4(), Uuid::new_v4());
            let host = Host::open(fake.clone(), root, tenant, device).unwrap();
            Self {
                engine: Self::connect(&host, &key),
                key,
                fake,
                host,
                run: Uuid::new_v4(),
                items: vec![(Uuid::new_v4(), 200), (Uuid::new_v4(), 1)],
            }
        }

        fn connect(host: &Host, key: &SigningKey) -> Engine {
            let connection = Connection {
                tenant: host.tenant,
                device: host.device,
                id: Uuid::new_v4(),
            };
            Engine::new(host.clone(), connection, key.public_key())
        }

        fn announce(&mut self) -> Body {
            let prepare = Prepare {
                run: self.run.as_bytes().to_vec(),
            };
            self.engine
                .receive(Body::PatchPrepare(prepare), Instant::now())
                .expect("an answer")
        }

        fn claims(&mut self) -> Claims {
            let Body::PatchChallenge(answer) = self.announce() else {
                panic!("a challenge");
            };
            Claims {
                id: Uuid::new_v4(),
                challenge: id(&answer.challenge).expect("the agent is free"),
                run: self.run,
                operator: Uuid::new_v4(),
                connection: self.engine.connection,
                items: items_digest(&self.items),
                issued_at: 100,
                expires_at: 130,
            }
        }

        fn deliver(&mut self, claims: &Claims, now: Instant) -> Option<Phase> {
            let message = Deliver {
                run: self.run.as_bytes().to_vec(),
                grant: self.key.sign_patches(claims).unwrap().encode_to_vec(),
                items: self
                    .items
                    .iter()
                    .map(|(id, revision)| item(*id, *revision))
                    .collect(),
            };
            self.engine
                .receive(Body::PatchDeliver(message), now)
                .map(|body| match body {
                    Body::PatchProgress(progress) => progress.phase(),
                    other => panic!("{other:?}"),
                })
        }

        fn known(&mut self) -> Progress {
            let query = Query {
                run: self.run.as_bytes().to_vec(),
            };
            match self.engine.receive(Body::PatchQuery(query), Instant::now()) {
                Some(Body::PatchProgress(progress)) => progress,
                other => panic!("{other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn exactly_the_granted_updates_are_installed_once() {
        let mut trial = Trial::new();
        assert_eq!(trial.known().phase(), Phase::Unknown);
        let claims = trial.claims();
        assert_eq!(trial.deliver(&claims, Instant::now()), None);
        let mut phases = Vec::new();
        while phases.len() < 2 {
            if let Some(Body::PatchProgress(progress)) = trial.engine.next().await {
                phases.push(progress.phase());
            }
        }
        assert_eq!(phases, [Phase::Installing, Phase::Finished]);
        assert_eq!(*trial.fake.installed.lock().unwrap(), [trial.items.clone()]);
        // Announced again, also on a new connection, it only reports what happened.
        trial.engine = Trial::connect(&trial.host, &trial.key);
        let Body::PatchProgress(known) = trial.announce() else {
            panic!("the result, not a challenge");
        };
        assert_eq!((known.phase(), known.restart), (Phase::Finished, true));
        assert_eq!(known.results.len(), 2);
        assert_eq!(trial.fake.installed.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_installation_outlives_its_connection() {
        let mut trial = Trial::new();
        let claims = trial.claims();
        let fake = trial.fake.clone();
        let held = fake.held.lock().unwrap();
        trial.deliver(&claims, Instant::now());
        while fake.installed.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        trial.engine = Trial::connect(&trial.host, &trial.key);
        assert_eq!(trial.known().phase(), Phase::Installing);
        let first = std::mem::replace(&mut trial.run, Uuid::new_v4());
        let Body::PatchChallenge(busy) = trial.announce() else {
            panic!("an answer");
        };
        assert!(busy.challenge.is_empty(), "one at a time");
        trial.run = first;
        drop(held);
        for _ in 0..500 {
            if trial.known().phase() == Phase::Finished {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the result was never kept");
    }

    #[test]
    fn changed_foreign_and_late_grants_are_refused() {
        type Change = fn(&mut Trial, &mut Claims);
        let changes: [Change; 5] = [
            |trial, _| trial.items[0].1 += 1,
            |trial, _| trial.items.push((Uuid::new_v4(), 1)),
            |_, claims| claims.challenge = Uuid::new_v4(),
            |_, claims| claims.connection.device = Uuid::new_v4(),
            |_, claims| claims.connection.id = Uuid::new_v4(),
        ];
        for change in changes {
            let mut trial = Trial::new();
            let mut claims = trial.claims();
            change(&mut trial, &mut claims);
            assert_eq!(trial.deliver(&claims, Instant::now()), Some(Phase::Refused));
            assert!(trial.fake.installed.lock().unwrap().is_empty());
        }
        let mut trial = Trial::new();
        let claims = trial.claims();
        assert_eq!(
            trial.deliver(&claims, Instant::now() + DELIVERY),
            Some(Phase::Refused)
        );
    }

    #[tokio::test]
    async fn a_long_list_arrives_in_parts_on_every_connection() {
        let mut trial = Trial::new();
        *trial.fake.missing.lock().unwrap() = vec![Missing::default(); REPORTED + 1];
        trial.host.search();
        for _ in 0..2 {
            let mut sizes = Vec::new();
            loop {
                let Some(Body::PatchReport(report)) = trial.engine.next().await else {
                    panic!("a report");
                };
                sizes.push(report.missing.len());
                if report.last {
                    break;
                }
            }
            assert_eq!(sizes, [REPORTED, 1]);
            trial.engine = Trial::connect(&trial.host, &trial.key);
        }
    }
}
