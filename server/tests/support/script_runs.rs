//! A library script from the panel API through the real agent connection to a stand-in runner.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::http::StatusCode;
use midas_agent_core::script::{Event, Exit, Host, Job, Runner, journal::Journal};
use midas_protocol::script::{Ending, Refusal};
use midas_server::database::driver as sqlx;
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::{administration::call, remote_sessions::Context};

/// Echoes a script's text and values; the text `wait` runs until it is stopped.
pub struct Echo {
    ran: Mutex<Vec<String>>,
    journal: Arc<Journal>,
}

impl Default for Echo {
    fn default() -> Self {
        let directory = std::env::temp_dir().join(format!("midas-runs-{}", uuid::Uuid::new_v4()));
        Self {
            ran: Mutex::default(),
            journal: Arc::new(Journal::open(directory).unwrap()),
        }
    }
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
            journal: self.journal.clone(),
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

struct Connected {
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

/// The device's agent on a fresh connection, with the record it kept.
fn connect(ctx: &Context<'_>, echo: &Arc<Echo>) -> Connected {
    use midas_agent_core::connection::{Settings, Status, run};
    let mut settings = Settings::new("127.0.0.1".into(), ctx.port, ctx.tls.clone(), "windows");
    settings.scripts = Some(echo.host(ctx));
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let (status, _) = tokio::sync::watch::channel(Status::Stopped);
    let task = tokio::spawn(async move {
        run(settings, status, stopped).await;
    });
    Connected { stop, task }
}

impl Connected {
    async fn cut(self) {
        self.stop.send_replace(true);
        self.task.await.unwrap();
    }
}

/// Scheduled runs over interrupted connections: each starts at most once, and its end is known
/// after the device returns. `endless` was cut off with the former connection.
pub async fn scheduled(
    ctx: &Context<'_>,
    admin: &mut PgConnection,
    echo: &Arc<Echo>,
    endless: &str,
) {
    let jobs = format!("/api/tenants/{}/script-jobs", ctx.tenant);
    let device = format!("/api/tenants/{}/devices/{}", ctx.tenant, ctx.device);
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let tick = async || ctx.enrollment.script_tick().await.unwrap();
    let ran = || echo.ran.lock().unwrap().len();
    let script = async |name: &str| {
        let (_, offered) = send("GET", &format!("{device}/scripts"), None).await;
        let offered = offered.as_array().unwrap().clone();
        offered.iter().find(|s| s["name"] == name).unwrap()["id"].clone()
    };
    let (echoing, waiting) = (script("Futás echo").await, script("Futás wait").await);
    let job = |script: &Value| {
        json!({
            "script": script, "version": 1, "parameters": { "Path": "x" },
            "devices": [ctx.device], "every": "once", "zone": "Europe/Budapest",
            "window_seconds": 3600,
        })
    };
    // The one run of a job on this device.
    let run_of = async |job: &Value| {
        let (_, runs) = send("GET", &format!("{device}/script-runs"), None).await;
        let mut runs = runs.as_array().unwrap().clone();
        runs.retain(|run| run["job_id"] == job["id"]);
        assert_eq!(runs.len(), 1, "{runs:?}");
        runs.remove(0)
    };
    let until = async |path: &str, status: &str| {
        for _ in 0..200 {
            let view = send("GET", path, None).await.1;
            if view["status"] == status {
                return view;
            }
            tick().await;
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let view = send("GET", path, None).await.1;
        panic!("never became {status}: {view}");
    };
    let path = |run: &Value| format!("{device}/script-runs/{}", run["id"].as_str().unwrap());

    for (field, value) in [
        ("zone", json!("Mars/Olympus")),
        ("window_seconds", json!(10)),
        ("devices", json!([])),
        ("starts_at", json!(1)),
        ("parameters", json!({ "Path": "x", "Token": "hunter2" })),
    ] {
        let mut invalid = job(&echoing);
        invalid[field] = value;
        assert_eq!(
            send("POST", &jobs, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
    let mut foreign = job(&echoing);
    foreign["devices"] = json!([ctx.device, uuid::Uuid::new_v4()]);
    assert_eq!(
        send("POST", &jobs, Some(foreign)).await.0,
        StatusCode::NOT_FOUND
    );

    maintenance(ctx, admin, &job(&echoing), &tick).await;

    // The device is away: the run waits, once, however often the scheduler looks.
    let before = ran();
    let (status, first) = send("POST", &jobs, Some(job(&echoing))).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    tick().await;
    tick().await;
    let run = run_of(&first).await;
    assert_eq!(
        (&run["status"], &run["reason"]),
        (&json!("waiting"), &json!("offline"))
    );
    let (_, second) = send("POST", &jobs, Some(job(&echoing))).await;
    let (_, third) = send("POST", &jobs, Some(job(&echoing))).await;
    tick().await;
    let taken = path(&run_of(&second).await);
    assert_eq!(send("DELETE", &taken, None).await.0, StatusCode::ACCEPTED);
    assert_eq!(send("GET", &taken, None).await.1["status"], "cancelled");
    sqlx::query("UPDATE midas.script_runs SET due_at = due_at - interval '2 hours', expires_at = expires_at - interval '2 hours' WHERE tenant_id = $1 AND status = 'waiting' AND id = $2::uuid")
        .bind(ctx.tenant).bind(run_of(&third).await["id"].as_str().unwrap()).execute(&mut *admin).await.unwrap();
    until(&path(&run_of(&third).await), "expired").await;

    // The device returns: the script it was cut off from is accounted for, the waiting one runs.
    let agent = connect(ctx, echo);
    let cut = until(endless, "cancelled").await;
    assert_eq!(cut["reason"], "connection");
    let done = until(&path(&run), "exited").await;
    assert_eq!(
        (done["exit_code"].as_i64(), done["output"].as_str()),
        (Some(4), Some("Path=x;Days=7;"))
    );
    assert_eq!(ran(), before + 1);

    // The server forgot that it ran and delivers it again: the agent answers with its record.
    sqlx::query("UPDATE midas.script_runs SET status = 'waiting', exit_code = NULL, started_at = NULL WHERE tenant_id = $1 AND id = $2::uuid")
        .bind(ctx.tenant).bind(run["id"].as_str().unwrap()).execute(&mut *admin).await.unwrap();
    let again = until(&path(&run), "exited").await;
    assert_eq!(again["exit_code"], 4);
    assert_eq!(ran(), before + 1, "delivered twice, run once");

    // The server stopped after claiming a run but before delivering it: that one still runs.
    sqlx::query("UPDATE midas.script_runs SET status = 'pending', reason = NULL WHERE tenant_id = $1 AND id = $2::uuid")
        .bind(ctx.tenant).bind(taken.rsplit('/').next().unwrap()).execute(&mut *admin).await.unwrap();
    until(&taken, "exited").await;
    assert_eq!(ran(), before + 2);

    // Cut off in the middle: known afterwards, and not started again.
    let (_, long) = send("POST", &jobs, Some(job(&waiting))).await;
    tick().await;
    let long = path(&run_of(&long).await);
    until(&long, "running").await;
    agent.cut().await;
    until(&long, "lost").await;
    let agent = connect(ctx, echo);
    assert_eq!(until(&long, "cancelled").await["reason"], "connection");
    assert_eq!(ran(), before + 3);

    // The right of whoever scheduled it counts when it runs.
    let (_, denied) = send("POST", &jobs, Some(job(&echoing))).await;
    sqlx::query("INSERT INTO midas.permission_overrides (tenant_id, id, operator_id, permission, effect) SELECT tenant_id, gen_random_uuid(), operator_id, 'script.execute', 'deny' FROM midas.script_jobs WHERE tenant_id = $1 LIMIT 1")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    let mut result = (String::new(), None);
    for _ in 0..200 {
        tick().await;
        result = sqlx::query_as("SELECT status, reason FROM midas.script_runs WHERE tenant_id = $1 AND job_id = $2::uuid")
            .bind(ctx.tenant).bind(denied["id"].as_str().unwrap()).fetch_one(&mut *admin).await.unwrap();
        if result.0 == "refused" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(result, ("refused".to_owned(), Some("denied".to_owned())));
    sqlx::query("DELETE FROM midas.permission_overrides WHERE tenant_id = $1 AND permission = 'script.execute'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    assert_eq!(ran(), before + 3);
    agent.cut().await;

    // A daily job keeps its local hour over a clock change and skips what was missed.
    let mut daily = job(&echoing);
    daily["every"] = json!("day");
    let (_, daily) = send("POST", &jobs, Some(daily)).await;
    sqlx::query("UPDATE midas.script_jobs SET starts_at = '2026-10-20 02:30 Europe/Budapest', next_at = '2026-10-20 02:30 Europe/Budapest' WHERE tenant_id = $1 AND id = $2::uuid")
        .bind(ctx.tenant).bind(daily["id"].as_str().unwrap()).execute(&mut *admin).await.unwrap();
    tick().await;
    let (hour, ahead): (String, bool) = sqlx::query_as("SELECT to_char(next_at AT TIME ZONE zone, 'HH24:MI'), next_at > now() AND next_at <= now() + interval '25 hours' FROM midas.script_jobs WHERE tenant_id = $1 AND id = $2::uuid")
        .bind(ctx.tenant).bind(daily["id"].as_str().unwrap()).fetch_one(&mut *admin).await.unwrap();
    assert_eq!((hour.as_str(), ahead), ("02:30", true));
    let one = format!("{jobs}/{}", daily["id"].as_str().unwrap());
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::CONFLICT);
    let (_, listed) = send("GET", &jobs, None).await;
    let listed = listed.as_array().unwrap();
    let shown = listed.iter().find(|job| job["id"] == daily["id"]).unwrap();
    assert_eq!(
        (&shown["cancelled"], &shown["next_at"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(shown["devices"][0]["status"], "expired");
}

/// Scheduled work keeps to the device's window; a server without one waits. Leaves the customer
/// with a window that is always open.
async fn maintenance(
    ctx: &Context<'_>,
    admin: &mut PgConnection,
    job: &Value,
    tick: &impl AsyncFn(),
) {
    let base = format!("/api/tenants/{}", ctx.tenant);
    let windows = format!("{base}/maintenance-windows");
    let device = format!("{base}/devices/{}", ctx.device);
    let tenant = format!("{windows}/tenant/{}", ctx.tenant);
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let kind: String = sqlx::query_scalar("SELECT kind FROM midas.devices WHERE id = $1")
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    sqlx::query("UPDATE midas.devices SET kind = 'server' WHERE id = $1")
        .bind(ctx.device)
        .execute(&mut *admin)
        .await
        .unwrap();
    let (_, created) = send("POST", &format!("{base}/script-jobs"), Some(job.clone())).await;
    let reason = async || {
        tick().await;
        let (_, runs) = send("GET", &format!("{device}/script-runs"), None).await;
        let run = runs
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["job_id"] == created["id"])
            .unwrap()
            .clone();
        assert_eq!(run["status"], "waiting");
        run["reason"].as_str().unwrap().to_owned()
    };
    assert_eq!(reason().await, "no_window");
    let (_, view) = send("GET", &format!("{device}/maintenance"), None).await;
    assert_eq!(view, json!({ "required": true, "window": null }));

    // Closed now: it opens two days from today.
    let today: i32 = sqlx::query_scalar(
        "SELECT extract(isodow FROM clock_timestamp() AT TIME ZONE 'UTC')::integer - 1",
    )
    .fetch_one(&mut *admin)
    .await
    .unwrap();
    let spec = |days: i32, start: i32, minutes: i32| {
        json!({
            "days": days, "start_minute": start, "duration_minutes": minutes, "zone": "UTC",
        })
    };
    for invalid in [spec(0, 0, 60), spec(1, 1440, 60), spec(1, 0, 10)] {
        assert_eq!(
            send("PUT", &tenant, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let foreign = format!("{windows}/group/{}", uuid::Uuid::new_v4());
    assert_eq!(
        send("PUT", &foreign, Some(spec(1, 0, 60))).await.0,
        StatusCode::NOT_FOUND
    );
    let closed = spec(1 << ((today + 2) % 7), 720, 60);
    assert_eq!(
        send("PUT", &tenant, Some(closed)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(reason().await, "window");
    let (_, view) = send("GET", &format!("{device}/maintenance"), None).await;
    let window = &view["window"];
    assert_eq!(
        (&window["level"], &window["open"]),
        (&json!("tenant"), &json!(false))
    );
    assert_eq!(
        window["closes_at"].as_i64().unwrap() - window["opens_at"].as_i64().unwrap(),
        3600
    );

    // A group's window replaces the customer's as a whole; without it the customer's returns.
    let group = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO midas.device_groups (tenant_id, id, name) VALUES ($1, $2, 'Ablak')")
        .bind(ctx.tenant)
        .bind(group)
        .execute(&mut *admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO midas.device_group_members (tenant_id, group_id, device_id) VALUES ($1, $2, $3)")
        .bind(ctx.tenant).bind(group).bind(ctx.device).execute(&mut *admin).await.unwrap();
    let grouped = format!("{windows}/group/{group}");
    assert_eq!(
        send("PUT", &grouped, Some(spec(127, 0, 1440))).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(reason().await, "offline", "open, but the device is away");
    let (_, scopes) = send("GET", &windows, None).await;
    assert!(
        scopes
            .as_array()
            .unwrap()
            .iter()
            .any(|scope| scope["name"] == "Ablak" && scope["duration_minutes"] == 1440)
    );
    assert_eq!(
        send("DELETE", &grouped, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send("DELETE", &grouped, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(reason().await, "window");
    for sql in [
        "DELETE FROM midas.device_group_members WHERE tenant_id = $1 AND group_id = $2",
        "DELETE FROM midas.device_groups WHERE tenant_id = $1 AND id = $2",
    ] {
        sqlx::query(sql)
            .bind(ctx.tenant)
            .bind(group)
            .execute(&mut *admin)
            .await
            .unwrap();
    }

    assert_eq!(
        send("PUT", &tenant, Some(spec(127, 0, 1440))).await.0,
        StatusCode::NO_CONTENT
    );
    let one = format!("{base}/script-jobs/{}", created["id"].as_str().unwrap());
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::NO_CONTENT);
    sqlx::query("UPDATE midas.devices SET kind = $2 WHERE id = $1")
        .bind(ctx.device)
        .bind(kind)
        .execute(&mut *admin)
        .await
        .unwrap();
}
