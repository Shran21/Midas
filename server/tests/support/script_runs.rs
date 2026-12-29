//! A library script from the panel API through the real agent connection to a stand-in runner.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::http::StatusCode;
use midas_agent_core::script::{Event, Exit, Host, Job, Runner};
use midas_protocol::script::{Ending, Refusal};
use midas_server::database::driver as sqlx;
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::{administration::call, remote_sessions::Context};

/// Echoes a script's text and values; the text `wait` runs until it is stopped.
#[derive(Default)]
pub struct Echo {
    ran: Mutex<Vec<String>>,
}

impl Runner for Echo {
    fn identity(&self) -> String {
        "TRIAL\\service".into()
    }
    fn run(
        &self,
        job: &Job,
        stop: &AtomicBool,
        event: &(dyn Fn(Event<'_>) + Sync),
    ) -> Result<Exit, Refusal> {
        if job.body == "missing" {
            return Err(Refusal::Interpreter);
        }
        self.ran.lock().unwrap().push(job.body.clone());
        event(Event::Started);
        for (name, value) in &job.parameters {
            event(Event::Output {
                error: false,
                data: format!("{name}={value};").as_bytes(),
            });
        }
        event(Event::Output {
            error: true,
            data: b"warned",
        });
        if job.body == "wait" {
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Ok(Exit {
                ending: Ending::Cancelled,
                code: None,
            });
        }
        Ok(Exit {
            ending: Ending::Exited,
            code: Some(4),
        })
    }
}

impl Echo {
    pub fn host(self: &Arc<Self>, ctx: &Context<'_>) -> Host {
        Host {
            runner: self.clone(),
            tenant: ctx.tenant,
            device: ctx.device,
        }
    }
}

pub async fn verify(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let library = format!("/api/tenants/{}/scripts", ctx.tenant);
    let device = format!("/api/tenants/{}/devices/{}", ctx.tenant, ctx.device);
    let runs = format!("{device}/script-runs");
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let mut scripts = Vec::new();
    for body in ["echo", "wait", "missing"] {
        let new = json!({
            "name": format!("Futás {body}"),
            "version": {
                "language": "powershell51",
                "body": body,
                "parameters": [
                    { "name": "Path", "required": true },
                    { "name": "Days", "default": "7" },
                    { "name": "Token", "secret": true },
                ],
                "timeout_seconds": 60,
            },
        });
        let (status, created) = send("POST", &library, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        scripts.push(created["id"].as_str().unwrap().to_owned());
    }
    let (_, offered) = send("GET", &format!("{device}/scripts"), None).await;
    assert!(
        offered
            .as_array()
            .unwrap()
            .iter()
            .any(|script| script["name"] == "Futás echo"
                && script["parameters"][0]["name"] == "Path"),
        "{offered}"
    );
    let request = |script: usize| {
        json!({
            "script": scripts[script],
            "version": 1,
            "parameters": { "Path": "C:\\Temp ő", "Token": "hunter2" },
        })
    };
    let finished = async |run: &Value| {
        let path = format!("{runs}/{}", run["id"].as_str().unwrap());
        for _ in 0..400 {
            let (status, view) = send("GET", &path, None).await;
            assert_eq!(status, StatusCode::OK, "{view}");
            if !["pending", "running"].contains(&view["status"].as_str().unwrap()) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the run never ended");
    };

    for (change, expected) in [
        (json!({ "Path": "" }), StatusCode::BAD_REQUEST),
        (
            json!({ "Path": "x", "Other": "y" }),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let mut invalid = request(0);
        invalid["parameters"] = change;
        assert_eq!(send("POST", &runs, Some(invalid)).await.0, expected);
    }
    let mut unknown = request(0);
    unknown["version"] = json!(9);
    assert_eq!(
        send("POST", &runs, Some(unknown)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(ctx.app, "POST", &runs, None, Some(request(0)), &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    let (status, run) = send("POST", &runs, Some(request(0))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{run}");
    let ended = finished(&run).await;
    assert_eq!(
        (
            ended["status"].as_str(),
            ended["exit_code"].as_i64(),
            ended["identity"].as_str()
        ),
        (Some("exited"), Some(4), Some("TRIAL\\service"))
    );
    assert_eq!(ended["output"], "Path=C:\\Temp ő;Days=7;Token=hunter2;");
    assert_eq!(ended["errors"], "warned");
    assert_eq!(ended["parameters"][0]["value"], "C:\\Temp ő");
    assert!(ended["parameters"][2].get("value").is_none(), "{ended}");

    let refused = finished(&send("POST", &runs, Some(request(2))).await.1).await;
    assert_eq!(
        (refused["status"].as_str(), refused["reason"].as_str()),
        (Some("refused"), Some("interpreter"))
    );

    // One run at a time on a device; a second is refused, and the first ends on request.
    let (_, waiting) = send("POST", &runs, Some(request(1))).await;
    assert_eq!(
        send("POST", &runs, Some(request(0))).await.0,
        StatusCode::CONFLICT
    );
    let path = format!("{runs}/{}", waiting["id"].as_str().unwrap());
    for _ in 0..200 {
        if send("GET", &path, None).await.1["status"] == "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(send("DELETE", &path, None).await.0, StatusCode::ACCEPTED);
    assert_eq!(finished(&waiting).await["status"], "cancelled");
    assert_eq!(send("DELETE", &path, None).await.0, StatusCode::CONFLICT);

    // Without the right nothing starts, and nothing can be read either.
    let before = echo.ran.lock().unwrap().len();
    sqlx::query("INSERT INTO midas.permission_overrides (tenant_id, id, operator_id, permission, effect) SELECT tenant_id, gen_random_uuid(), operator_id, 'script.execute', 'deny' FROM midas.script_runs WHERE tenant_id = $1 LIMIT 1")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    assert_eq!(
        send("POST", &runs, Some(request(0))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(send("GET", &runs, None).await.0, StatusCode::NOT_FOUND);
    sqlx::query("DELETE FROM midas.permission_overrides WHERE tenant_id = $1 AND permission = 'script.execute'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    assert_eq!(echo.ran.lock().unwrap().len(), before);
    let (_, listed) = send("GET", &runs, None).await;
    assert_eq!(listed.as_array().unwrap().len(), 3);

    let audit: Vec<(String, String, String)> = sqlx::query_as("SELECT action, outcome, details::text FROM midas.tenant_audit WHERE tenant_id = $1 AND device_id = $2 AND action LIKE 'script.run%' ORDER BY sequence")
        .bind(ctx.tenant).bind(ctx.device).fetch_all(&mut *admin).await.unwrap();
    assert!(
        audit
            .iter()
            .all(|(_, _, details)| !details.contains("hunter2") && !details.contains("warned")),
        "neither secrets nor output"
    );
    let granted: Vec<&String> = audit
        .iter()
        .filter(|(action, ..)| action == "script.run_granted")
        .map(|(_, _, details)| details)
        .collect();
    assert_eq!(granted.len(), 3);
    assert!(granted.iter().all(|details| {
        let details: Value = serde_json::from_str(details).unwrap();
        details["identity"] == "TRIAL\\service"
            && details["parameters"]["Path"] == "C:\\Temp ő"
            && details["parameters"]["Token"] == "(secret)"
            && details["sha256"].as_str().unwrap().len() == 64
    }));
    let ends: Vec<Value> = audit
        .iter()
        .filter(|(action, ..)| action == "script.run_end")
        .map(|(_, _, details)| serde_json::from_str::<Value>(details).unwrap()["result"].clone())
        .collect();
    assert_eq!(ends, ["exited", "refused", "cancelled"]);
}

/// A run in progress when the agent goes away counts as lost.
pub async fn start_endless(ctx: &Context<'_>) -> String {
    let device = format!("/api/tenants/{}/devices/{}", ctx.tenant, ctx.device);
    let (_, offered, _) = call(
        ctx.app,
        "GET",
        &format!("{device}/scripts"),
        Some(ctx.manager),
        None,
        &[],
    )
    .await;
    let script = offered
        .as_array()
        .unwrap()
        .iter()
        .find(|script| script["name"] == "Futás wait")
        .unwrap()["id"]
        .clone();
    let runs = format!("{device}/script-runs");
    let request = json!({ "script": script, "version": 1, "parameters": { "Path": "x" } });
    let (status, run, _) = call(
        ctx.app,
        "POST",
        &runs,
        Some(ctx.manager),
        Some(request),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{run}");
    format!("{runs}/{}", run["id"].as_str().unwrap())
}

pub async fn lost(ctx: &Context<'_>, path: &str) {
    for _ in 0..200 {
        let (_, view, _) = call(ctx.app, "GET", path, Some(ctx.manager), None, &[]).await;
        if view["status"] == "lost" {
            assert_eq!(view["reason"], "connection");
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the run of a vanished agent stayed open");
}
