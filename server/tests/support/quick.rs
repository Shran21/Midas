//! Support without an installed agent, from the short code to the end.

use std::{net::SocketAddr, sync::Arc};

use axum::{Router, body::Body, extract::ConnectInfo, http::Request, http::StatusCode};
use http_body_util::BodyExt;
use midas_agent_core::enrollment::Identity;
use midas_protocol::quick::{END_PATH, POLL_PATH, START_PATH};
use midas_server::{
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::Authorizer,
    database::{Database, driver as sqlx},
    enrollment::{Authority, Enrollment, fingerprint},
    web_router_with,
};
use rustls::pki_types::{CertificateDer, pem::PemObject};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tower::ServiceExt;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    administration::{ORIGIN, call},
    enrollment::{admin_of, authority},
};

async fn ask(app: &Router, path: &str, source: &str, body: &Value) -> (StatusCode, Value) {
    let mut request = Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let source: SocketAddr = source.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(source));
    let answer = app.clone().oneshot(request).await.unwrap();
    let status = answer.status();
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let [tenant, other] = [Uuid::new_v4(), Uuid::new_v4()];
    sqlx::query("INSERT INTO midas.tenants (id, name) VALUES ($1, 'Quick'), ($2, 'Other')")
        .bind(tenant)
        .bind(other)
        .execute(&mut *admin)
        .await
        .unwrap();
    let (ca, _, key) = authority("Quick agent CA");
    let enrollment = Arc::new(Enrollment::new(
        database,
        Authority::from_pem(&ca.pem(), &key).unwrap(),
    ));
    let folder = std::env::temp_dir().join(format!("midas-quick-{tenant}.exe"));
    std::fs::write(&folder, "program").unwrap();
    enrollment.set_quick(midas_server::quick::Quick {
        agents: midas_protocol::quick::Agents {
            host: "agents.example.com".into(),
            port: 8444,
        },
        program: Some(folder.clone()),
        origin: Url::parse("https://help.example.com").unwrap(),
    });
    let mut config = AuthConfig::new(Url::parse(ORIGIN).unwrap(), Zeroizing::new([5; 32]));
    config.source_attempts = 1000;
    let web = Arc::new(
        WebAuth::new(database, config, SessionConfig::default(), 4)
            .await
            .unwrap()
            .with_enrollment(enrollment.clone()),
    );
    let policy = Authorizer::new(database);
    let panel = router(web.clone());
    let helper = admin_of(&web, &policy, tenant, &format!("quick-{tenant}")).await;
    let stranger = admin_of(&web, &policy, other, &format!("quick-{other}")).await;
    let public = web_router_with(Some(enrollment.clone()));

    let csr = || Identity::generate().unwrap().signing_request().unwrap();
    let begin = async |source: &str| {
        let body = json!({"csr": csr(), "name": "HOME-PC"});
        ask(&public, START_PATH, source, &body).await
    };
    let own = |started: &Value| json!({"id": started["id"], "secret": started["secret"]});
    let claim = async |who, tenant: Uuid, code: &Value| {
        let path = format!("/api/tenants/{tenant}/quick");
        let body = json!({ "code": code });
        let (status, body, _) = call(&panel, "POST", &path, Some(who), Some(body), &[]).await;
        (status, body)
    };
    let state = async |admin: &mut PgConnection, device: Uuid| -> String {
        sqlx::query_scalar("SELECT enrollment FROM midas.devices WHERE id = $1 AND quick")
            .bind(device)
            .fetch_one(admin)
            .await
            .unwrap()
    };

    let (status, first) = begin("192.0.2.1:5000").await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["code"].as_str().unwrap().len(), 9);
    assert_eq!(
        first["agents"],
        json!({"host": "agents.example.com", "port": 8444})
    );
    let download = Request::get("/quick/windows").body(Body::empty()).unwrap();
    let program = public.clone().oneshot(download).await.unwrap();
    let named = program.headers()["content-disposition"].to_str().unwrap();
    assert_eq!(
        named,
        "attachment; filename=\"midas-support_help.example.com.exe\""
    );
    std::fs::remove_file(folder).unwrap();
    assert_eq!(
        ask(&public, POLL_PATH, "192.0.2.1:5000", &own(&first))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    let mut foreign = own(&first);
    foreign["secret"] = json!("0".repeat(64));
    assert_eq!(
        ask(&public, POLL_PATH, "192.0.2.1:5000", &foreign).await.0,
        StatusCode::FORBIDDEN
    );

    // Only somebody of the customer, and with the right code.
    assert_eq!(
        claim(&stranger, tenant, &first["code"]).await.0,
        StatusCode::NOT_FOUND
    );
    let wrong = if first["code"] == "000000000" {
        "000000001"
    } else {
        "000000000"
    };
    assert_eq!(
        claim(&helper, tenant, &json!(wrong)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        claim(&helper, tenant, &json!("12")).await.0,
        StatusCode::BAD_REQUEST
    );
    // During an emergency stop nobody new comes in; the code stays good for afterwards.
    let stop = format!("/api/tenants/{tenant}/emergency-stop");
    let reason = Some(json!({"reason": "trial"}));
    let started = call(&panel, "POST", &stop, Some(&helper), reason, &[]).await;
    assert!(started.0.is_success(), "{}", started.1);
    assert_eq!(
        claim(&helper, tenant, &first["code"]).await.0,
        StatusCode::LOCKED
    );
    let lifted = call(&panel, "DELETE", &stop, Some(&helper), None, &[]).await;
    assert!(lifted.0.is_success(), "{}", lifted.1);
    let (status, taken) = claim(&helper, tenant, &first["code"]).await;
    assert_eq!(status, StatusCode::CREATED, "{taken}");
    assert_eq!(taken["name"], "HOME-PC");
    assert_eq!(
        claim(&helper, tenant, &first["code"]).await.0,
        StatusCode::NOT_FOUND,
        "a code works once"
    );
    let device: Uuid = taken["device"].as_str().unwrap().parse().unwrap();

    let (status, issued) = ask(&public, POLL_PATH, "192.0.2.1:5000", &own(&first)).await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    let pem = issued["certificate"].as_str().unwrap();
    let certificate = CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
    let (_, parsed) = x509_parser::parse_x509_certificate(&certificate).unwrap();
    let hours = parsed
        .validity()
        .time_to_expiration()
        .unwrap()
        .whole_hours();
    assert!((7..=8).contains(&hours), "{hours}");
    let admission = enrollment.admit(&certificate).await.unwrap();
    assert_eq!(
        (admission.identity.tenant, admission.identity.device),
        (tenant, device)
    );
    let noted: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.agent_credentials WHERE fingerprint = $1 AND expires_at < clock_timestamp() + interval '9 hours'")
        .bind(fingerprint(&certificate)).fetch_one(&mut *admin).await.unwrap();
    assert_eq!(noted, 1);

    // Closing the program ends everything, for good; a stranger to its secret cannot.
    ask(&public, END_PATH, "192.0.2.1:5000", &foreign).await;
    assert_eq!(state(admin, device).await, "active");
    assert_eq!(
        ask(&public, END_PATH, "192.0.2.1:5000", &own(&first))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(state(admin, device).await, "revoked");
    assert!(admission.signal.borrow().revoked, "the connection is cut");
    assert!(enrollment.admit(&certificate).await.is_none());
    assert_eq!(
        ask(&public, POLL_PATH, "192.0.2.1:5000", &own(&first))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // One that vanished is ended after two minutes, and any after eight hours.
    let mut left = Vec::new();
    for (source, change) in [
        (
            "192.0.2.2:1",
            "last_seen_at = clock_timestamp() - interval '3 minutes'",
        ),
        (
            "192.0.2.3:1",
            "last_seen_at = clock_timestamp(), decided_at = clock_timestamp() - interval '9 hours'",
        ),
        ("192.0.2.4:1", "last_seen_at = clock_timestamp()"),
    ] {
        let (_, started) = begin(source).await;
        let (_, taken) = claim(&helper, tenant, &started["code"]).await;
        let device: Uuid = taken["device"].as_str().unwrap().parse().unwrap();
        sqlx::raw_sql(sqlx_core::sql_str::AssertSqlSafe(format!(
            "UPDATE midas.devices SET {change} WHERE id = '{device}'"
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
        left.push(device);
    }
    assert_eq!(enrollment.quick_sweep().await.unwrap(), 2);
    for (device, expected) in left.iter().zip(["revoked", "revoked", "active"]) {
        assert_eq!(state(admin, *device).await, expected);
    }

    // Codes that ran out do nothing, and nobody can hoard them.
    let (_, late) = begin("192.0.2.5:1").await;
    sqlx::query("UPDATE midas.quick_requests SET expires_at = clock_timestamp()")
        .execute(&mut *admin)
        .await
        .unwrap();
    assert_eq!(
        claim(&helper, tenant, &late["code"]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ask(&public, POLL_PATH, "192.0.2.5:1", &own(&late)).await.0,
        StatusCode::FORBIDDEN
    );
    for port in 1..=10 {
        assert_eq!(
            begin(&format!("198.51.100.7:{port}")).await.0,
            StatusCode::CREATED
        );
    }
    assert_eq!(
        begin("198.51.100.7:11").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(begin("198.51.100.8:1").await.0, StatusCode::CREATED);
    let mut tries = 0;
    while claim(&helper, tenant, &json!(wrong)).await.0 == StatusCode::NOT_FOUND {
        tries += 1;
        assert!(tries < 30, "an operator can guess without end");
    }

    let events: Vec<(String, String)> = sqlx::query_as("SELECT action, coalesce(details->>'reason', '') FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'quick.%' ORDER BY sequence")
        .bind(tenant).fetch_all(&mut *admin).await.unwrap();
    let ends: Vec<_> = events
        .iter()
        .filter(|(action, _)| action == "quick.end")
        .map(|(_, reason)| reason.as_str())
        .collect();
    assert_eq!(events.len() - ends.len(), 4);
    assert_eq!(ends.len(), 3);
    assert!(
        ["closed", "gone", "expired"]
            .iter()
            .all(|reason| ends.contains(reason)),
        "{ends:?}"
    );
}
