//! Releases of the agent from the platform administrator's upload to devices that replace
//! themselves, with a stand-in for the installer only.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use midas_agent_core::{
    connection::{Settings, Status, run},
    enrollment::{Identity, Server},
    packages::{Fetch, fetcher},
    update::{Host, System, Updates},
};
use midas_protocol::enrollment::EnrollAnswer;
use midas_release::{Key, Package, Platform, Release, Signed, Version, to_sign};
use midas_server::{
    authorization::Authorizer,
    database::{Database, driver as sqlx},
    packages::Store,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use tokio::sync::watch;
use uuid::Uuid;

use super::{
    administration::{Client, call},
    enrollment::{admin_of, roots},
    restored::{Running, World},
};

const API: &str = "/api/platform/agent-releases";

fn content(version: Version) -> Vec<u8> {
    // Longer than one frame of the download.
    format!("{version} ").repeat(40_000).into_bytes()
}

fn signed(pair: &Ed25519KeyPair, version: Version, rollback_to: Version) -> Signed {
    let bytes = content(version);
    let package = Package {
        platform: Platform::Debian,
        name: format!("midas-agent_{version}-1_amd64.deb"),
        size: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(&bytes)),
    };
    let created = "2026-12-31T10:00:00Z".to_owned();
    let release = Release::new(version, rollback_to, created, vec![package]).unwrap();
    let text = serde_json::to_string(&release).unwrap();
    let signature = pair.sign(&to_sign(&text));
    Signed::new(text, signature.as_ref())
}

/// A device whose installer exchanges the running program.
struct Device {
    id: Uuid,
    folder: PathBuf,
    port: u16,
    tls: Arc<rustls::ClientConfig>,
    fetch: Fetch,
    key: Key,
    /// A version that never comes up.
    broken: Version,
    stop: Mutex<Option<watch::Sender<bool>>>,
    runs: Mutex<Version>,
    runtime: tokio::runtime::Handle,
}

struct Installer(Mutex<std::sync::Weak<Device>>);

impl System for Installer {
    fn platform(&self) -> Platform {
        Platform::Debian
    }
    fn trusted(&self, _: &Path) -> bool {
        true
    }
    fn installed(&self) -> Option<Version> {
        None
    }

    fn arm(&self, _: Duration) -> io::Result<()> {
        Ok(())
    }
    fn disarm(&self) {}
    fn install(&self, file: &Path, back: bool) -> io::Result<()> {
        let text = std::fs::read_to_string(file)?;
        let version: Version = text.split(' ').next().unwrap().parse().unwrap();
        let device = self.0.lock().unwrap().upgrade().unwrap();
        assert_eq!(back, version < *device.runs.lock().unwrap());
        device.start(version);
        Ok(())
    }
}

impl Device {
    fn updates(self: &Arc<Self>, version: Version) -> Updates {
        let system = Arc::new(Installer(Mutex::new(Arc::downgrade(self))));
        Updates::open(self.folder.clone(), vec![self.key.clone()], version, system).unwrap()
    }

    fn start(self: &Arc<Self>, version: Version) {
        if let Some(stop) = self.stop.lock().unwrap().take() {
            stop.send_replace(true);
        }
        *self.runs.lock().unwrap() = version;
        if version == self.broken {
            return;
        }
        let settings = Settings {
            agent_version: version.to_string(),
            package: "linux-x64-deb".into(),
            update: Some(Host {
                backend: Arc::new(self.updates(version)),
                fetch: self.fetch.clone(),
            }),
            ..Settings::new("127.0.0.1".into(), self.port, self.tls.clone(), "linux")
        };
        let (status, _) = watch::channel(Status::Connecting { attempt: 0 });
        let (stop, stopped) = watch::channel(false);
        self.runtime.spawn(run(settings, status, stopped));
        *self.stop.lock().unwrap() = Some(stop);
    }

    fn runs(&self) -> Version {
        *self.runs.lock().unwrap()
    }
}

struct Trial<'a> {
    running: &'a Running,
    admin: Client,
    devices: Vec<Arc<Device>>,
}

