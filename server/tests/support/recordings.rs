//! A recorded session from the request to the film's end: the customer's rule, the way from the
//! device's folder through the real agent, who may watch and who may delete.

use std::{path::Path, sync::Arc, time::Duration};

use axum::{body::Body, extract::ConnectInfo, http::Request, http::StatusCode};
use http_body_util::BodyExt;
use midas_agent_core::{media::recording::Out, recordings::Writer};
use midas_server::{database::driver as sqlx, recordings::Store};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tower::ServiceExt;
use uuid::Uuid;

use super::{
    administration::{Client, ORIGIN, call},
    remote_sessions::Context,
    remote_transport::Broker,
};

async fn film(ctx: &Context<'_>, client: &Client, path: &str) -> (StatusCode, Vec<u8>) {
    let request = Request::post(path)
        .extension(ConnectInfo(
            "198.51.100.93:40000"
                .parse::<std::net::SocketAddr>()
                .unwrap(),
        ))
        .header("origin", ORIGIN)
        .header("cookie", client.cookie())
        .header("x-csrf-token", client.csrf())
        .body(Body::empty())
        .unwrap();
    let answer = ctx.app.clone().oneshot(request).await.unwrap();
    let status = answer.status();
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

fn keep(root: &Path, id: Uuid, films: &[&[u8]]) {
    let mut writer = Writer::create(root, id).unwrap();
    for (index, film) in films.iter().enumerate() {
        let begin = Out::Begin {
            after: Duration::from_secs(60 * index as u64),
            width: 1280,
            height: 720,
        };
        writer.write(begin).unwrap();
        writer.write(Out::Data(film.to_vec())).unwrap();
        let length = Duration::from_secs(30);
        writer.write(Out::End { length }).unwrap();
    }
    writer.finish().unwrap();
}

async fn until<T>(what: &str, mut found: impl AsyncFnMut() -> Option<T>) -> T {
    for _ in 0..300 {
        if let Some(found) = found().await {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("waited in vain: {what}");
}

pub async fn verify(
    ctx: &Context<'_>,
    admin: &mut PgConnection,
    view: &Value,
    broker: &Arc<Broker>,
    waiting: &Path,
) {
    let tenant = ctx.tenant;
    let base = format!("/api/tenants/{tenant}/devices/{}", ctx.device);
    let requests = format!("{base}/remote-requests");
    let list = format!("/api/tenants/{tenant}/recordings");
    let ask = json!({
        "mode": "normal",
        "uac": false,
        "session": view["sessions"][0]["selection"].clone(),
        "transfer": {"recording": true},
    });
    let start = async || {
        call(
            ctx.app,
            "POST",
            &requests,
            Some(ctx.manager),
            Some(ask.clone()),
            &[],
        )
        .await
    };
    let offered = async || {
        let (_, device, _) = call(ctx.app, "GET", &base, Some(ctx.manager), None, &[]).await;
        device["recording"].as_bool().unwrap()
    };
    // Neither without a place for recordings nor without the customer's rule.
    assert_eq!(start().await.0, StatusCode::BAD_REQUEST);
    let folder = std::env::temp_dir().join(format!("midas-kept-{}", Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    ctx.enrollment
        .set_recordings(Store::open(folder.clone(), &[9; 32], 1 << 30).unwrap());
    assert_eq!(start().await.0, StatusCode::BAD_REQUEST);
    assert!(!offered().await);
    sqlx::query("INSERT INTO midas.policy_values (tenant_id, level, scope_id, key, value, updated_by) SELECT $1, 'tenant', $1, 'recording.days', 30, operator_id FROM midas.tenant_memberships WHERE tenant_id = $1 LIMIT 1")
        .bind(tenant).execute(&mut *admin).await.unwrap();
    assert!(offered().await);

    broker.occupied(true);
    let (status, request, _) = start().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{request}");
    let id: Uuid = request["id"].as_str().unwrap().parse().unwrap();
    let own = format!("{requests}/{id}");
    until("the session starts", async || {
        let (_, now, _) = call(ctx.app, "GET", &own, Some(ctx.manager), None, &[]).await;
        assert!(
            now["state"] == "waiting" || now["state"] == "active",
            "{now}"
        );
        (now["state"] == "active").then_some(())
    })
    .await;
    assert!(broker.last_rights().transfer.recording);
    let (_, listed, _) = call(ctx.app, "GET", &list, Some(ctx.manager), None, &[]).await;
    assert_eq!(listed[0]["id"], id.to_string());
    assert!(listed[0]["kept_at"].is_null(), "still on the device");
    broker.end_locally();
    broker.occupied(false);

    // What the device kept arrives; what the server never allowed is let go of.
    let long: Vec<u8> = (0..100_000u32).map(|at| (at % 253) as u8).collect();
    let exact = vec![7u8; 32 * 1024];
    keep(waiting, Uuid::new_v4(), &[b"nobody asked for this"]);
    keep(waiting, id, &[&long, b"", &exact]);
    let kept = until("the recording arrives", async || {
        let (_, listed, _) = call(ctx.app, "GET", &list, Some(ctx.manager), None, &[]).await;
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
        (!listed[0]["kept_at"].is_null()).then(|| listed[0].clone())
    })
    .await;
    assert_eq!(kept["complete"], true);
    assert_eq!(kept["parts"].as_array().unwrap().len(), 3);
    assert_eq!(kept["parts"][2]["after_ms"], 120_000);
    until("the device lets go", async || {
        std::fs::read_dir(waiting)
            .unwrap()
            .next()
            .is_none()
            .then_some(())
    })
    .await;

    let part = |number| format!("{list}/{id}/parts/{number}");
    let (status, bytes) = film(ctx, ctx.manager, &part(0)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes == long);
    assert!(film(ctx, ctx.manager, &part(2)).await.1 == exact);
    assert_eq!(
        film(ctx, ctx.manager, &part(3)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        film(ctx, ctx.outsider, &part(0)).await.0,
        StatusCode::NOT_FOUND
    );
    let sealed = std::fs::read(
        folder
            .join(tenant.to_string())
            .join(id.to_string())
            .join("000.sealed"),
    )
    .unwrap();
    assert!(!sealed.windows(64).any(|some| some == &long[..64]));
    let views: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.tenant_audit WHERE tenant_id = $1 AND action = 'recording.view' AND actor_operator_id IS NOT NULL")
        .bind(tenant).fetch_one(&mut *admin).await.unwrap();
    assert_eq!(views, 2, "every view leaves a trace");

    // An older one goes with its time; a shorter rule counts for it at once.
    let old = Uuid::new_v4();
    sqlx::query("INSERT INTO midas.recordings (tenant_id, id, device_id, started_at, keep_days, kept_at) VALUES ($1, $2, $3, clock_timestamp() - interval '20 days', 30, clock_timestamp())")
        .bind(tenant).bind(old).bind(ctx.device).execute(&mut *admin).await.unwrap();
    let place = folder.join(tenant.to_string()).join(old.to_string());
    std::fs::create_dir(&place).unwrap();
    ctx.enrollment.retain().await.unwrap();
    assert!(place.exists());
    for (days, there) in [(0, true), (10, false)] {
        sqlx::query("UPDATE midas.policy_values SET value = $2 WHERE tenant_id = $1 AND key = 'recording.days'")
            .bind(tenant).bind(i64::from(days)).execute(&mut *admin).await.unwrap();
        ctx.enrollment.retain().await.unwrap();
        assert_eq!(place.exists(), there, "a rule of {days} days");
    }

    let gone = format!("{list}/{id}");
    for (client, expected) in [
        (ctx.outsider, StatusCode::NOT_FOUND),
        (ctx.manager, StatusCode::NO_CONTENT),
        (ctx.manager, StatusCode::NOT_FOUND),
    ] {
        let answer = call(ctx.app, "DELETE", &gone, Some(client), None, &[]).await;
        assert_eq!(answer.0, expected);
    }
    assert!(
        !folder
            .join(tenant.to_string())
            .join(id.to_string())
            .exists()
    );
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'recording.%' ORDER BY sequence")
        .bind(tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(
        actions,
        [
            "recording.start",
            "recording.kept",
            "recording.view",
            "recording.view",
            "recording.expire",
            "recording.delete"
        ]
    );
    sqlx::query("DELETE FROM midas.policy_values WHERE tenant_id = $1 AND key = 'recording.days'")
        .bind(tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::remove_dir_all(waiting).unwrap();
}
