//! The script library through the panel API.

use axum::{Router, http::StatusCode};
use midas_server::database::driver as sqlx;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::administration::{Client, call};

pub async fn verify(
    app: &Router,
    admin: &mut PgConnection,
    tenant: Uuid,
    manager: &Client,
    outsider: &Client,
) {
    let base = format!("/api/tenants/{tenant}/scripts");
    let version = |body: &str| {
        json!({
            "language": "powershell51",
            "body": body,
            "parameters": [
                { "name": "Days", "label": "Napok", "default": "7" },
                { "name": "ApiKey", "secret": true, "required": true },
            ],
            "timeout_seconds": 120,
        })
    };
    let new = |name: &str| json!({ "name": name, "version": version("Get-Item $env:TEMP") });
    let send = async |method: &str, path: &str, client: &Client, body: Option<Value>| {
        let (status, value, _) = call(app, method, path, Some(client), body, &[]).await;
        (status, value)
    };
    assert_eq!(
        send("POST", &base, outsider, Some(new("Takarítás")))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send("GET", &base, outsider, None).await.0,
        StatusCode::NOT_FOUND
    );
    let mut stored_secret = new("Titok");
    stored_secret["version"]["parameters"][1]["default"] = json!("hunter2");
    for invalid in [
        json!({ "name": " ", "version": version("x") }),
        stored_secret,
    ] {
        assert_eq!(
            send("POST", &base, manager, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let (status, created) = send("POST", &base, manager, Some(new("Takarítás"))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(
        (created["version"].as_i64(), created["archived"].as_bool()),
        (Some(1), Some(false))
    );
    assert_eq!(
        send("POST", &base, manager, Some(new("takarítás"))).await.0,
        StatusCode::CONFLICT,
        "names are unique whatever their case"
    );
    let path = format!("{base}/{}", created["id"].as_str().unwrap());
    // The largest script fits, also when every character needs escaping; one byte more does not.
    for (size, expected) in [
        (65_536, StatusCode::CREATED),
        (65_537, StatusCode::BAD_REQUEST),
    ] {
        let mut large = new("Nagy");
        large["version"]["body"] = json!("\"".repeat(size));
        assert_eq!(send("POST", &base, manager, Some(large)).await.0, expected);
    }

    let next = |base: i32| json!({ "base": base, "version": version("Get-Item C:\\Windows") });
    let versions = format!("{path}/versions");
    let (status, second) = send("POST", &versions, manager, Some(next(1))).await;
    assert_eq!(
        (status, second["version"].as_i64()),
        (StatusCode::CREATED, Some(2)),
        "{second}"
    );
    assert_eq!(
        send("POST", &versions, manager, Some(next(1))).await.0,
        StatusCode::CONFLICT,
        "an edit of an older version does not overwrite the newer one"
    );
    // The first version is still what it was.
    let (_, first) = send("GET", &format!("{versions}/1"), manager, None).await;
    assert_eq!(first["body"], "Get-Item $env:TEMP");
    assert_eq!(first["parameters"][1]["name"], "ApiKey");
    assert_eq!(
        send("GET", &format!("{versions}/9"), manager, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send("GET", &path, outsider, None).await.0,
        StatusCode::NOT_FOUND
    );
    for right in ["UPDATE", "DELETE"] {
        let allowed: bool = sqlx::query_scalar(
            "SELECT has_table_privilege('midas_runtime', 'midas.script_versions', $1)",
        )
        .bind(right)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
        assert!(!allowed, "the server may not {right} a saved version");
    }

    let archive = json!({ "name": "Takarítás", "archived": true });
    let (status, archived) = send("PUT", &path, manager, Some(archive)).await;
    assert_eq!(
        (status, archived["archived"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    assert_eq!(
        send("POST", &versions, manager, Some(next(2))).await.0,
        StatusCode::CONFLICT
    );
    // Its name is free again.
    assert_eq!(
        send("POST", &base, manager, Some(new("Takarítás"))).await.0,
        StatusCode::CREATED
    );
    let (_, listed) = send("GET", &base, manager, None).await;
    // The run tests have left scripts of their own.
    let listed: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|script| !script["name"].as_str().unwrap().starts_with("Futás"))
        .collect();
    assert_eq!(listed.len(), 3);

    let events: Vec<(String, String)> = sqlx::query_as("SELECT action, details::text FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'script.%' AND details->>'name' NOT LIKE 'Futás%' ORDER BY sequence")
        .bind(tenant).fetch_all(&mut *admin).await.unwrap();
    let actions: Vec<_> = events.iter().map(|(action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "script.create",
            "script.create",
            "script.version_add",
            "script.archive",
            "script.create"
        ]
    );
    assert!(events[0].1.contains("sha256"));
    assert!(
        events
            .iter()
            .all(|(_, details)| !details.contains("Get-Item"))
    );
}