impl Trial<'_> {
    async fn ask(
        &self,
        client: &Client,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let (status, answer, _) =
            call(&self.running.app, method, path, Some(client), body, &[]).await;
        (status, answer)
    }

    async fn put(&self, version: Version, bytes: Vec<u8>) -> StatusCode {
        let path = format!("{API}/{version}/linux-x64-deb/parts/0");
        super::administration::put(&self.running.app, &path, &self.admin, bytes).await
    }

    async fn publish(&self, pair: &Ed25519KeyPair, version: Version, rollback_to: Version) {
        let release = json!(signed(pair, version, rollback_to));
        let (status, _) = self.ask(&self.admin, "POST", API, Some(release)).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            self.put(version, content(version)).await,
            StatusCode::NO_CONTENT
        );
    }

    async fn stage(&self, version: Version, stage: &str) -> StatusCode {
        let path = format!("{API}/{version}/stage");
        let body = json!({ "stage": stage });
        self.ask(&self.admin, "POST", &path, Some(body)).await.0
    }

    async fn release(&self, version: Version) -> Value {
        let (status, overview) = self.ask(&self.admin, "GET", API, None).await;
        assert_eq!(status, StatusCode::OK);
        let releases = overview["releases"].as_array().unwrap();
        releases
            .iter()
            .find(|release| release["version"] == version.to_string())
            .unwrap()
            .clone()
    }

    async fn tick(&self) {
        self.running.enrollment.update_tick().await.unwrap();
    }

    async fn until(&self, what: &str, holds: impl Fn(&[Arc<Device>]) -> bool) {
        for _ in 0..200 {
            if holds(&self.devices) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let runs: Vec<_> = self.devices.iter().map(|device| device.runs()).collect();
        let (_, overview) = self.ask(&self.admin, "GET", API, None).await;
        panic!("timed out waiting for {what}: {runs:?} {overview:#}");
    }

    async fn result(&self, version: Version, expected: Value) {
        for _ in 0..200 {
            if self.release(version).await["results"] == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!(
            "{} instead of {expected}",
            self.release(version).await["results"]
        );
    }
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let world = World::new();
    let tenant = Uuid::new_v4();
    let mut tx = database.begin(tenant).await.unwrap();
    tx.create_tenant("Agent updates").await.unwrap();
    tx.commit().await.unwrap();
    let running = world.serve(database).await;
    let policy = Authorizer::new(database);
    let platform = admin_of(&running.web, &policy, tenant, "release-manager").await;
    let other = admin_of(&running.web, &policy, tenant, "release-outsider").await;
    sqlx::query("UPDATE midas.operators SET platform_admin = true WHERE login = 'release-manager'")
        .execute(&mut *admin)
        .await
        .unwrap();
    let place = std::env::temp_dir().join(format!("midas-releases-{}", Uuid::new_v4()));
    std::fs::create_dir(&place).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let pair = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    let stranger = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
    let key: Key = BASE64.encode(pair.public_key()).parse().unwrap();
    let store = Store::open(place.clone(), 1 << 20, 1 << 20).unwrap();
    running.enrollment.set_packages(store);
    running
        .enrollment
        .set_releases(vec![key.clone()], &place)
        .unwrap();

    let (first, good, bad) = (Version(1, 0, 0), Version(1, 1, 0), Version(1, 2, 0));
    let mut devices = Vec::new();
    for number in 0..8 {
        let identity = Identity::generate().unwrap();
        let token = running.token(&platform, tenant).await;
        let EnrollAnswer::Issued(issued) = running.enroll(token, &identity).await.unwrap() else {
            panic!("a preapproved token gives the certificate at once");
        };
        let tls = identity
            .client_config(roots(&world.server_ca), &issued.certificate)
            .unwrap();
        let device = Arc::new(Device {
            id: issued.device_id,
            folder: place.join(format!("device-{number}")),
            port: running.agents,
            fetch: fetcher(Server {
                host: "127.0.0.1".into(),
                port: running.agents,
                tls: tls.clone(),
                timeout: Duration::from_secs(5),
            }),
            tls,
            key: key.clone(),
            broken: bad,
            stop: Mutex::default(),
            runs: Mutex::new(first),
            runtime: tokio::runtime::Handle::current(),
        });
        device.start(first);
        devices.push(device);
    }
    // The first device is for trials.
    let group = Uuid::new_v4();
    sqlx::query("INSERT INTO midas.device_groups (tenant_id, id, name) VALUES ($1, $2, 'Test')")
        .bind(tenant)
        .bind(group)
        .execute(&mut *admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO midas.device_group_members (tenant_id, group_id, device_id) VALUES ($1, $2, $3)")
        .bind(tenant).bind(group).bind(devices[0].id).execute(&mut *admin).await.unwrap();
    sqlx::query("INSERT INTO midas.policy_values (tenant_id, level, scope_id, key, value, updated_by) SELECT $1, 'group', $2, 'agent.ring', 0, id FROM midas.operators WHERE login = 'release-manager'")
        .bind(tenant).bind(group).execute(&mut *admin).await.unwrap();
    let trial = Trial {
        running: &running,
        admin: platform,
        devices,
    };

    // Only the publisher's own releases, from the platform's administrator, with their own files.
    let release = json!(signed(&pair, good, first));
    let asked = trial.ask(&other, "POST", API, Some(release.clone())).await;
    assert_eq!(asked.0, StatusCode::NOT_FOUND);
    assert_eq!(
        trial.ask(&other, "GET", API, None).await.0,
        StatusCode::NOT_FOUND
    );
    let foreign = json!(signed(&stranger, good, first));
    let asked = trial.ask(&trial.admin, "POST", API, Some(foreign)).await;
    assert_eq!(asked.0, StatusCode::BAD_REQUEST);
    let asked = trial
        .ask(&trial.admin, "POST", API, Some(release.clone()))
        .await;
    assert_eq!(asked, (StatusCode::CREATED, json!({ "version": "1.1.0" })));
    let asked = trial.ask(&trial.admin, "POST", API, Some(release)).await;
    assert_eq!(asked.0, StatusCode::CONFLICT);
    assert_eq!(
        trial.stage(good, "test").await,
        StatusCode::CONFLICT,
        "no file yet"
    );
    let mut wrong = content(good);
    wrong[100] ^= 1;
    assert_eq!(trial.put(good, wrong).await, StatusCode::BAD_REQUEST);
    assert_eq!(trial.put(good, vec![0]).await, StatusCode::BAD_REQUEST);
    assert_eq!(trial.release(good).await["stage"], "uploading");
    assert_eq!(trial.put(good, content(good)).await, StatusCode::NO_CONTENT);
    assert_eq!(trial.release(good).await["stage"], "ready");
    assert_eq!(
        trial.stage(good, "all").await,
        StatusCode::CONFLICT,
        "one by one"
    );
    assert_eq!(trial.stage(good, "test").await, StatusCode::NO_CONTENT);

    // Without the package of what runs now there is no way back, so nothing is offered.
    trial.tick().await;
    assert_eq!(trial.release(good).await["results"], json!([]));
    trial.publish(&pair, first, first).await;
    trial.tick().await;
    trial
        .until("the test device", |devices| devices[0].runs() == good)
        .await;
    trial
        .result(good, json!([{ "status": "done", "devices": 1 }]))
        .await;
    // Its connection lasted long enough.
    trial.devices[0].updates(good).confirm();
    trial.tick().await;
    assert!(
        trial.devices[1..]
            .iter()
            .all(|device| device.runs() == first)
    );

    // Everybody else, but only a few at once.
    assert_eq!(trial.stage(good, "pilot").await, StatusCode::NO_CONTENT);
    trial.tick().await;
    assert_eq!(
        trial.release(good).await["waiting"],
        json!([]),
        "not their turn yet"
    );
    assert_eq!(trial.stage(good, "all").await, StatusCode::NO_CONTENT);
    assert_eq!(
        trial.release(good).await["results"],
        json!([{ "status": "done", "devices": 1 }])
    );
    let stop = format!("/api/tenants/{tenant}/emergency-stop");
    let reason = json!({ "reason": "trial" });
    let (status, _) = trial.ask(&other, "POST", &stop, Some(reason)).await;
    assert_eq!(status, StatusCode::OK);
    trial.tick().await;
    let held = trial.release(good).await;
    assert_eq!(held["results"][0]["devices"], 1);
    assert_eq!(
        held["waiting"],
        json!([{ "status": "halted", "devices": 7 }])
    );
    let (status, _) = trial.ask(&other, "DELETE", &stop, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let connected = "SELECT count(*) FROM midas.devices d WHERE d.tenant_id = $1 AND EXISTS (SELECT 1 FROM midas.device_connectivity c WHERE c.device_id = d.id AND c.online)";
    let online: i64 = sqlx::query_scalar(connected)
        .bind(tenant)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    assert_eq!(online, 8);
    // A server without a maintenance window is left alone, and the panel can tell why.
    let kind = "UPDATE midas.devices SET kind = $2 WHERE id = $1";
    sqlx::query(kind)
        .bind(trial.devices[7].id)
        .bind("server")
        .execute(&mut *admin)
        .await
        .unwrap();
    let mut most = 0;
    for _ in 0..200 {
        trial.tick().await;
        let results = trial.release(good).await["results"].clone();
        let of = |status: &str| {
            let rows = results.as_array().unwrap();
            let row = rows.iter().find(|row| row["status"] == status);
            row.map_or(0, |row| row["devices"].as_i64().unwrap())
        };
        most = most.max(of("offered") + of("installing"));
        if of("done") == 7 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!((1..=5).contains(&most), "{most} at once");
    let waiting = trial.release(good).await["waiting"].clone();
    assert_eq!(waiting, json!([{ "status": "no_window", "devices": 1 }]));
    assert_eq!(trial.devices[7].runs(), first);
    sqlx::query(kind)
        .bind(trial.devices[7].id)
        .bind("workstation")
        .execute(&mut *admin)
        .await
        .unwrap();
    trial.tick().await;
    trial
        .until("everybody", |devices| {
            devices.iter().all(|d| d.runs() == good)
        })
        .await;

    // A release that breaks the test device goes no further, and the device returns by itself.
    trial.publish(&pair, bad, first).await;
    assert_eq!(trial.stage(bad, "test").await, StatusCode::NO_CONTENT);
    trial.tick().await;
    trial
        .until("the broken release", |devices| devices[0].runs() == bad)
        .await;
    trial
        .result(bad, json!([{ "status": "installing", "devices": 1 }]))
        .await;
    let device = trial.devices[0].clone();
    tokio::task::spawn_blocking(move || device.updates(good).undo())
        .await
        .unwrap()
        .unwrap();
    trial
        .result(bad, json!([{ "status": "returned", "devices": 1 }]))
        .await;
    assert_eq!(trial.devices[0].runs(), good);
    let release = trial.release(bad).await;
    assert_eq!(
        (&release["stage"], &release["stopped_reason"]),
        (&json!("stopped"), &json!("failures"))
    );
    assert_eq!(trial.stage(bad, "pilot").await, StatusCode::CONFLICT);
    trial.tick().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(trial.devices.iter().all(|device| device.runs() == good));
    let (_, overview) = trial.ask(&trial.admin, "GET", API, None).await;
    assert_eq!(
        overview["fleet"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["version"] == "1.1.0")
            .unwrap(),
        &json!({ "version": "1.1.0", "package": "linux-x64-deb", "devices": 8, "known": true })
    );
    let told: Vec<(String, String)> = sqlx::query_as("SELECT action, details->>'status' FROM midas.tenant_audit WHERE tenant_id = $1 AND action = 'agent.update_end' AND details->>'version' = '1.2.0'")
        .bind(tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(
        told,
        [("agent.update_end".to_owned(), "returned".to_owned())]
    );
    for device in &trial.devices {
        if let Some(stop) = device.stop.lock().unwrap().take() {
            stop.send_replace(true);
        }
    }
    sqlx::query(
        "UPDATE midas.operators SET platform_admin = false WHERE login = 'release-manager'",
    )
    .execute(&mut *admin)
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    std::fs::remove_dir_all(place).unwrap();
}
