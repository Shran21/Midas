//! A server that returns to a backup on another database: what comes back, and what must not.

use std::{path::PathBuf, process::Command, sync::Arc, time::Duration};

use axum::{Router, http::StatusCode};
use axum_server::tls_rustls::RustlsConfig;
use midas_agent_core::{
    connection::Status,
    enrollment::{EnrollError, Identity, Server, enroll},
};
use midas_protocol::enrollment::{EnrollAnswer, EnrollRequest, Kind, Platform};
use midas_server::{
    agent::AgentProtocol,
    agent_router_with,
    alerts::Mailer,
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::Authorizer,
    checkpoints::{Checkpoints, Evidence, Signer, Sink, compare},
    database::{Database, connection_options, driver as sqlx, migrate},
    enrollment::{Authority, Enrollment},
    install::backup,
    revocations::{self, Journal},
    transport::{PeerCertificates, pem_resolver, server_config},
    web_router_with,
};
use rcgen::{CertificateParams, ExtendedKeyUsagePurpose, KeyPair};
use rustls::ClientConfig;
use serde_json::json;
use sqlx::{Connection, PgConnection};
use sqlx_core::sql_str::AssertSqlSafe;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    administration::{Client, ORIGIN, call},
    enrollment::{Agent, admin_of, authority, listener, roots, verifying},
};

const RESTORED: &str = "midas_test_restored";

/// What the backup's keys are to the real server: the same on both sides.
pub(super) struct World {
    agent_ca: String,
    agent_key: String,
    pub(super) server_ca: rcgen::Certificate,
    leaf: (String, String),
    key: [u8; 32],
}

pub(super) struct Running {
    pub(super) app: Router,
    pub(super) web: Arc<WebAuth>,
    pub(super) enrollment: Arc<Enrollment>,
    server: Server,
    pub(super) agents: u16,
}

