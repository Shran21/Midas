//! Spreads signed releases of the agent: first to the test devices, then to the pilot, then to
//! everybody, and stops by itself when a release does harm.

use std::{
    collections::{BTreeMap, HashMap},
    io::{self, Write},
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};

use midas_protocol::{
    Body, policy,
    update::{Offer, Outcome as Told, Report},
};
use midas_release::{Error as Bad, Key, Signed, Version};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use uuid::Uuid;

use crate::{
    administration::platform_admin,
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::AccessError,
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    maintenance,
    packages::{PART, blocking, digest},
    script_runs::{Order, Reserved},
};

type Result<T> = std::result::Result<T, AccessError>;

/// Beside the customers' packages, so that the daily backup has them as well.
const FOLDER: &str = "agent-releases";
/// A device that has not come back by then counts as harmed.
const PATIENCE: Duration = Duration::from_secs(3600);
/// Room in a server's maintenance window.
const ROOM_SECONDS: i64 = 900;
/// No more devices at once than this, or a tenth of the fleet: a bad release harms no more.
const AT_ONCE: usize = 5;
const STAGES: [&str; 3] = ["test", "pilot", "all"];

pub struct Releases {
    publishers: Vec<Key>,
    directory: PathBuf,
    /// Per release, how many devices could not get it in the last round, and why.
    waiting: Mutex<HashMap<String, Waiting>>,
}

type Waiting = BTreeMap<&'static str, i64>;

/// Everything a device could be used for, so that nothing starts on it during its update.
pub(crate) struct Held {
    _work: Vec<Reserved>,
    _support: Vec<OwnedSemaphorePermit>,
}

/// Devices with an offer.
pub(crate) type Busy = Mutex<HashMap<Uuid, Held>>;

#[derive(Debug, Serialize)]
pub struct Overview {
    pub releases: Vec<ReleaseView>,
    pub fleet: Vec<Installed>,
}

/// How many devices run a version. Only one whose release is here can be updated, because the
/// device needs its package for the way back.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub version: String,
    pub package: Option<String>,
    pub devices: i64,
    pub known: bool,
}

#[derive(Debug, Serialize)]
pub struct ReleaseView {
    pub version: String,
    pub rollback_to: String,
    pub published_at: String,
    pub stage: String,
    pub stopped_reason: Option<String>,
    pub changed_at: i64,
    pub files: Vec<FileView>,
    pub results: Vec<Results>,
    pub waiting: Vec<Results>,
}

#[derive(Debug, Serialize)]
pub struct FileView {
    pub platform: String,
    pub name: String,
    pub size: i64,
    pub ready: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Results {
    pub status: String,
    pub devices: i64,
}

struct Active {
    version: String,
    rank: Vec<i32>,
    release: String,
    signature: String,
    stage: String,
}
crate::database::postgres_row!(Active {
    version,
    rank,
    release,
    signature,
    stage
});

struct Candidate {
    device: Uuid,
    agent_version: String,
    release: String,
    signature: String,
}
crate::database::postgres_row!(Candidate {
    device,
    agent_version,
    release,
    signature
});

fn rank(version: Version) -> [i32; 3] {
    [version.0.into(), version.1.into(), version.2.into()]
}

/// One failure is too many among the test devices; later single ones happen by themselves.
fn harmful(stage: &str, bad: i64, all: i64) -> bool {
    match stage {
        "test" => bad > 0,
        _ => bad >= 2 && bad * 20 >= all,
    }
}

impl Enrollment {
    /// Enables updates of the agents; later calls are ignored.
    pub fn set_releases(&self, publishers: Vec<Key>, packages: &std::path::Path) -> io::Result<()> {
        let directory = packages.join(FOLDER);
        std::fs::create_dir_all(&directory)?;
        let _ = self.releases.set(Releases {
            publishers,
            directory,
            waiting: Mutex::default(),
        });
        Ok(())
    }

    fn release_store(&self) -> Result<&Releases> {
        self.releases.get().ok_or(AccessError::Unavailable)
    }

