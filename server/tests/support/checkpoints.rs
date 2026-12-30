use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{Router, extract::State, http::HeaderMap, http::StatusCode, routing::post};
use midas_server::{
    alerts::Mailer,
    checkpoints::{
        Checkpoints, Evidence, Finding, Kind, Receiver, Report, Signer, Sink, compare, copies,
    },
    database::{Database, driver as sqlx},
    transport::{pem_resolver, server_config},
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use sqlx::PgConnection;
use uuid::Uuid;
use zeroize::Zeroizing;

async fn events(admin: &mut PgConnection, tenant: Uuid, count: i64) {
    sqlx::query("INSERT INTO midas.tenant_audit (tenant_id, action, outcome, details) SELECT $1, 'device.refresh', 'success', jsonb_build_object('number', n) FROM generate_series(1, $2) n")
        .bind(tenant).bind(count).execute(admin).await.unwrap();
}

/// What a database administrator can do: change an entry and make the whole chain fit again.
async fn rewrite(admin: &mut PgConnection, tenant: Uuid, from: i64) {
    sqlx::query("UPDATE midas.tenant_audit SET details = '{\"number\": 999}' WHERE tenant_id = $1 AND sequence = $2")
        .bind(tenant).bind(from).execute(&mut *admin).await.unwrap();
    let last: i64 =
        sqlx::query_scalar("SELECT max(sequence) FROM midas.tenant_audit WHERE tenant_id = $1")
            .bind(tenant)
            .fetch_one(&mut *admin)
            .await
            .unwrap();
    for sequence in from..=last {
        sqlx::query("UPDATE midas.tenant_audit a SET previous_hash = p.hash FROM midas.tenant_audit p WHERE a.tenant_id = $1 AND a.sequence = $2 AND p.tenant_id = $1 AND p.sequence = $2 - 1")
            .bind(tenant).bind(sequence).execute(&mut *admin).await.unwrap();
        sqlx::query("UPDATE midas.tenant_audit SET hash = midas.audit_hash(previous_hash, sequence, occurred_at, tenant_id, action, outcome, actor_operator_id, actor_session_id, subject_operator_id, device_id, source, details) WHERE tenant_id = $1 AND sequence = $2")
            .bind(tenant).bind(sequence).execute(&mut *admin).await.unwrap();
    }
}

type Received = Arc<Mutex<Vec<(String, String)>>>;

/// A log archive that is not available the first time.
async fn receiver(received: Received) -> (webauthn_rs::prelude::Url, rustls::RootCertStore) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root = params.self_signed(&key).unwrap().pem();
    let issuer = Issuer::new(params, key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    let resolver = pem_resolver(leaf.pem().as_bytes(), key.serialize_pem().as_bytes()).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(0));
    let app = Router::new()
        .route(
            "/append",
            post(
                |State((received, calls)): State<(Received, Arc<Mutex<i32>>)>,
                 headers: HeaderMap,
                 body: String| async move {
                    let mut calls = calls.lock().unwrap();
                    *calls += 1;
                    if *calls == 1 {
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                    let token = headers["authorization"].to_str().unwrap().to_owned();
                    received.lock().unwrap().push((token, body));
                    StatusCode::CREATED
                },
            ),
        )
        .with_state((received, calls));
    tokio::spawn(
        axum_server::from_tcp_rustls(
            listener,
            axum_server::tls_rustls::RustlsConfig::from_config(
                server_config(resolver, None, None).unwrap(),
            ),
        )
        .unwrap()
        .serve(app.into_make_service()),
    );
    let roots = midas_server::install::certificate::roots(Some(root.as_bytes())).unwrap();
    (
        format!("https://localhost:{port}/append").parse().unwrap(),
        roots,
    )
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let tenants: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    for tenant in &tenants {
        sqlx::query("INSERT INTO midas.tenants (id, name) VALUES ($1, 'Checkpoint fixture')")
            .bind(tenant)
            .execute(&mut *admin)
            .await
            .unwrap();
        events(admin, *tenant, 5).await;
    }
    let [rewritten, shortened, removed, regrown] = tenants[..] else {
        unreachable!()
    };
    let folder = std::env::temp_dir().join(format!("midas-evidence-{}", Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let received = Received::default();
    let (url, roots) = receiver(received.clone()).await;
    let signer = Signer::new(&[7; 32]).unwrap();
    let key = signer.public_key();
    let sinks = vec![
        Sink::Folder(folder.clone()),
        Sink::Https(Box::new(
            Receiver::new(&url, Some(Zeroizing::new("archive-token\n".into())), roots).unwrap(),
        )),
    ];
    let checkpoints = Checkpoints::new(
        database,
        signer,
        "https://midas.example".into(),
        Duration::ZERO,
        sinks,
        Arc::new(Mailer::Disabled),
    );
    assert_eq!(checkpoints.create().await.unwrap(), Some(1));
    assert_eq!(
        checkpoints.create().await.unwrap(),
        None,
        "nothing happened"
    );
    for tenant in &tenants {
        events(admin, *tenant, 5).await;
    }
    checkpoints.tick().await.unwrap();
    for tenant in &tenants {
        events(admin, *tenant, 2).await;
    }

    // The archive refused the first one; both arrive in order once it is due again.
    let state = copies(database).await.unwrap();
    assert_eq!(state[0].sink, "folder");
    assert_eq!((state[0].number, state[0].waiting), (Some(2), 0));
    assert_eq!((state[1].number, state[1].waiting), (None, 2));
    assert_eq!(state[1].error.as_deref(), Some("status_503"));
    sqlx::query("UPDATE midas.audit_deliveries SET next_attempt_at = clock_timestamp()")
        .execute(&mut *admin)
        .await
        .unwrap();
    checkpoints.deliver().await.unwrap();
    let arrived = received.lock().unwrap().clone();
    assert_eq!(arrived.len(), 2);
    assert!(
        arrived
            .iter()
            .all(|(token, _)| token == "Bearer archive-token")
    );
    let state = copies(database).await.unwrap();
    assert_eq!((state[1].number, state[1].waiting), (Some(2), 0));
    assert_eq!(state[1].error, None);

    let files = || {
        std::fs::read_dir(&folder).unwrap().map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, std::fs::read(entry.path()).unwrap())
        })
    };
    let evidence = Evidence::read(files(), &key).unwrap();
    assert_eq!(evidence.len(), 2);
    assert!(evidence.rejected.is_empty() && evidence.absent.is_empty());
    let sent = Evidence::read(
        arrived
            .into_iter()
            .map(|(_, body)| (String::new(), body.into_bytes())),
        &key,
    )
    .unwrap();
    assert_eq!(sent.len(), 2);
    // Another trial damaged its own chains on purpose; those show up here as well.
    let ours = |mut report: Report| {
        report.findings.retain(|finding| {
            tenants
                .iter()
                .any(|tenant| finding.chain == tenant.to_string())
        });
        report
    };
    let report = ours(compare(database, &evidence).await.unwrap());
    assert_eq!(report.findings, []);
    assert!(report.uncovered >= 8, "two new entries in each of the four");

    let statements = [
        "UPDATE midas.audit_checkpoints SET body = body",
        "DELETE FROM midas.audit_checkpoints",
        "TRUNCATE midas.audit_checkpoints CASCADE",
    ];
    for statement in statements {
        let error = sqlx::query(statement)
            .execute(&mut *admin)
            .await
            .unwrap_err();
        assert_eq!(error.as_database_error().unwrap().code().unwrap(), "42501");
    }

    for trigger in ["DISABLE", "ENABLE"] {
        sqlx::raw_sql(sqlx_core::sql_str::AssertSqlSafe(format!(
            "ALTER TABLE midas.tenant_audit {trigger} TRIGGER audit_immutable"
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
        if trigger == "ENABLE" {
            break;
        }
        rewrite(admin, rewritten, 7).await;
        for (tenant, from) in [(shortened, 9), (removed, 1), (regrown, 8)] {
            sqlx::query("DELETE FROM midas.tenant_audit WHERE tenant_id = $1 AND sequence >= $2")
                .bind(tenant)
                .bind(from)
                .execute(&mut *admin)
                .await
                .unwrap();
        }
        events(admin, regrown, 6).await;
    }
    let report = ours(compare(database, &evidence).await.unwrap());
    let second = |chain: Uuid, kind, from, to| {
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.chain == chain.to_string())
            .unwrap();
        let (number, _) = finding.shown_by.clone().unwrap();
        assert_eq!(
            finding,
            &Finding {
                chain: chain.to_string(),
                kind,
                from,
                to,
                shown_by: finding.shown_by.clone(),
            }
        );
        number
    };
    // None of these is visible in the database alone: every chain that is left fits together.
    assert!(report.findings.iter().all(|f| f.kind != Kind::Broken));
    assert_eq!(report.findings.len(), 4);
    assert_eq!(second(rewritten, Kind::Rewritten, 6, 10), 2);
    assert_eq!(second(shortened, Kind::CutShort, 9, 10), 2);
    assert_eq!(second(removed, Kind::Removed, 1, 10), 1);
    assert_eq!(second(regrown, Kind::Rewritten, 6, 10), 2);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Everything the whole suite left in the log: only known fields, and nothing like a secret.
pub async fn no_secrets(admin: &mut PgConnection) {
    let details: Vec<(String, String, String)> = sqlx::query_as("SELECT DISTINCT a.action, d.key, d.value::text FROM (SELECT action, details FROM midas.platform_audit UNION ALL SELECT action, details FROM midas.tenant_audit) a, jsonb_each(a.details) d ORDER BY 1, 2, 3")
        .fetch_all(admin).await.unwrap();
    assert!(details.len() > 100);
    let mut unexpected = Vec::new();
    for (action, key, value) in details {
        let text = value.trim_matches('"');
        // Fields that look alike but have a harmless form of their own.
        let harmless = match key.as_str() {
            "token_id" => Uuid::parse_str(text).is_ok(),
            "exit_code" => value.parse::<i64>().is_ok(),
            "sha256" | "head" => text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()),
            "path" | "folder" | "to" => text.contains(['/', '\\']),
            _ => false,
        };
        if harmless {
            continue;
        }
        let lower = key.to_lowercase();
        let named = [
            "password",
            "secret",
            "token",
            "code",
            "cookie",
            "csrf",
            "credential",
        ]
        .iter()
        .any(|word| lower.contains(word));
        // Long unbroken words are keys, tokens or encoded data; identifiers and hashes are not.
        let encoded = value
            .split(|c: char| !(c.is_ascii_alphanumeric() || "+/=_-".contains(c)))
            .any(|word| {
                word.len() >= 24
                    && Uuid::parse_str(word).is_err()
                    && word.bytes().any(|b| b.is_ascii_digit())
                    && word.bytes().any(|b| b.is_ascii_alphabetic())
            });
        if named || encoded {
            unexpected.push(format!("{action} {key} {value}"));
        }
    }
    assert!(unexpected.is_empty(), "{unexpected:#?}");
}
