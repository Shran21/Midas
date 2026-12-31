//! Reports of two customers: each holds its own devices only, and what a schedule sends goes out
//! once, whatever happens to the server meanwhile.

use std::sync::Arc;

use axum::{body::Body, extract::ConnectInfo, http::Request, http::StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use http_body_util::BodyExt;
use midas_server::{
    alerts::{Mailer, SmtpSecurity, SmtpSettings},
    audit::Actor,
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::{Authorizer, BuiltinRole, Scope},
    database::{Database, driver as sqlx},
    enrollment::{Authority, Enrollment},
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tower::ServiceExt;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    administration::{Client, ORIGIN, call, enroll, passkey},
    enrollment::{authority, mail_sink},
};

fn mailer(port: u16) -> Mailer {
    Mailer::smtp(&SmtpSettings {
        host: "127.0.0.1".into(),
        port,
        security: SmtpSecurity::None,
        credentials: None,
        from: "midas@example.com".into(),
    })
    .unwrap()
}

fn text(pdf: &[u8]) -> String {
    let document = lopdf::Document::load_mem(pdf).unwrap();
    let pages: Vec<u32> = document.get_pages().keys().copied().collect();
    document.extract_text(&pages).unwrap()
}

/// The file in a message as the mail server got it.
fn attached(message: &str) -> Vec<u8> {
    let (_, part) = message.split_once("application/pdf").unwrap();
    let (_, body) = part.split_once("\n\n").unwrap();
    let body: String = body
        .split("\n--")
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    STANDARD.decode(body).unwrap()
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let [one, two] = [Uuid::new_v4(), Uuid::new_v4()];
    for (tenant, name, device) in [
        (one, "Első Kft.", "ELSO-GEP"),
        (two, "Második Zrt.", "MASIK-GEP"),
    ] {
        sqlx::query("INSERT INTO midas.tenants (id, name) VALUES ($1, $2)")
            .bind(tenant)
            .bind(name)
            .execute(&mut *admin)
            .await
            .unwrap();
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO midas.devices (tenant_id, id, name, kind, platform) VALUES ($1, $2, $3, 'server', 'windows')")
            .bind(tenant).bind(id).bind(device).execute(&mut *admin).await.unwrap();
        sqlx::query("INSERT INTO midas.device_connectivity (tenant_id, device_id, at, online) SELECT $1, $2, date_trunc('month', clock_timestamp()) - make_interval(days => d), d <> 10 FROM unnest(ARRAY[20, 10, 9]) AS d")
            .bind(tenant).bind(id).execute(&mut *admin).await.unwrap();
        sqlx::query("INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary, opened_at, resolved_at) VALUES ($1, gen_random_uuid(), $2, 'device.offline', 'critical', 'x', date_trunc('month', clock_timestamp()) - interval '10 days', clock_timestamp())")
            .bind(tenant).bind(id).execute(&mut *admin).await.unwrap();
    }
    let (ca, _, key) = authority("Report agent CA");
    let enrollment = Arc::new(Enrollment::new(
        database,
        Authority::from_pem(&ca.pem(), &key).unwrap(),
    ));
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).unwrap();
    let mut config = AuthConfig::new(Url::parse(ORIGIN).unwrap(), Zeroizing::new(secret));
    config.account_attempts = 300;
    config.source_attempts = 1000;
    let web = Arc::new(
        WebAuth::new(database, config, SessionConfig::default(), 4)
            .await
            .unwrap()
            .with_enrollment(enrollment.clone()),
    );
    let app = router(web.clone());
    let policy = Authorizer::new(database);
    let mut clients = Vec::new();
    for (login, tenant) in [("report-one", one), ("report-two", two)] {
        let (operator, mut own) = enroll(&web, login, login).await;
        policy
            .set_membership(tenant, operator, true, Actor::SYSTEM)
            .await
            .unwrap();
        policy
            .assign_role(
                tenant,
                operator,
                BuiltinRole::Administrator.id(),
                Scope::Tenant,
                Actor::SYSTEM,
            )
            .await
            .unwrap();
        clients.push(passkey(&app, login, &mut own).await);
    }
    let (first, days): (String, i32) = sqlx::query_as("SELECT m::date::text, (date_trunc('month', clock_timestamp())::date - m::date) FROM (SELECT date_trunc('month', clock_timestamp()) - interval '1 month' AS m) x")
        .fetch_one(&mut *admin).await.unwrap();
    let asked = |format: &str| json!({"from": first, "days": days, "zone": "Europe/Budapest", "language": "hu", "format": format});
    let make = async |client: &Client, tenant: Uuid, body: Value| {
        let request = Request::post(format!("/api/tenants/{tenant}/reports"))
            .extension(ConnectInfo(
                "198.51.100.93:40000"
                    .parse::<std::net::SocketAddr>()
                    .unwrap(),
            ))
            .header("origin", ORIGIN)
            .header("cookie", client.cookie())
            .header("x-csrf-token", client.csrf())
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let answer = app.clone().oneshot(request).await.unwrap();
        let status = answer.status();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    };
    let (status, pdf) = make(&clients[0], one, asked("pdf")).await;
    assert_eq!(status, StatusCode::OK);
    let own = text(&pdf);
    assert!(
        own.contains("Első Kft.") && own.contains("ELSO-GEP"),
        "{own}"
    );
    assert!(!own.contains("MASIK") && !own.contains("Második"));
    // In the zone the figures above were written in.
    let zone: String = sqlx::query_scalar("SELECT current_setting('TimeZone')")
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    let mut plain = asked("csv");
    plain["zone"] = json!(zone);
    let (_, csv) = make(&clients[1], two, plain).await;
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.contains("MASIK-GEP;server;") && !csv.contains("ELSO"));
    assert_eq!(csv.lines().count(), 2);
    // Ten days reachable, one not, nine again: the time before the first contact does not count.
    assert!(csv.contains(";95,00;1;1;0;0"), "{csv}");
    for client in &clients {
        let foreign = if std::ptr::eq(client, &clients[0]) {
            two
        } else {
            one
        };
        assert_eq!(
            make(client, foreign, asked("pdf")).await.0,
            StatusCode::NOT_FOUND
        );
    }
    for (name, value) in [
        ("days", json!(93)),
        ("days", json!(0)),
        ("zone", json!("Mars/Base")),
        ("language", json!("de")),
        ("from", json!("2999-01-01")),
        ("from", json!("'; DROP TABLE x")),
    ] {
        let mut wrong = asked("pdf");
        wrong[name] = value;
        let status = make(&clients[0], one, wrong).await.0;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
    }

    let place = format!("/api/tenants/{one}/report-schedules");
    let api = async |client: &Client, method: &str, path: &str, body: Option<Value>| {
        let (status, answer, _) = call(&app, method, path, Some(client), body, &[]).await;
        (status, answer)
    };
    let new = |recipients: Value| json!({"every": "month", "zone": "Europe/Budapest", "language": "hu", "recipients": recipients});
    for wrong in [
        json!([]),
        json!(["not an address"]),
        json!(vec!["a@b.example"; 0]),
    ] {
        let (status, _) = api(&clients[0], "POST", &place, Some(new(wrong))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let people = json!(["b@one.example", "a@one.example", "A@one.example"]);
    assert_eq!(
        api(&clients[1], "POST", &place, Some(new(people.clone())))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, added) = api(&clients[0], "POST", &place, Some(new(people))).await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let schedule = added["id"].as_str().unwrap().to_owned();
    // It starts with the running month, in the morning after its end.
    let right: bool = sqlx::query_scalar("SELECT next_at AT TIME ZONE zone = date_trunc('month', clock_timestamp() AT TIME ZONE zone) + interval '1 month 6 hours' FROM midas.report_schedules WHERE id = $1::uuid")
        .bind(&schedule).fetch_one(&mut *admin).await.unwrap();
    assert!(right);

    let (port, inbox) = mail_sink().await;
    let working = mailer(port);
    assert_eq!(enrollment.deliver_reports(&working).await.unwrap(), 0);
    let over = async |admin: &mut PgConnection| {
        sqlx::query("UPDATE midas.report_schedules SET next_at = (date_trunc('month', clock_timestamp() AT TIME ZONE zone) + interval '6 hours') AT TIME ZONE zone - CASE WHEN clock_timestamp() AT TIME ZONE zone < date_trunc('month', clock_timestamp() AT TIME ZONE zone) + interval '6 hours' THEN interval '6 hours' ELSE interval '0' END WHERE id = $1::uuid")
            .bind(&schedule).execute(admin).await.unwrap();
    };
    over(&mut *admin).await;
    // The mail server is away at first.
    let away = mailer(1);
    assert_eq!(enrollment.deliver_reports(&away).await.unwrap(), 0);
    let (_, listed) = api(&clients[0], "GET", &place, None).await;
    assert_eq!(
        listed["schedules"][0]["recipients"],
        json!(["a@one.example", "b@one.example"])
    );
    let waiting = listed["deliveries"].as_array().unwrap();
    assert_eq!(waiting.len(), 2);
    assert!(waiting.iter().all(|one| one["status"] == "pending"
        && one["period_from"] == first.as_str()
        && one["days"] == days));
    assert_eq!(
        enrollment.deliver_reports(&working).await.unwrap(),
        0,
        "not at once"
    );
    sqlx::query("UPDATE midas.report_deliveries SET next_attempt_at = clock_timestamp()")
        .execute(&mut *admin)
        .await
        .unwrap();
    assert_eq!(enrollment.deliver_reports(&working).await.unwrap(), 2);
    // The same end of the month once more, as after a restore: nobody gets it twice.
    over(&mut *admin).await;
    assert_eq!(enrollment.deliver_reports(&working).await.unwrap(), 0);
    {
        let inbox = inbox.lock().unwrap();
        assert_eq!(inbox.len(), 2);
        let files: Vec<Vec<u8>> = inbox.iter().map(|message| attached(message)).collect();
        assert!(files[0] == files[1], "everybody gets the same file");
        let sent = text(&files[0]);
        assert!(sent.contains("ELSO-GEP") && !sent.contains("MASIK"));
    }
    // What was sent long ago goes with the closed history.
    sqlx::query("UPDATE midas.report_deliveries SET created_at = clock_timestamp() - interval '400 days' WHERE recipient = 'a@one.example'")
        .execute(&mut *admin).await.unwrap();
    enrollment.retain().await.unwrap();
    let left: Vec<String> =
        sqlx::query_scalar("SELECT recipient FROM midas.report_deliveries WHERE tenant_id = $1")
            .bind(one)
            .fetch_all(&mut *admin)
            .await
            .unwrap();
    assert_eq!(left, ["b@one.example"]);
    // Removing it also stops what still waits.
    sqlx::query("UPDATE midas.report_deliveries SET status = 'pending', next_attempt_at = clock_timestamp()")
        .execute(&mut *admin).await.unwrap();
    let path = format!("{place}/{schedule}");
    assert_eq!(
        api(&clients[1], "DELETE", &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api(&clients[0], "DELETE", &path, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(enrollment.deliver_reports(&working).await.unwrap(), 0);
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'report.%' ORDER BY sequence")
        .bind(one).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(
        actions,
        [
            "report.make",
            "report.schedule_add",
            "report.send",
            "report.send",
            "report.schedule_remove"
        ]
    );
}