impl World {
    pub(super) fn new() -> Self {
        let (agent_ca, _, agent_key) = authority("MIDAS agent CA");
        let (server_ca, issuer, _) = authority("MIDAS restored server CA");
        let key = KeyPair::generate().unwrap();
        let mut params =
            CertificateParams::new(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let leaf = params.signed_by(&key, &issuer).unwrap();
        Self {
            agent_ca: agent_ca.pem(),
            agent_key,
            server_ca,
            leaf: (leaf.pem(), key.serialize_pem()),
            key: [3; 32],
        }
    }

    pub(super) async fn serve(&self, database: &Database) -> Running {
        let resolver = || pem_resolver(self.leaf.0.as_bytes(), self.leaf.1.as_bytes()).unwrap();
        let enrollment = Arc::new(Enrollment::new(
            database,
            Authority::from_pem(&self.agent_ca, &self.agent_key).unwrap(),
        ));
        enrollment.load_halt().await.unwrap();
        let mut config = AuthConfig::new(Url::parse(ORIGIN).unwrap(), Zeroizing::new(self.key));
        config.account_attempts = 300;
        config.source_attempts = 1000;
        let web = Arc::new(
            WebAuth::new(database, config, SessionConfig::default(), 4)
                .await
                .unwrap()
                .with_enrollment(enrollment.clone()),
        );
        let (web_listener, port) = listener();
        tokio::spawn(
            axum_server::from_tcp_rustls(
                web_listener,
                RustlsConfig::from_config(server_config(resolver(), None, None).unwrap()),
            )
            .unwrap()
            .serve(web_router_with(Some(enrollment.clone())).into_make_service()),
        );
        let (agent_listener, agents) = listener();
        let protocol = AgentProtocol {
            keepalive: Duration::from_secs(1),
            identities: Some(enrollment.clone()),
            ..AgentProtocol::default()
        };
        let acceptor = PeerCertificates::new(
            server_config(resolver(), Some(self.agent_ca.as_bytes()), None).unwrap(),
        );
        tokio::spawn(
            axum_server::from_tcp(agent_listener)
                .unwrap()
                .acceptor(acceptor)
                .serve(agent_router_with(protocol).into_make_service()),
        );
        Running {
            app: router(web.clone()),
            web,
            enrollment,
            server: Server {
                host: "127.0.0.1".into(),
                port,
                tls: verifying(&self.server_ca),
                timeout: Duration::from_secs(5),
            },
            agents,
        }
    }
}

impl Running {
    pub(super) async fn token(&self, manager: &Client, tenant: Uuid) -> String {
        let (status, created, _) = call(
            &self.app,
            "POST",
            &format!("/api/tenants/{tenant}/enrollment-tokens"),
            Some(manager),
            Some(json!({ "site_id": null, "platform": "windows", "kind": "workstation", "preapproved": true, "lifetime_hours": 24 })),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        created["token"].as_str().unwrap().to_owned()
    }

    pub(super) async fn enroll(
        &self,
        token: String,
        identity: &Identity,
    ) -> Result<EnrollAnswer, EnrollError> {
        let request = EnrollRequest {
            token,
            csr: identity.signing_request().unwrap(),
            platform: Platform::Windows,
            kind: Kind::Workstation,
            name: "PC-01".into(),
        };
        enroll(&self.server, &request).await
    }

    async fn connects(&self, tls: &Arc<ClientConfig>) {
        let mut agent = Agent::start(self.agents, tls.clone());
        agent
            .reach("the known device", |status| {
                matches!(status, Status::Connected { .. })
            })
            .await;
        agent.stop();
    }
}

fn tool(name: &str) -> Command {
    let folder = std::env::var_os("MIDAS_TEST_POSTGRES_BIN").map(PathBuf::from);
    Command::new(folder.unwrap_or_default().join(name))
}

pub async fn verify(
    database: &Database,
    admin: &mut PgConnection,
    [admin_url, runtime_url, migrator_url]: [&str; 3],
) {
    let world = World::new();
    let tenant = Uuid::new_v4();
    let mut tx = database.begin(tenant).await.unwrap();
    tx.create_tenant("Restored").await.unwrap();
    tx.commit().await.unwrap();
    let running = world.serve(database).await;
    let manager = admin_of(
        &running.web,
        &Authorizer::new(database),
        tenant,
        "restore-manager",
    )
    .await;
    let mut devices = Vec::new();
    for _ in 0..2 {
        let identity = Identity::generate().unwrap();
        let token = running.token(&manager, tenant).await;
        let EnrollAnswer::Issued(issued) = running.enroll(token, &identity).await.unwrap() else {
            panic!("a preapproved token gives the certificate at once");
        };
        let tls = identity
            .client_config(roots(&world.server_ca), &issued.certificate)
            .unwrap();
        running.connects(&tls).await;
        devices.push((issued.device_id, tls));
    }
    let [(_, kept), (revoked, turned_away)] = &devices[..] else {
        unreachable!()
    };
    let leftover = running.token(&manager, tenant).await;
    // A task for one time and a daily one, both due soon, and a run that waits for its device.
    let jobs = [Uuid::new_v4(), Uuid::new_v4()];
    for (job, every) in jobs.iter().zip(["once", "day"]) {
        sqlx::query("INSERT INTO midas.script_jobs (tenant_id, id, script_id, version, parameters, operator_id, starts_at, every, zone, window_seconds, next_at) SELECT v.tenant_id, $1, v.script_id, v.version, '[]', (SELECT id FROM midas.operators LIMIT 1), clock_timestamp() - interval '3 days', $2, 'Europe/Budapest', 3600, clock_timestamp() FROM midas.script_versions v WHERE EXISTS (SELECT 1 FROM midas.devices d WHERE d.tenant_id = v.tenant_id) ORDER BY v.tenant_id, v.script_id LIMIT 1")
            .bind(job).bind(every).execute(&mut *admin).await.unwrap();
    }
    sqlx::query("INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, parameters, status, job_id, due_at, expires_at) SELECT j.tenant_id, gen_random_uuid(), (SELECT id FROM midas.devices d WHERE d.tenant_id = j.tenant_id LIMIT 1), j.script_id, j.version, '[]', 'waiting', j.id, clock_timestamp(), clock_timestamp() + interval '1 hour' FROM midas.script_jobs j WHERE j.id = $1")
        .bind(jobs[1]).execute(&mut *admin).await.unwrap();

    let place = std::env::temp_dir().join(format!("midas-restored-{}", Uuid::new_v4()));
    let (evidence_folder, notes) = (place.join("audit"), place.join(backup::REVOKED));
    std::fs::create_dir_all(&evidence_folder).unwrap();
    let signer = || Signer::new(&[7; 32]).unwrap();
    let checkpoints = |database: &Database, every: u64| {
        Checkpoints::new(
            database,
            signer(),
            "https://midas.example".into(),
            Duration::from_secs(every),
            vec![Sink::Folder(evidence_folder.clone())],
            Arc::new(Mailer::Disabled),
        )
    };
    checkpoints(database, 0).tick().await.unwrap();
    let known: i64 = sqlx::query_scalar("SELECT max(number) FROM midas.audit_checkpoints")
        .fetch_one(&mut *admin)
        .await
        .unwrap();

    let dump = place.join("database.dump");
    let made = tool("pg_dump")
        .args(["-Fc", "-d", admin_url, "-f"])
        .arg(&dump)
        .status()
        .unwrap();
    assert!(made.success());

    // Life goes on after the backup: a device is turned away, and the log grows.
    sqlx::query("INSERT INTO midas.backup_state DEFAULT VALUES")
        .execute(&mut *admin)
        .await
        .unwrap();
    let woken = running.enrollment.revoked.clone();
    let mut journal = Journal::new(database, notes.clone(), woken.clone());
    let (status, ..) = call(
        &running.app,
        "POST",
        &format!("/api/tenants/{tenant}/devices/{revoked}/revoke"),
        Some(&manager),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    tokio::time::timeout(Duration::from_secs(1), woken.notified())
        .await
        .expect("a revocation is noted at once");
    let owed = journal.tick().await.unwrap();
    assert!(owed >= 1);
    let state = backup::state(database).await.unwrap().unwrap();
    assert_eq!(state.notes_owed as usize, owed);
    assert_eq!(state.notes_error.as_deref(), Some("missing_folder"));
    assert!(!state.overdue && state.succeeded_at.is_none());
    std::fs::create_dir(&notes).unwrap();
    assert_eq!(journal.tick().await.unwrap(), 0);
    let state = backup::state(database).await.unwrap().unwrap();
    assert_eq!((state.notes_owed, state.notes_error), (0, None));
    checkpoints(database, 0).tick().await.unwrap();

    // Another machine: an empty database, then what the backup has.
    let there = |url: &str| format!("{}/{RESTORED}", url.rsplit_once('/').unwrap().0);
    sqlx::raw_sql("CREATE DATABASE midas_test_restored TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER builtin BUILTIN_LOCALE 'C.UTF-8' LC_COLLATE 'C' LC_CTYPE 'C'")
        .execute(&mut *admin).await.unwrap();
    let loaded = tool("pg_restore")
        .args(["--single-transaction", "--exit-on-error", "-d"])
        .arg(there(admin_url))
        .arg(&dump)
        .status()
        .unwrap();
    assert!(loaded.success());
    let options = connection_options(&there(admin_url), true).unwrap();
    let mut second = PgConnection::connect_with(&options).await.unwrap();
    let query = |url: &str| {
        // The parameters after the name stay with the connection.
        let (rest, name) = url.rsplit_once('/').unwrap();
        let parameters = name
            .split_once('?')
            .map_or("", |(_, parameters)| parameters);
        format!("{rest}/{RESTORED}?{parameters}")
    };
    migrate(&query(migrator_url), true).await.unwrap();
    let restored = Database::connect(&query(runtime_url), true, 4)
        .await
        .unwrap();

    // Without anything else the backup would let the revoked device in again.
    let naive = world.serve(&restored).await;
    naive.connects(kept).await;
    naive.connects(turned_away).await;

    let found = revocations::read(&notes).unwrap();
    assert!(!found.is_empty());
    let sql = backup::settle_sql("2026-12-31T02:30:00Z", 9, 0, &found);
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(&mut second)
        .await
        .unwrap();
    let running = world.serve(&restored).await;
    running.connects(kept).await;
    Agent::start(running.agents, turned_away.clone())
        .never_connects(Duration::from_secs(2))
        .await;
    let state: String = sqlx::query_scalar("SELECT enrollment FROM midas.devices WHERE id = $1")
        .bind(revoked)
        .fetch_one(&mut second)
        .await
        .unwrap();
    assert_eq!(state, "revoked");
    let identity = Identity::generate().unwrap();
    assert_eq!(
        running.enroll(leftover, &identity).await,
        Err(EnrollError::Rejected),
        "the token may have been used after the backup"
    );
    let (status, ..) = call(
        &running.app,
        "GET",
        &format!("/api/tenants/{tenant}/devices/pending"),
        Some(&manager),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "everybody signs in again");
    let stops: Vec<(Option<Uuid>, String)> = sqlx::query_as("SELECT tenant_id, reason FROM midas.emergency_stops WHERE lifted_at IS NULL AND tenant_id IS NULL")
        .fetch_all(&mut second).await.unwrap();
    assert_eq!(stops.len(), 1);
    assert!(stops[0].1.contains("2026-12-31T02:30:00Z"));

    let waiting: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM midas.script_runs WHERE status IN ('waiting', 'pending', 'running') OR NOT settled) + (SELECT count(*) FROM midas.device_restarts WHERE status IN ('waiting', 'warning', 'restarting')) + (SELECT count(*) FROM midas.patch_runs WHERE finished_at IS NULL) + (SELECT count(*) FROM midas.script_jobs WHERE next_at <= clock_timestamp())")
        .fetch_one(&mut second).await.unwrap();
    assert_eq!(waiting, 0, "nothing planned before the backup runs twice");
    let jobs: Vec<(String, bool, bool)> = sqlx::query_as("SELECT every, next_at IS NOT NULL, coalesce(next_at < clock_timestamp() + interval '25 hours', true) FROM midas.script_jobs WHERE id = ANY($1) ORDER BY every")
        .bind(&jobs[..]).fetch_all(&mut second).await.unwrap();
    assert_eq!(
        jobs,
        [("day".into(), true, true), ("once".into(), false, true)]
    );

    // The auditor sees that the server went back, and what is lost by it.
    let after = checkpoints(&restored, 3600);
    let number = after.create().await.unwrap().expect("due at once");
    assert_eq!(number, known + 9);
    after.deliver().await.unwrap();
    assert_eq!(after.create().await.unwrap(), None, "only the first one");
    let files = std::fs::read_dir(&evidence_folder).unwrap().map(|entry| {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        (name, std::fs::read(entry.path()).unwrap())
    });
    let evidence = Evidence::read(files, &signer().public_key()).unwrap();
    assert!(evidence.contradictions.is_empty() && evidence.rejected.is_empty());
    let [setback] = &evidence.setbacks[..] else {
        panic!("{:?}", evidence.setbacks);
    };
    assert_eq!(setback.number, number);
    assert!(
        setback
            .lost
            .iter()
            .any(|(chain, ..)| *chain == tenant.to_string())
    );
    let report = compare(&restored, &evidence).await.unwrap();
    assert!(
        !report
            .findings
            .iter()
            .any(|finding| finding.chain == tenant.to_string()),
        "{:?}",
        report.findings
    );
    restored.close().await;
    second.close().await.unwrap();
    sqlx::raw_sql("DROP DATABASE midas_test_restored WITH (FORCE)")
        .execute(&mut *admin)
        .await
        .unwrap();
    std::fs::remove_dir_all(place).unwrap();
}