    pub async fn agent_releases(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
    ) -> Result<Overview> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, false).await?;
        let store = self.release_store()?;
        type Row = (String, String, String, Option<String>, i64);
        let rows: Vec<Row> = sqlx::query_as("SELECT version, release, stage, stopped_reason, extract(epoch FROM changed_at)::bigint FROM midas.agent_releases ORDER BY rank DESC LIMIT 20")
            .fetch_all(&self.pool).await?;
        let mut views = Vec::new();
        for (version, release, stage, stopped_reason, changed_at) in rows {
            let files: Vec<(String, String, i64, bool)> = sqlx::query_as("SELECT platform, name, size, ready FROM midas.agent_release_files WHERE version = $1 ORDER BY platform")
                .bind(&version).fetch_all(&self.pool).await?;
            let results: Vec<(String, i64)> = sqlx::query_as("SELECT status, count(*) FROM midas.agent_updates WHERE version = $1 GROUP BY status ORDER BY status")
                .bind(&version).fetch_all(&self.pool).await?;
            let about: midas_release::Release =
                serde_json::from_str(&release).map_err(|_| AccessError::Unavailable)?;
            let waiting = store
                .waiting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&version)
                .cloned()
                .unwrap_or_default();
            views.push(ReleaseView {
                version,
                rollback_to: about.rollback_to.to_string(),
                published_at: about.created_at,
                stage,
                stopped_reason,
                changed_at,
                files: files
                    .into_iter()
                    .map(|(platform, name, size, ready)| FileView {
                        platform,
                        name,
                        size,
                        ready,
                    })
                    .collect(),
                results: results
                    .into_iter()
                    .map(|(status, devices)| Results { status, devices })
                    .collect(),
                waiting: waiting
                    .into_iter()
                    .map(|(status, devices)| Results {
                        status: status.into(),
                        devices,
                    })
                    .collect(),
            });
        }
        Ok(Overview {
            releases: views,
            fleet: self.installed_agents().await?,
        })
    }

    async fn installed_agents(&self) -> Result<Vec<Installed>> {
        let mut found = std::collections::BTreeMap::<(String, Option<String>), i64>::new();
        for tenant in self.release_tenants().await? {
            let mut tx = self.tenant_tx(tenant).await?;
            let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as("SELECT agent_version, agent_package, count(*) FROM midas.devices WHERE enrollment = 'active' AND agent_version IS NOT NULL GROUP BY 1, 2")
                .fetch_all(&mut *tx).await?;
            tx.commit().await?;
            for (version, package, devices) in rows {
                *found.entry((version, package)).or_default() += devices;
            }
        }
        let here: Vec<(String, String)> =
            sqlx::query_as("SELECT version, platform FROM midas.agent_release_files WHERE ready")
                .fetch_all(&self.pool)
                .await?;
        Ok(found
            .into_iter()
            .map(|((version, package), devices)| Installed {
                known: here.iter().any(|(there, platform)| {
                    *there == version && Some(platform) == package.as_ref()
                }),
                version,
                package,
                devices,
            })
            .collect())
    }

    async fn release_tenants(&self) -> Result<Vec<Uuid>> {
        Ok(
            sqlx::query_scalar("SELECT tenant_id FROM midas.audit_tenants ORDER BY tenant_id")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Takes a release in, once its publisher's signature holds; its files follow.
    pub async fn add_agent_release(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        signed: &Signed,
    ) -> Result<String> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, true).await?;
        let store = self.release_store()?;
        let release = signed
            .open(&store.publishers)
            .map_err(|_: Bad| AccessError::InvalidInput)?;
        let version = release.version.to_string();
        let mut tx = self.pool.begin().await?;
        let added = sqlx::query("INSERT INTO midas.agent_releases (version, rank, release, signature, created_by) VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING")
            .bind(&version).bind(&rank(release.version)[..]).bind(&signed.release)
            .bind(&signed.signature).bind(identity.operator_id)
            .execute(&mut *tx).await?.rows_affected();
        if added == 0 {
            return Err(AccessError::Conflict);
        }
        for package in &release.packages {
            let platform = platform_name(package.platform)?;
            let sha256 = hex::decode(&package.sha256).map_err(|_| AccessError::InvalidInput)?;
            sqlx::query("INSERT INTO midas.agent_release_files (version, platform, name, size, sha256) VALUES ($1, $2, $3, $4, $5)")
                .bind(&version).bind(platform).bind(&package.name)
                .bind(i64::try_from(package.size).map_err(|_| AccessError::InvalidInput)?)
                .bind(sha256).execute(&mut *tx).await?;
        }
        let event = Event::new(
            Action::ReleaseAdd,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("version", version.as_str())
        .detail("rollback_to", release.rollback_to.to_string());
        audit::append_platform(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(version)
    }

    /// Stores the next part of a file; the last one completes it. The same part again is accepted.
    pub async fn add_agent_release_part(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        (version, platform, part): (String, String, u32),
        bytes: axum::body::Bytes,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, false).await?;
        let store = self.release_store()?;
        let mut tx = self.pool.begin().await?;
        // Held until the bytes are on the disk: parts of one file never overlap.
        let file: Option<(i64, Vec<u8>)> = sqlx::query_as("SELECT f.size, f.sha256 FROM midas.agent_release_files f JOIN midas.agent_releases r USING (version) WHERE f.version = $1 AND f.platform = $2 AND NOT f.ready AND r.stage = 'uploading' FOR UPDATE OF f")
            .bind(&version).bind(&platform).fetch_optional(&mut *tx).await?;
        let (size, sha256) = file.ok_or(AccessError::Denied)?;
        let (size, start) = (size.unsigned_abs(), u64::from(part) * PART as u64);
        let expected = size.saturating_sub(start).min(PART as u64);
        if expected == 0 || bytes.len() as u64 != expected {
            return Err(AccessError::InvalidInput);
        }
        let target = store.directory.join(hex::encode(&sha256));
        let partial = target.with_extension("part");
        let whole = start + expected == size;
        // Nothing wrong stays: a file that is not the signed one begins again.
        let stored = blocking(move || {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&partial)?;
            if file.metadata()?.len() < start {
                return Ok(None);
            }
            file.set_len(start)?;
            io::Seek::seek(&mut file, io::SeekFrom::Start(start))?;
            file.write_all(&bytes)?;
            if !whole {
                return Ok(Some(true));
            }
            file.sync_all()?;
            drop(file);
            if digest(&partial)? != sha256 {
                std::fs::remove_file(&partial)?;
                return Ok(Some(false));
            }
            std::fs::rename(&partial, &target)?;
            Ok(Some(true))
        })
        .await?;
        match stored {
            None => return Err(AccessError::Conflict),
            Some(false) => return Err(AccessError::InvalidInput),
            Some(true) => {}
        }
        if whole {
            sqlx::query("UPDATE midas.agent_release_files SET ready = true WHERE version = $1 AND platform = $2")
                .bind(&version).bind(&platform).execute(&mut *tx).await?;
            sqlx::query("UPDATE midas.agent_releases SET stage = 'ready', changed_at = clock_timestamp() WHERE version = $1 AND NOT EXISTS (SELECT 1 FROM midas.agent_release_files WHERE version = $1 AND NOT ready)")
                .bind(&version).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// One stage further, or stopped for good. A stopped release never starts again: whatever was
    /// wrong with it needs a new version.
    pub async fn stage_agent_release(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        version: &str,
        stage: &str,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        platform_admin(&self.pool, &identity, true).await?;
        self.release_store()?;
        let from = match stage {
            "test" => &["ready"][..],
            "pilot" => &["test"],
            "all" => &["pilot"],
            "stopped" => &["uploading", "ready", "test", "pilot", "all"],
            _ => return Err(AccessError::InvalidInput),
        };
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query("UPDATE midas.agent_releases SET stage = $2, changed_at = clock_timestamp() WHERE version = $1 AND stage = ANY($3)")
            .bind(version).bind(stage).bind(from).execute(&mut *tx).await?.rows_affected();
        if changed == 0 {
            return Err(AccessError::Conflict);
        }
        let event = Event::new(
            Action::ReleaseStage,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("version", version)
        .detail("stage", stage);
        audit::append_platform(&mut tx, &event).await?;
        tx.commit().await?;
        tracing::info!(version, stage, "agent release");
        Ok(())
    }

    /// What a connecting agent says of itself. Its version is the proof of an update.
    pub(crate) async fn agent_introduced(
        &self,
        identity: AgentIdentity,
        version: &str,
        package: &str,
    ) -> Result<()> {
        self.update_busy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&identity.device);
        let mut tx = self.tenant_tx(identity.tenant).await?;
        sqlx::query("UPDATE midas.devices SET agent_version = $2, agent_package = nullif($3, '') WHERE id = $1 AND (agent_version IS DISTINCT FROM $2 OR agent_package IS DISTINCT FROM nullif($3, ''))")
            .bind(identity.device).bind(version).bind(package).execute(&mut *tx).await?;
        tx.commit().await?;
        self.end_update(identity, version, "done", None).await
    }

    /// What the agent tells of an offer. `installing` is not the end yet.
    pub(crate) async fn agent_reported(
        &self,
        identity: AgentIdentity,
        report: &Report,
    ) -> Result<()> {
        let status = match report.outcome() {
            Told::Installing => {
                sqlx::query("UPDATE midas.agent_updates SET status = 'installing', changed_at = clock_timestamp() WHERE tenant_id = $1 AND device_id = $2 AND version = $3 AND status = 'offered'")
                    .bind(identity.tenant).bind(identity.device).bind(&report.version)
                    .execute(&self.pool).await?;
                return Ok(());
            }
            Told::Refused => "refused",
            Told::Returned => "returned",
            Told::Failed => "failed",
            Told::Unspecified => return Err(AccessError::InvalidInput),
        };
        let plain = |reason: &&str| {
            (1..=32).contains(&reason.len())
                && reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        let reason = Some(report.reason.as_str()).filter(plain);
        self.end_update(identity, &report.version, status, reason)
            .await?;
        self.update_busy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&identity.device);
        // Waiting for the next round could cost more devices.
        self.stop_harmful().await
    }

    async fn end_update(
        &self,
        identity: AgentIdentity,
        version: &str,
        status: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let from: Option<String> = sqlx::query_scalar("UPDATE midas.agent_updates SET status = $4, reason = $5, changed_at = clock_timestamp() WHERE tenant_id = $1 AND device_id = $2 AND version = $3 AND (status IN ('offered', 'installing') OR ($4 = 'done' AND status = 'failed' AND reason = 'lost')) RETURNING from_version")
            .bind(identity.tenant).bind(identity.device).bind(version).bind(status).bind(reason)
            .fetch_optional(&mut *tx).await?;
        if let Some(from) = from {
            let outcome = match status {
                "done" => Outcome::Success,
                _ => Outcome::Failure,
            };
            let mut event = Event::new(Action::AgentUpdateEnd, outcome, Actor::SYSTEM)
                .detail("version", version)
                .detail("from", from)
                .detail("status", status);
            if let Some(reason) = reason {
                event = event.detail("reason", reason);
            }
            event.tenant = Some(identity.tenant);
            event.device = Some(identity.device);
            audit::append_tenant(&mut tx, &event).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn stop_harmful(&self) -> Result<()> {
        let counts: Vec<(String, String, i64, i64)> = sqlx::query_as("SELECT r.version, r.stage, count(*) FILTER (WHERE u.status IN ('refused', 'returned', 'failed')), count(*) FILTER (WHERE u.status NOT IN ('offered', 'installing')) FROM midas.agent_releases r JOIN midas.agent_updates u USING (version) WHERE r.stage = ANY($1) GROUP BY r.version, r.stage")
            .bind(&STAGES[..]).fetch_all(&self.pool).await?;
        for (version, stage, bad, all) in counts {
            if !harmful(&stage, bad, all) {
                continue;
            }
            let mut tx = self.pool.begin().await?;
            let stopped = sqlx::query("UPDATE midas.agent_releases SET stage = 'stopped', stopped_reason = 'failures', changed_at = clock_timestamp() WHERE version = $1 AND stage = ANY($2)")
                .bind(&version).bind(&STAGES[..]).execute(&mut *tx).await?.rows_affected();
            if stopped == 1 {
                let event = Event::new(Action::ReleaseStage, Outcome::Success, Actor::SYSTEM)
                    .detail("version", version.as_str())
                    .detail("stage", "stopped")
                    .detail("failed", bad)
                    .detail("tried", all);
                audit::append_platform(&mut tx, &event).await?;
                tracing::error!(
                    version,
                    bad,
                    all,
                    "agent release stopped, because it did harm"
                );
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// One round: who is missing counts as harmed, a harmful release stops, others go on.
    pub async fn update_tick(&self) -> Result<()> {
        let Some(store) = self.releases.get() else {
            return Ok(());
        };
        // Before the installer started nothing can have happened, so the offer is just taken back.
        sqlx::query("DELETE FROM midas.agent_updates WHERE status = 'offered' AND changed_at < clock_timestamp() - make_interval(secs => $1)")
            .bind(PATIENCE.as_secs_f64()).execute(&self.pool).await?;
        let missing: Vec<(Uuid, Uuid, String)> = sqlx::query_as("SELECT tenant_id, device_id, version FROM midas.agent_updates WHERE status = 'installing' AND changed_at < clock_timestamp() - make_interval(secs => $1)")
            .bind(PATIENCE.as_secs_f64()).fetch_all(&self.pool).await?;
        for (tenant, device, version) in missing {
            let identity = AgentIdentity { tenant, device };
            self.end_update(identity, &version, "failed", Some("lost"))
                .await?;
        }
        self.stop_harmful().await?;
        let active: Vec<Active> = sqlx::query_as("SELECT version, rank, release, signature, stage FROM midas.agent_releases WHERE stage = ANY($1) ORDER BY rank DESC")
            .bind(&STAGES[..]).fetch_all(&self.pool).await?;
        if active.is_empty() {
            return Ok(());
        }
        let tenants = self.release_tenants().await?;
        let mut fleet = 0;
        for tenant in &tenants {
            let mut tx = self.tenant_tx(*tenant).await?;
            let devices: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.devices WHERE enrollment = 'active' AND agent_version IS NOT NULL")
                .fetch_one(&mut *tx).await?;
            tx.commit().await?;
            fleet += devices.unsigned_abs() as usize;
        }
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM midas.agent_updates WHERE status IN ('offered', 'installing')",
        )
        .fetch_one(&self.pool)
        .await?;
        let mut room = AT_ONCE
            .max(fleet / 10)
            .saturating_sub(open.unsigned_abs() as usize);
        let mut waiting = HashMap::new();
        for release in &active {
            let waits: &mut Waiting = waiting.entry(release.version.clone()).or_default();
            for tenant in &tenants {
                if let Err(error) = self.offer_release(release, *tenant, &mut room, waits).await {
                    tracing::error!(%tenant, version = release.version, ?error, "agent release not offered");
                }
            }
        }
        *store.waiting.lock().unwrap_or_else(|e| e.into_inner()) = waiting;
        Ok(())
    }

    async fn offer_release(
        &self,
        release: &Active,
        tenant: Uuid,
        room: &mut usize,
        waits: &mut Waiting,
    ) -> Result<()> {
        let ring = STAGES
            .iter()
            .position(|stage| *stage == release.stage)
            .ok_or(AccessError::Unavailable)? as i64;
        let mut tx = self.tenant_tx(tenant).await?;
        let candidates: Vec<Candidate> = sqlx::query_as("SELECT d.id AS device, d.agent_version, r.release, r.signature FROM midas.devices d JOIN midas.agent_release_files f ON f.version = $1 AND f.platform = d.agent_package JOIN midas.agent_release_files c ON c.version = d.agent_version AND c.platform = d.agent_package AND c.ready JOIN midas.agent_releases r ON r.version = c.version WHERE d.enrollment = 'active' AND d.agent_version ~ '^[0-9]{1,3}[.][0-9]{1,3}[.][0-9]{1,5}$' AND string_to_array(d.agent_version, '.')::integer[] < $2 AND NOT EXISTS (SELECT 1 FROM midas.agent_updates u WHERE u.tenant_id = d.tenant_id AND u.device_id = d.id AND (u.version = $1 OR u.status IN ('offered', 'installing'))) ORDER BY d.id")
            .bind(&release.version).bind(&release.rank).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        if self.halt.covers(tenant) {
            *waits.entry("halted").or_default() += candidates.len() as i64;
            return Ok(());
        }
        for candidate in candidates {
            let mut wait = |reason| *waits.entry(reason).or_default() += 1;
            if *room == 0 {
                wait("queue");
                continue;
            }
            let identity = AgentIdentity {
                tenant,
                device: candidate.device,
            };
            // Asked first, because it costs no query for the devices that are off.
            let (orders, held) = match self.hold(identity) {
                Ok(device) => device,
                Err(reason) => {
                    wait(reason);
                    continue;
                }
            };
            let mut tx = self.tenant_tx(tenant).await?;
            let own = crate::policy::value(&mut tx, tenant, candidate.device, &policy::AGENT_RING)
                .await?;
            let blocked = maintenance::blocked(&mut tx, candidate.device, ROOM_SECONDS).await?;
            tx.commit().await?;
            if own > ring {
                continue;
            }
            if let Some(reason) = blocked {
                wait(reason);
                continue;
            }
            let Ok(place) = orders.try_reserve_owned() else {
                wait("busy");
                continue;
            };
            let mut tx = self.tenant_tx(tenant).await?;
            let added = sqlx::query("INSERT INTO midas.agent_updates (tenant_id, device_id, version, from_version) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING")
                .bind(tenant).bind(candidate.device).bind(&release.version)
                .bind(&candidate.agent_version).execute(&mut *tx).await?.rows_affected();
            if added == 0 {
                continue;
            }
            let mut event = Event::new(Action::AgentUpdateOffer, Outcome::Success, Actor::SYSTEM)
                .detail("version", release.version.as_str())
                .detail("from", candidate.agent_version.as_str());
            event.tenant = Some(tenant);
            event.device = Some(candidate.device);
            audit::append_tenant(&mut tx, &event).await?;
            tx.commit().await?;
            *room -= 1;
            let offer = Body::AgentOffer(Offer {
                release: release.release.clone(),
                signature: release.signature.clone(),
                current_release: candidate.release,
                current_signature: candidate.signature,
            });
            place.send(Order::Send(Box::new(offer)));
            self.update_busy
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(candidate.device, held);
        }
        Ok(())
    }

    /// The whole device, unless it is offline or somebody is working with it.
    fn hold(
        &self,
        identity: AgentIdentity,
    ) -> std::result::Result<(mpsc::Sender<Order>, Held), &'static str> {
        let reserved = match self.script_agents.reserve(identity) {
            Ok(reserved) => reserved,
            Err(AccessError::Conflict) => return Err("busy"),
            Err(_) => return Err("offline"),
        };
        if !reserved.offers.update {
            return Err("not_offered");
        }
        let orders = reserved.orders.clone();
        let mut work = vec![reserved];
        for tools in [false, true] {
            match self.script_agents.reserve_terminal(identity, tools) {
                Ok(reserved) => work.push(reserved),
                Err(AccessError::Conflict) => return Err("busy"),
                // The device does not offer it.
                Err(_) => {}
            }
        }
        let support = self.remote_grants.hold(identity).map_err(|_| "busy")?;
        Ok((
            orders,
            Held {
                _work: work,
                _support: support,
            },
        ))
    }

    /// A file of a release, for a device that was offered it.
    pub(crate) async fn open_release_file(
        &self,
        identity: AgentIdentity,
        sha256: &[u8],
    ) -> Result<PathBuf> {
        let store = self.releases.get().ok_or(AccessError::Denied)?;
        let offered: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.agent_updates u JOIN midas.agent_release_files f ON f.version IN (u.version, u.from_version) WHERE u.tenant_id = $1 AND u.device_id = $2 AND u.status = 'offered' AND f.sha256 = $3 AND f.ready)")
            .bind(identity.tenant).bind(identity.device).bind(sha256).fetch_one(&self.pool).await?;
        match offered {
            true => Ok(store.directory.join(hex::encode(sha256))),
            false => Err(AccessError::Denied),
        }
    }
}

fn platform_name(platform: midas_release::Platform) -> Result<String> {
    match serde_json::to_value(platform) {
        Ok(serde_json::Value::String(name)) => Ok(name),
        _ => Err(AccessError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_harmed_test_device_stops_a_release_and_later_a_twentieth() {
        assert!(!harmful("test", 0, 3));
        assert!(harmful("test", 1, 100));
        for (bad, all, stops) in [
            (1, 1, false),
            (1, 10, false),
            (2, 2, true),
            (2, 40, true),
            (2, 41, false),
            (5, 100, true),
            (49, 1000, false),
            (50, 1000, true),
        ] {
            assert_eq!(harmful("pilot", bad, all), stops, "{bad} of {all}");
            assert_eq!(harmful("all", bad, all), stops, "{bad} of {all}");
        }
    }

    #[test]
    fn devices_name_their_package_as_releases_do() {
        assert_eq!(
            platform_name(midas_release::Platform::Windows).unwrap(),
            "windows-x64-msi"
        );
    }
}
