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

use super::{
    administration::{Client, ORIGIN, call},
    remote_sessions::Context,
};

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

/// What the agents of these tests say about their uptime.
static UPTIME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1_000_000);

struct Connected {
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

/// The device's agent on a fresh connection, with the record it kept.
fn connect(ctx: &Context<'_>, echo: &Arc<Echo>) -> Connected {
    connect_as(ctx, echo, None, None)
}

fn connect_as(
    ctx: &Context<'_>,
    echo: &Arc<Echo>,
    restarts: Option<midas_agent_core::restart::Host>,
    patches: Option<midas_agent_core::patches::Host>,
) -> Connected {
    let mut settings = settings(ctx, echo);
    settings.restarts = restarts;
    settings.patches = patches;
    start_agent(settings)
}

fn connect_with(
    ctx: &Context<'_>,
    echo: &Arc<Echo>,
    terminal: Option<midas_agent_core::terminal::Host>,
) -> Connected {
    let mut settings = settings(ctx, echo);
    match terminal {
        Some(host) if host.tools => settings.tools = Some(host),
        terminal => settings.terminal = terminal,
    }
    start_agent(settings)
}

fn settings(ctx: &Context<'_>, echo: &Arc<Echo>) -> midas_agent_core::connection::Settings {
    let mut settings = midas_agent_core::connection::Settings::new(
        "127.0.0.1".into(),
        ctx.port,
        ctx.tls.clone(),
        "windows",
    );
    settings.scripts = Some(echo.host(ctx));
    settings
}

fn start_agent(mut settings: midas_agent_core::connection::Settings) -> Connected {
    use midas_agent_core::connection::{Status, run};
    settings.uptime = Some(|| Some(UPTIME.load(Ordering::Relaxed)));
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

/// Stands in for the operating system: users ask for later once, and nothing really restarts.
#[derive(Default)]
struct Machine {
    asked: Mutex<Vec<bool>>,
    restarted: Mutex<usize>,
    /// Holds the notice open until it is withdrawn.
    waits: AtomicBool,
}

impl midas_agent_core::restart::Restarter for Machine {
    fn warn(
        &self,
        _: Duration,
        may_postpone: bool,
        stop: &AtomicBool,
    ) -> midas_agent_core::restart::Answer {
        self.asked.lock().unwrap().push(may_postpone);
        while self.waits.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(5));
        }
        midas_agent_core::restart::Answer::Postpone
    }
    fn restart(&self) -> std::io::Result<()> {
        *self.restarted.lock().unwrap() += 1;
        Ok(())
    }
}

/// A confirmed restart: postponed once, carried out once, and done only with a fresh uptime.
pub async fn restarts(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let path = format!(
        "/api/tenants/{}/devices/{}/restarts",
        ctx.tenant, ctx.device
    );
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let name: String = sqlx::query_scalar("SELECT name FROM midas.devices WHERE id = $1")
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    let request = |postponements: i32| {
        json!({
            "confirm": name, "warning_seconds": 60, "postponements": postponements,
            "outside_window": false, "wait_seconds": 3600,
        })
    };
    let latest = async || send("GET", &path, None).await.1[0].clone();
    let until = async |status: &str| {
        for _ in 0..200 {
            ctx.enrollment.script_tick().await.unwrap();
            let restart = latest().await;
            if restart["status"] == status {
                return restart;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never became {status}: {}", latest().await);
    };
    let machine = Arc::new(Machine::default());
    let directory = std::env::temp_dir().join(format!("midas-restarts-{}", uuid::Uuid::new_v4()));
    let host = midas_agent_core::restart::Host {
        restarter: machine.clone(),
        journal: Arc::new(Journal::open(directory).unwrap()),
        tenant: ctx.tenant,
        device: ctx.device,
    };

    for (field, value) in [
        ("confirm", json!("other")),
        ("warning_seconds", json!(5)),
        ("postponements", json!(6)),
    ] {
        let mut invalid = request(1);
        invalid[field] = value;
        assert_eq!(
            send("POST", &path, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
    let (status, first) = send("POST", &path, Some(request(1))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{first}");
    assert_eq!(
        send("POST", &path, Some(request(1))).await.0,
        StatusCode::CONFLICT
    );
    ctx.enrollment.script_tick().await.unwrap();
    assert_eq!(latest().await["reason"], "offline");

    // An agent whose device does not offer restarts is not asked.
    let agent = connect(ctx, echo);
    for _ in 0..200 {
        ctx.enrollment.script_tick().await.unwrap();
        if latest().await["reason"] == "not_offered" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(latest().await["reason"], "not_offered");
    agent.cut().await;

    // A user asks for later; the second time that is no longer offered.
    let agent = connect_as(ctx, echo, Some(host.clone()), None);
    for _ in 0..200 {
        ctx.enrollment.script_tick().await.unwrap();
        if latest().await["postponed"] == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let waiting = latest().await;
    assert_eq!(
        (
            &waiting["status"],
            &waiting["reason"],
            &waiting["postponed"]
        ),
        (&json!("waiting"), &json!("postponed"), &json!(1))
    );
    ctx.enrollment.script_tick().await.unwrap();
    assert_eq!(*machine.restarted.lock().unwrap(), 0, "not before its time");
    let early = "UPDATE midas.device_restarts SET not_before = created_at WHERE tenant_id = $1 AND status = 'waiting'";
    sqlx::query(early)
        .bind(ctx.tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
    until("restarting").await;
    assert_eq!(*machine.asked.lock().unwrap(), [true, false]);
    assert_eq!(*machine.restarted.lock().unwrap(), 1);

    // The expected silence raises no alert, and a mere reconnection proves nothing.
    agent.cut().await;
    let alerts = "SELECT count(*) FROM midas.alerts WHERE device_id = $1 AND resolved_at IS NULL";
    let before: i64 = sqlx::query_scalar(alerts)
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    sqlx::query("UPDATE midas.devices SET online = false, last_seen_at = clock_timestamp() - interval '3 days' WHERE id = $1")
        .bind(ctx.device).execute(&mut *admin).await.unwrap();
    ctx.enrollment.alert_sweep().await.unwrap();
    let after: i64 = sqlx::query_scalar(alerts)
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    assert_eq!(after, before);
    let online = async |admin: &mut PgConnection| {
        for _ in 0..200 {
            let online: bool = sqlx::query_scalar("SELECT online FROM midas.devices WHERE id = $1")
                .bind(ctx.device)
                .fetch_one(&mut *admin)
                .await
                .unwrap();
            if online {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the agent never came back");
    };
    let agent = connect_as(ctx, echo, Some(host.clone()), None);
    online(admin).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(latest().await["status"], "restarting");
    agent.cut().await;
    UPTIME.store(0, Ordering::Relaxed);
    let agent = connect_as(ctx, echo, Some(host.clone()), None);
    until("returned").await;
    assert_eq!(*machine.restarted.lock().unwrap(), 1, "carried out once");

    // Withdrawn during the notice; and one that never shows a new start fails.
    machine.waits.store(true, Ordering::Release);
    let (_, second) = send("POST", &path, Some(request(0))).await;
    until("warning").await;
    let one = format!("{path}/{}", second["id"].as_str().unwrap());
    // The scheduler claims it a moment before the notice begins.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::ACCEPTED);
    until("cancelled").await;
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::CONFLICT);
    assert_eq!(*machine.restarted.lock().unwrap(), 1);
    machine.waits.store(false, Ordering::Release);
    send("POST", &path, Some(request(0))).await;
    until("restarting").await;
    sqlx::query("UPDATE midas.device_restarts SET deadline_at = delivered_at WHERE tenant_id = $1 AND status = 'restarting'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    assert_eq!(until("failed").await["reason"], "not_restarted");
    agent.cut().await;

    let ends: Vec<String> = sqlx::query_scalar("SELECT details->>'result' FROM midas.tenant_audit WHERE tenant_id = $1 AND action IN ('restart.postpone', 'restart.end') ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(ends, ["postponed", "returned", "cancelled", "failed"]);
}

/// Stands in for Windows Update: installing takes an update off the list unless told otherwise.
#[derive(Default)]
struct Source {
    missing: Mutex<Vec<midas_protocol::patches::Missing>>,
    installs: Mutex<Vec<Vec<uuid::Uuid>>>,
    /// Claims success but changes nothing.
    lies: AtomicBool,
    /// Nobody is signed in, so the user's applications stay as they are.
    away: AtomicBool,
    restart: AtomicBool,
    held: Mutex<()>,
}

impl Source {
    fn offer(&self, title: &str, terms: bool) -> uuid::Uuid {
        let id = uuid::Uuid::new_v4();
        self.missing
            .lock()
            .unwrap()
            .push(midas_protocol::patches::Missing {
                item: Some(midas_agent_core::patches::item(id, 1)),
                title: title.into(),
                articles: vec!["5000001".into()],
                severity: "critical".into(),
                bytes: 1024,
                restart: midas_protocol::patches::Restart::Possible as i32,
                terms,
                interactive: false,
                ..Default::default()
            });
        id
    }
}

impl Source {
    /// An application of the signed-in user.
    fn application(&self) -> uuid::Uuid {
        let application = midas_agent_core::applications::Application {
            id: "My.Tool".into(),
            name: "Eszköz".into(),
            installed: "1.0".into(),
            available: "2.0".into(),
        };
        self.missing
            .lock()
            .unwrap()
            .push(application.missing(midas_protocol::patches::Kind::User));
        midas_remote_auth::patches::application_id(
            midas_remote_auth::patches::Whose::User,
            "My.Tool",
            "2.0",
        )
    }
}

impl midas_agent_core::patches::Updater for Source {
    fn search(&self) -> midas_agent_core::patches::Searched {
        use midas_protocol::patches::{Access, Kind, Source};
        let source = |kind: Kind, access: Access| Source {
            kind: kind as i32,
            access: access as i32,
            code: 0,
        };
        midas_agent_core::patches::Searched {
            sources: vec![
                source(Kind::Windows, Access::Available),
                source(Kind::Machine, Access::NoPowershell7),
                source(
                    Kind::User,
                    if self.away.load(Ordering::Acquire) {
                        Access::NoUser
                    } else {
                        Access::Available
                    },
                ),
            ],
            missing: self.missing.lock().unwrap().clone(),
            ..Default::default()
        }
    }
    fn install(
        &self,
        items: &[(uuid::Uuid, i32)],
    ) -> Result<midas_agent_core::patches::Installed, i32> {
        self.installs
            .lock()
            .unwrap()
            .push(items.iter().map(|(id, _)| *id).collect());
        drop(self.held.lock().unwrap());
        let away = self.away.load(Ordering::Acquire);
        if !away && !self.lies.load(Ordering::Acquire) {
            self.missing.lock().unwrap().retain(|missing| {
                let id = &missing.item.as_ref().unwrap().id;
                !items.iter().any(|(item, _)| item.as_bytes()[..] == id[..])
            });
        }
        Ok(midas_agent_core::patches::Installed {
            results: items
                .iter()
                .map(|(id, revision)| midas_protocol::patches::ItemResult {
                    item: Some(midas_agent_core::patches::item(*id, *revision)),
                    outcome: if away {
                        midas_protocol::patches::Outcome::NoUser as i32
                    } else {
                        midas_protocol::patches::Outcome::Installed as i32
                    },
                    code: 0,
                })
                .collect(),
            restart: self.restart.load(Ordering::Acquire),
        })
    }
}

/// Missing updates arrive, an approval installs exactly them, and a later search confirms it.
pub async fn patches(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let base = format!("/api/tenants/{}", ctx.tenant);
    let device = format!("{base}/devices/{}/patches", ctx.device);
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let view = async || send("GET", &device, None).await.1;
    // Lets the scheduler work until the device's latest installation has this state.
    let until = async |status: &str| {
        for _ in 0..300 {
            ctx.enrollment.script_tick().await.unwrap();
            let run = view().await["runs"][0].clone();
            if run["status"] == status {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never became {status}: {}", view().await);
    };
    let kind: String = sqlx::query_scalar("SELECT kind FROM midas.devices WHERE id = $1")
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    sqlx::query("UPDATE midas.devices SET kind = 'workstation' WHERE id = $1")
        .bind(ctx.device)
        .execute(&mut *admin)
        .await
        .unwrap();

    let source = Arc::new(Source::default());
    let first = source.offer("Első javítás", false);
    let terms = source.offer("Feltételes javítás", true);
    let root = std::env::temp_dir().join(format!("midas-updates-{}", uuid::Uuid::new_v4()));
    let host = midas_agent_core::patches::Host::open(source.clone(), root, ctx.tenant, ctx.device)
        .unwrap();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let searching = tokio::spawn(host.clone().schedule(
        Duration::ZERO,
        Default::default(),
        stopped,
    ));
    let seen = async |count: usize| {
        for _ in 0..200 {
            if view().await["missing"].as_array().unwrap().len() == count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never {count} missing: {}", view().await);
    };
    // Searches closer than this count as the same one.
    let apart = async || tokio::time::sleep(Duration::from_secs(6)).await;
    let agent = connect_as(ctx, echo, None, Some(host.clone()));
    seen(2).await;
    let (_, overview) = send("GET", &format!("{base}/patches"), None).await;
    assert_eq!(overview["devices"], 1);
    assert_eq!(overview["missing"][0]["devices"], 1);

    let group = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO midas.device_groups (tenant_id, id, name) VALUES ($1, $2, 'Próba')")
        .bind(ctx.tenant)
        .bind(group)
        .execute(&mut *admin)
        .await
        .unwrap();
    let approval = |update: uuid::Uuid, scope: &str| format!("{base}/patches/{update}/1/{scope}");
    let trial = format!("group/{group}");
    let everyone = format!("tenant/{}", ctx.tenant);
    let restart = |restart: bool| Some(json!({ "restart": restart }));
    for (path, expected) in [
        (
            approval(uuid::Uuid::new_v4(), &trial),
            StatusCode::NOT_FOUND,
        ),
        (
            approval(first, &format!("site/{group}")),
            StatusCode::BAD_REQUEST,
        ),
        (
            approval(first, &format!("group/{}", uuid::Uuid::new_v4())),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(send("PUT", &path, restart(true)).await.0, expected);
    }

    // Approved for the trial group only: nothing happens to a device outside it. What needs
    // consent to its terms is never installed.
    source.restart.store(true, Ordering::Release);
    for update in [first, terms] {
        assert_eq!(
            send("PUT", &approval(update, &trial), restart(true))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
    }
    ctx.enrollment.script_tick().await.unwrap();
    assert_eq!(view().await["runs"], json!([]));
    sqlx::query("INSERT INTO midas.device_group_members (tenant_id, group_id, device_id) VALUES ($1, $2, $3)")
        .bind(ctx.tenant).bind(group).bind(ctx.device).execute(&mut *admin).await.unwrap();
    let run = until("restart").await;
    assert_eq!(run["items"].as_array().unwrap().len(), 1);
    assert_eq!(*source.installs.lock().unwrap(), [vec![first]]);
    let restarts: Vec<(i32, i32, bool)> = sqlx::query_as("SELECT warning_seconds, postponements, outside_window FROM midas.device_restarts WHERE tenant_id = $1 AND status = 'waiting'")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(restarts, [(900, 3, false)]);
    sqlx::query("UPDATE midas.device_restarts SET status = 'cancelled', finished_at = clock_timestamp() WHERE tenant_id = $1 AND status = 'waiting'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();

    // After the restart a new search confirms it.
    agent.cut().await;
    apart().await;
    let agent = connect_as(ctx, echo, None, Some(host.clone()));
    until("verifying").await;
    host.refresh();
    until("done").await;

    // An update that claims success and stays missing has failed, and is not tried again at once.
    source.restart.store(false, Ordering::Release);
    source.lies.store(true, Ordering::Release);
    let liar = source.offer("Makacs javítás", false);
    apart().await;
    host.refresh();
    seen(2).await;
    send("PUT", &approval(liar, &everyone), restart(false)).await;
    // The agent searches by itself once it installed something.
    assert_eq!(until("failed").await["reason"], "still_missing");
    for _ in 0..3 {
        ctx.enrollment.script_tick().await.unwrap();
    }
    assert_eq!(source.installs.lock().unwrap().len(), 2);
    source.lies.store(false, Ordering::Release);

    // Without the right of whoever approved it nothing is installed.
    let last = source.offer("Utolsó javítás", false);
    apart().await;
    host.refresh();
    seen(3).await;
    send("PUT", &approval(last, &everyone), restart(false)).await;
    sqlx::query("INSERT INTO midas.permission_overrides (tenant_id, id, operator_id, permission, effect) SELECT tenant_id, gen_random_uuid(), approved_by, 'updates.manage', 'deny' FROM midas.patch_approvals WHERE tenant_id = $1 LIMIT 1")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    let mut reason = None;
    for _ in 0..100 {
        ctx.enrollment.script_tick().await.unwrap();
        reason = sqlx::query_scalar::<_, Option<String>>(
            "SELECT reason FROM midas.patch_runs WHERE tenant_id = $1 AND status = 'waiting'",
        )
        .bind(ctx.tenant)
        .fetch_optional(&mut *admin)
        .await
        .unwrap()
        .flatten();
        if reason.as_deref() == Some("denied") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(reason.as_deref(), Some("denied"));
    sqlx::query("DELETE FROM midas.permission_overrides WHERE tenant_id = $1 AND permission = 'updates.manage'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();

    // The connection breaks while it installs: it goes on, once, and the result is found out.
    {
        let source = source.clone();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (holding, held) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let _held = source.held.lock().unwrap();
            holding.send(()).unwrap();
            released.recv().unwrap();
        });
        held.recv().unwrap();
        until("installing").await;
        agent.cut().await;
        let agent = connect_as(ctx, echo, None, Some(host.clone()));
        apart().await;
        assert_eq!(until("installing").await["finished_at"], Value::Null);
        release.send(()).unwrap();
        holder.join().unwrap();
        until("done").await;
        agent.cut().await;
    }
    assert_eq!(source.installs.lock().unwrap().len(), 3);
    assert_eq!(source.installs.lock().unwrap()[2], [last]);

    let ends: Vec<String> = sqlx::query_scalar("SELECT details->>'result' FROM midas.tenant_audit WHERE tenant_id = $1 AND action = 'patches.end' ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(ends, ["done", "failed", "done"]);
    assert_eq!(
        send("DELETE", &approval(last, &everyone), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send("DELETE", &approval(last, &everyone), None).await.0,
        StatusCode::NOT_FOUND
    );
    // A user's application: visible with its package, waiting for its user, then updated.
    let tool = source.application();
    let agent = connect_as(ctx, echo, None, Some(host.clone()));
    apart().await;
    host.refresh();
    seen(3).await;
    let shown = view().await;
    let row = shown["missing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["update_id"] == tool.to_string())
        .unwrap()
        .clone();
    assert_eq!(
        (
            &row["kind"],
            &row["package"],
            &row["installed"],
            &row["version"]
        ),
        (
            &json!("user"),
            &json!("My.Tool"),
            &json!("1.0"),
            &json!("2.0")
        )
    );
    assert_eq!(
        shown["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|source| (source["kind"].clone(), source["access"].clone()))
            .collect::<Vec<_>>(),
        [
            (json!("windows"), json!("available")),
            (json!("machine"), json!("no_powershell7")),
            (json!("user"), json!("available")),
        ]
    );
    let (_, overview) = send("GET", &format!("{base}/patches"), None).await;
    assert_eq!(
        overview["unavailable"],
        json!([{ "kind": "machine", "access": "no_powershell7", "devices": 1 }])
    );
    source.away.store(true, Ordering::Release);
    let path = format!("{base}/patches/{tool}/0/{everyone}");
    assert_eq!(
        send("PUT", &path, restart(false)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(until("failed").await["reason"], "no_user");
    source.away.store(false, Ordering::Release);
    apart().await;
    sqlx::query("UPDATE midas.patch_runs SET finished_at = finished_at - interval '2 hours' WHERE tenant_id = $1 AND reason = 'no_user'")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    until("done").await;
    agent.cut().await;
    assert_eq!(source.installs.lock().unwrap().len(), 5);
    assert_eq!(source.installs.lock().unwrap()[4], [tool]);
    stop.send_replace(true);
    searching.await.unwrap();
    for sql in [
        "DELETE FROM midas.patch_approvals WHERE tenant_id = $1 AND scope_id = $2",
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
    sqlx::query("UPDATE midas.devices SET kind = $2 WHERE id = $1")
        .bind(ctx.device)
        .bind(kind)
        .execute(&mut *admin)
        .await
        .unwrap();
}

/// Stands in for Windows Installer: remembers what it ran, and one package always fails.
#[derive(Default)]
struct Setup {
    installed: Mutex<Vec<String>>,
    files: Mutex<Vec<usize>>,
}

impl midas_agent_core::packages::Installer for Setup {
    fn installed(&self, package: &midas_protocol::patches::Package) -> bool {
        self.installed.lock().unwrap().contains(&package.name)
    }
    fn install(
        &self,
        package: &midas_protocol::patches::Package,
        file: &std::path::Path,
    ) -> (midas_protocol::patches::Outcome, i32, bool) {
        self.files
            .lock()
            .unwrap()
            .push(std::fs::read(file).unwrap().len());
        if package.name == "Hibás" {
            return (midas_protocol::patches::Outcome::Failed, 1603, false);
        }
        self.installed.lock().unwrap().push(package.name.clone());
        (midas_protocol::patches::Outcome::Installed, 0, false)
    }
}

/// A Windows Installer database with nothing in it but its product code.
fn msi(code: &str) -> Vec<u8> {
    let mut package = msi::Package::create(
        msi::PackageType::Installer,
        std::io::Cursor::new(Vec::new()),
    )
    .unwrap();
    package
        .create_table(
            "Property",
            vec![
                msi::Column::build("Property").primary_key().id_string(72),
                msi::Column::build("Value").text_string(0),
            ],
        )
        .unwrap();
    package
        .insert_rows(msi::Insert::into("Property").row(vec![
            msi::Value::from("ProductCode"),
            msi::Value::from(code),
        ]))
        .unwrap();
    package.into_inner().unwrap().into_inner()
}

/// An uploaded installer reaches the approved device over its own connection and only it; exit
/// codes come back, and nothing is served once the package is out of use.
pub async fn packages(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    use midas_server::packages::PART;
    let base = format!("/api/tenants/{}", ctx.tenant);
    let library = format!("{base}/packages");
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let put = async |path: &str, bytes: Vec<u8>| {
        super::administration::send_bytes(ctx.app, path, ctx.manager, bytes).await
    };
    assert_eq!(
        send("GET", &library, None).await.0,
        StatusCode::SERVICE_UNAVAILABLE,
        "no library without a directory"
    );
    let directory = std::env::temp_dir().join(format!("midas-store-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    ctx.enrollment.set_packages(
        midas_server::packages::Store::open(directory.clone(), 64 << 20, 65 << 20).unwrap(),
    );
    let exe = |name: &str, size: usize| {
        json!({
            "name": name, "version": "1.0", "format": "exe", "signer": "Example Kft.",
            "arguments": ["/S"], "detect_name": name, "detect_version": "1.0", "size": size,
        })
    };
    let (status, _, _) = call(
        ctx.app,
        "POST",
        &library,
        Some(ctx.outsider),
        Some(exe("Idegen", 10)),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let mut unsigned = exe("Aláíratlan", 10);
    unsigned["signer"] = json!("");
    assert_eq!(
        send("POST", &library, Some(unsigned)).await.0,
        StatusCode::BAD_REQUEST,
        "a missing signature has to be confirmed"
    );
    assert_eq!(
        send("POST", &library, Some(exe("Nagy", 65 << 20))).await.0,
        StatusCode::CONFLICT
    );

    // In parts, in order, and again after an interruption.
    let content: Vec<u8> = (0..PART + 5).map(|at| (at % 251) as u8).collect();
    let (status, created) = send("POST", &library, Some(exe("Hibás", content.len()))).await;
    assert_eq!(
        (status, &created["status"]),
        (StatusCode::CREATED, &json!("uploading"))
    );
    let one = format!("{library}/{}", created["id"].as_str().unwrap());
    let part = |number: usize| format!("{one}/parts/{number}");
    let (first, second) = content.split_at(PART);
    assert_eq!(put(&part(1), second.to_vec()).await, StatusCode::CONFLICT);
    assert_eq!(
        put(&part(0), second.to_vec()).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(send("POST", &one, None).await.0, StatusCode::BAD_REQUEST);
    for _ in 0..2 {
        assert_eq!(put(&part(0), first.to_vec()).await, StatusCode::NO_CONTENT);
    }
    assert_eq!(put(&part(1), second.to_vec()).await, StatusCode::NO_CONTENT);
    let (status, failing) = send("POST", &one, None).await;
    assert_eq!(status, StatusCode::OK, "{failing}");
    assert_eq!(put(&part(1), second.to_vec()).await, StatusCode::NOT_FOUND);

    // An MSI names its product itself; what is none is refused.
    let code = "{0A1B2C3D-4E5F-4A6B-8C7D-9E0F1A2B3C4D}";
    let upload = async |name: &str, bytes: Vec<u8>| {
        let new = json!({
            "name": name, "version": "2.0", "format": "msi", "unsigned": true,
            "arguments": ["ALLUSERS=1"], "size": bytes.len(),
        });
        let (status, created) = send("POST", &library, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let one = format!("{library}/{}", created["id"].as_str().unwrap());
        assert_eq!(
            put(&format!("{one}/parts/0"), bytes).await,
            StatusCode::NO_CONTENT
        );
        let (status, done) = send("POST", &one, None).await;
        (status, done, one)
    };
    let (status, _, broken) = upload("Törött", b"no installer".to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        send("DELETE", &broken, None).await.0,
        StatusCode::NO_CONTENT
    );
    let installer = msi(code);
    let (status, ready, ready_path) = upload("Telepítő", installer.clone()).await;
    assert_eq!(
        (status, &ready["product_code"], &ready["status"]),
        (StatusCode::OK, &json!(code), &json!("ready"))
    );
    let (status, _, twice) = upload("Telepítő", installer.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "the same package twice");
    assert_eq!(send("DELETE", &twice, None).await.0, StatusCode::NO_CONTENT);

    // A device with the library turned on installs what is approved for it.
    let setup = Arc::new(Setup::default());
    let root = std::env::temp_dir().join(format!("midas-packages-{}", uuid::Uuid::new_v4()));
    let server = midas_agent_core::enrollment::Server {
        host: "127.0.0.1".into(),
        port: ctx.port,
        tls: ctx.tls.clone(),
        timeout: Duration::from_secs(10),
    };
    let fetch = midas_agent_core::packages::fetcher(server.clone());
    let store = midas_agent_core::packages::Library::open(setup.clone(), fetch, root.join("files"))
        .unwrap();
    let host = midas_agent_core::patches::Host::open(
        Arc::new(Source::default()),
        root.join("state"),
        ctx.tenant,
        ctx.device,
    )
    .unwrap()
    .with_library(store);
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let searching = tokio::spawn(host.clone().schedule(
        Duration::from_secs(3600),
        Default::default(),
        stopped,
    ));
    let agent = connect_as(ctx, echo, None, Some(host));
    let patches = format!("{base}/devices/{}/patches", ctx.device);
    let until = async |title: &str, status: &str| {
        for _ in 0..300 {
            ctx.enrollment.script_tick().await.unwrap();
            let run = send("GET", &patches, None).await.1["runs"][0].clone();
            if run["status"] == status && run["items"][0]["title"] == title {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!(
            "{title} never became {status}: {}",
            send("GET", &patches, None).await.1
        );
    };
    let approve = async |package: &Value| {
        let update = package["update_id"].as_str().unwrap();
        let path = format!("{base}/patches/{update}/0/tenant/{}", ctx.tenant);
        let (status, _) = send("PUT", &path, Some(json!({ "restart": false }))).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    };
    approve(&ready).await;
    let run = until("Telepítő 2.0", "done").await;
    assert_eq!(
        (
            &run["items"][0]["kind"],
            &run["results"][0]["outcome"],
            &run["results"][0]["code"]
        ),
        (&json!("package"), &json!("installed"), &json!(0))
    );
    assert_eq!(*setup.files.lock().unwrap(), [installer.len()]);
    approve(&failing).await;
    let run = until("Hibás 1.0", "failed").await;
    assert_eq!(
        (&run["results"][0]["outcome"], &run["results"][0]["code"]),
        (&json!("failed"), &json!(1603))
    );
    assert_eq!(
        *setup.files.lock().unwrap(),
        [installer.len(), content.len()]
    );

    // Out of use: no approval, no file, and no download even for the device that had it.
    let described = midas_protocol::patches::Package {
        sha256: hex::decode(ready["sha256"].as_str().unwrap()).unwrap(),
        size: installer.len() as u64,
        ..Default::default()
    };
    let file = root.join("again");
    let count = |directory: &std::path::Path| {
        std::fs::read_dir(directory.join(ctx.tenant.to_string()))
            .unwrap()
            .count()
    };
    assert_eq!(count(&directory), 2);
    assert_eq!(
        send("DELETE", &ready_path, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(count(&directory), 1);
    let approvals: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM midas.patch_approvals WHERE tenant_id = $1 AND update_id = $2::uuid",
    )
    .bind(ctx.tenant)
    .bind(ready["update_id"].as_str().unwrap())
    .fetch_one(&mut *admin)
    .await
    .unwrap();
    assert_eq!(approvals, 0);
    let mut file = std::fs::File::create(file).unwrap();
    let refused = midas_agent_core::packages::download(&server, &described, &mut file)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("404"), "{refused}");
    agent.cut().await;
    stop.send_replace(true);
    searching.await.unwrap();
}

/// A rule answers an alert once, within its limits, and the alert shows what came of it.
pub async fn remediation(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let base = format!("/api/tenants/{}", ctx.tenant);
    let rules = format!("{base}/remediations");
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let tick = async || ctx.enrollment.script_tick().await.unwrap();
    let ran = || echo.ran.lock().unwrap().len();
    let device = format!("{base}/devices/{}", ctx.device);
    let new = json!({
        "name": "Futás javító",
        "version": {
            "language": "bash", "body": "echo", "timeout_seconds": 60,
            "parameters": [
                { "name": "Path", "required": true },
                { "name": "Token", "secret": true },
            ],
        },
    });
    let (status, script) = send("POST", &format!("{base}/scripts"), Some(new)).await;
    assert_eq!(status, StatusCode::CREATED, "{script}");
    let script = script["id"].clone();
    let rule = || {
        json!({
            "alert_kind": "health.trial", "severity": "critical", "level": "tenant",
            "scope": ctx.tenant, "script": script, "version": 1, "parameters": { "Path": "x" },
            "delay_seconds": 300, "max_runs": 2, "pause_seconds": 600, "hourly": 1,
            "outside_window": false,
        })
    };
    for (field, value) in [
        ("alert_kind", json!("device.offline")),
        ("max_runs", json!(9)),
        ("parameters", json!({ "Path": "x", "Token": "hunter2" })),
    ] {
        let mut invalid = rule();
        invalid[field] = value;
        assert_eq!(
            send("POST", &rules, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
    let (status, created) = send("POST", &rules, Some(rule())).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let one = format!("{rules}/{}", created["id"].as_str().unwrap());

    let alert = uuid::Uuid::new_v4();
    let raise = "INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary, opened_at) VALUES ($1, $2, $3, 'health.trial', 'warning', 'Próba', clock_timestamp())";
    sqlx::query(raise)
        .bind(ctx.tenant)
        .bind(alert)
        .bind(ctx.device)
        .execute(&mut *admin)
        .await
        .unwrap();
    let answers = async |admin: &mut PgConnection| -> Vec<(String, Option<String>, Option<i32>)> {
        sqlx::query_as("SELECT status, reason, exit_code FROM midas.script_runs WHERE tenant_id = $1 AND alert_id = $2 ORDER BY script_runs.created_at")
            .bind(ctx.tenant).bind(alert).fetch_all(&mut *admin).await.unwrap()
    };
    macro_rules! change {
        ($set:literal) => {
            sqlx::query(concat!(
                "UPDATE midas.alerts SET ",
                $set,
                " WHERE tenant_id = $1 AND id = $2"
            ))
            .bind(ctx.tenant)
            .bind(alert)
            .execute(&mut *admin)
            .await
            .unwrap()
        };
    }
    // Not severe enough, then not long enough.
    tick().await;
    change!("severity = 'critical'");
    tick().await;
    assert_eq!(answers(admin).await, []);

    // Nothing is made for a device that does not run scripts.
    let may_run = async |admin: &mut PgConnection, on: bool| {
        sqlx::query("UPDATE midas.devices SET capabilities = CASE WHEN $3 THEN array_append(capabilities, $2) ELSE array_remove(capabilities, $2) END WHERE id = $1")
            .bind(ctx.device).bind(midas_protocol::script::STATE_CAPABILITY).bind(on)
            .execute(&mut *admin).await.unwrap();
    };
    may_run(admin, false).await;
    change!("opened_at = opened_at - interval '10 minutes'");
    tick().await;
    assert_eq!(answers(admin).await, []);
    may_run(admin, true).await;

    // The device is away: one answer waits, and goes when somebody takes the alert over.
    for _ in 0..3 {
        tick().await;
    }
    assert_eq!(
        answers(admin).await,
        [("waiting".to_owned(), Some("offline".to_owned()), None)]
    );
    change!("acknowledged_at = clock_timestamp(), acknowledged_by = NULL");
    tick().await;
    assert_eq!(
        answers(admin).await,
        [("cancelled".to_owned(), Some("resolved".to_owned()), None)]
    );
    change!("acknowledged_at = NULL");

    // Neither the pause nor the hour's limit lets it start again at once.
    let agent = connect(ctx, echo);
    let before = ran();
    let earlier = async |admin: &mut PgConnection, minutes: i32| {
        sqlx::query("UPDATE midas.script_runs SET created_at = created_at - make_interval(mins => $3) WHERE tenant_id = $1 AND alert_id = $2")
            .bind(ctx.tenant).bind(alert).bind(minutes).execute(&mut *admin).await.unwrap();
    };
    tick().await;
    assert_eq!(answers(admin).await.len(), 1, "pause");
    earlier(admin, 20).await;
    tick().await;
    assert_eq!(answers(admin).await.len(), 1, "the hour's limit");
    earlier(admin, 120).await;
    for _ in 0..200 {
        tick().await;
        if answers(admin)
            .await
            .last()
            .is_some_and(|(status, ..)| status == "exited")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(
        answers(admin).await[1],
        ("exited".to_owned(), None, Some(4))
    );
    assert_eq!(ran(), before + 1);

    // Two answers were all this alert may have.
    earlier(admin, 180).await;
    for _ in 0..3 {
        tick().await;
    }
    assert_eq!(answers(admin).await.len(), 2);
    assert_eq!(ran(), before + 1);
    agent.cut().await;

    // The alert carries its answers and stays open: the script does not judge itself.
    let (_, alerts) = send("GET", &format!("{device}/alerts"), None).await;
    let shown = alerts
        .as_array()
        .unwrap()
        .iter()
        .find(|shown| shown["id"] == alert.to_string())
        .unwrap()
        .clone();
    assert_eq!(shown["resolved_at"], Value::Null);
    assert_eq!(
        (
            &shown["runs"][0]["status"],
            &shown["runs"][0]["exit_code"],
            &shown["runs"][0]["script"]
        ),
        (&json!("exited"), &json!(4), &json!("Futás javító"))
    );
    let (_, listed) = send("GET", &rules, None).await;
    assert_eq!(
        (&listed[0]["runs"], &listed[0]["failed"]),
        (&json!(2), &json!(1))
    );
    let off = Some(json!({ "enabled": false }));
    assert_eq!(
        send("PUT", &one, off.clone()).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(send("PUT", &one, off).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send("DELETE", &one, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send("GET", &rules, None).await.1, json!([]));
    for cleanup in [
        "DELETE FROM midas.script_runs WHERE tenant_id = $1 AND alert_id = $2",
        "DELETE FROM midas.alerts WHERE tenant_id = $1 AND id = $2",
    ] {
        sqlx::query(cleanup)
            .bind(ctx.tenant)
            .bind(alert)
            .execute(&mut *admin)
            .await
            .unwrap();
    }
}

/// A shell that repeats what is typed and ends with code 3 on `bye`.
#[derive(Default)]
struct Shells {
    opened: Mutex<Vec<(String, String)>>,
    ended: Arc<AtomicBool>,
}

struct Printed(std::sync::mpsc::Receiver<Vec<u8>>, Arc<AtomicBool>);
struct Typed(std::sync::mpsc::Sender<Vec<u8>>, Arc<AtomicBool>);
struct Held {
    exit: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
}

impl std::io::Read for Printed {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            match self.0.recv_timeout(Duration::from_millis(5)) {
                Ok(data) => {
                    buffer[..data.len()].copy_from_slice(&data);
                    return Ok(data.len());
                }
                Err(_) if self.1.load(Ordering::Acquire) => return Ok(0),
                Err(_) => {}
            }
        }
    }
}
impl std::io::Write for Typed {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(data.to_vec());
        if data == b"bye" {
            self.1.store(true, Ordering::Release);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl midas_agent_core::terminal::Control for Held {
    fn resize(&self, _: midas_protocol::terminal::Size) -> std::io::Result<()> {
        Ok(())
    }
    fn exited(&mut self) -> std::io::Result<Option<Option<i32>>> {
        Ok(self.exit.load(Ordering::Acquire).then_some(Some(3)))
    }
    fn finish(&mut self) {
        self.closed.store(true, Ordering::Release);
        self.ended.store(true, Ordering::Release);
    }
}
impl midas_agent_core::terminal::Consoles for Shells {
    fn offers(&self) -> Vec<midas_agent_core::terminal::Offer> {
        use midas_remote_auth::{
            script::Language,
            terminal::{Program, RunAs},
        };
        [
            (RunAs::Service, "NT AUTHORITY\\SYSTEM"),
            (RunAs::User, "PROBA\\Kovács"),
        ]
        .map(|(run_as, identity)| midas_agent_core::terminal::Offer {
            program: Program::Shell(Language::Cmd),
            run_as,
            identity: identity.into(),
        })
        .into()
    }
    fn open(
        &self,
        offer: &midas_agent_core::terminal::Offer,
        _: midas_protocol::terminal::Size,
    ) -> Result<midas_agent_core::terminal::Console, midas_protocol::terminal::Refusal> {
        self.opened
            .lock()
            .unwrap()
            .push((offer.program.name(), offer.identity.clone()));
        self.ended.store(false, Ordering::Release);
        let (sender, receiver) = std::sync::mpsc::channel();
        let (exit, closed) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
        Ok(midas_agent_core::terminal::Console {
            output: Box::new(Printed(receiver, closed.clone())),
            input: Box::new(Typed(sender, exit.clone())),
            control: Box::new(Held {
                exit,
                closed,
                ended: self.ended.clone(),
            }),
        })
    }
}

/// A terminal from the browser's socket to the agent's shell: the choice, the right, both
/// directions, every way it ends, and the audit without what was typed.
pub async fn terminal(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = ctx.app.clone();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let device = format!("/api/tenants/{}/devices/{}", ctx.tenant, ctx.device);
    let connect = async |client: &Client, origin: &str| {
        let mut request = format!("ws://{address}{device}/terminal")
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert("origin", origin.parse().unwrap());
        headers.insert("cookie", client.cookie().parse().unwrap());
        tokio_tungstenite::connect_async(request)
            .await
            .map(|(socket, _)| socket)
    };
    let text = |value: Value| Message::Text(value.to_string().into());
    macro_rules! notice {
        ($socket:expr) => {
            loop {
                match tokio::time::timeout(Duration::from_secs(20), $socket.next()).await {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        break serde_json::from_str::<Value>(&text).unwrap();
                    }
                    Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break Value::Null,
                    Ok(Some(Ok(_))) => {}
                    other => panic!("the terminal went silent: {other:?}"),
                }
            }
        };
    }
    let hello = json!({ "csrf_token": ctx.manager.csrf() });
    let open = |run_as: &str| json!({ "type": "open", "shell": "cmd", "run_as": run_as, "columns": 80, "rows": 25 });

    // Not from another page, and not by an operator of another customer.
    assert!(connect(ctx.manager, "https://evil.example").await.is_err());
    assert!(connect(ctx.outsider, ORIGIN).await.is_err());
    let mut forged = connect(ctx.manager, ORIGIN).await.unwrap();
    forged
        .send(text(json!({ "csrf_token": ctx.outsider.csrf() })))
        .await
        .unwrap();
    assert!(!matches!(
        forged.next().await,
        Some(Ok(Message::Text(_) | Message::Binary(_)))
    ));

    // An agent whose terminal is off.
    let agent = connect_with(ctx, echo, None);
    let mut off = connect(ctx.manager, ORIGIN).await.unwrap();
    off.send(text(hello.clone())).await.unwrap();
    assert_eq!(notice!(off)["reason"], "offline");
    agent.cut().await;

    let shells = Arc::new(Shells::default());
    let host = midas_agent_core::terminal::Host {
        consoles: shells.clone(),
        tools: false,
        tenant: ctx.tenant,
        device: ctx.device,
    };
    let agent = connect_with(ctx, echo, Some(host));
    let start = async |run_as: &str| {
        let mut socket = connect(ctx.manager, ORIGIN).await.unwrap();
        socket.send(text(hello.clone())).await.unwrap();
        let choices = notice!(socket);
        assert_eq!(
            choices["choices"][0]["identity"], "NT AUTHORITY\\SYSTEM",
            "{choices}"
        );
        assert_eq!(choices["choices"][1]["run_as"], "user");
        socket.send(text(open(run_as))).await.unwrap();
        (notice!(socket), socket)
    };
    // The agent needs a moment to connect.
    for attempt in 0.. {
        let mut socket = connect(ctx.manager, ORIGIN).await.unwrap();
        socket.send(text(hello.clone())).await.unwrap();
        if notice!(socket)["type"] == "choices" {
            break;
        }
        assert!(attempt < 200, "the agent did not connect");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    let (opened, mut socket) = start("user").await;
    assert_eq!(opened, json!({ "type": "opened" }));
    assert_eq!(
        shells.opened.lock().unwrap().last().unwrap(),
        &("cmd".to_owned(), "PROBA\\Kovács".to_owned())
    );
    let mut second = connect(ctx.manager, ORIGIN).await.unwrap();
    second.send(text(hello.clone())).await.unwrap();
    assert_eq!(notice!(second)["reason"], "busy");
    socket
        .send(Message::Binary("jelszó-próba".as_bytes().to_vec().into()))
        .await
        .unwrap();
    assert!(
        matches!(socket.next().await, Some(Ok(Message::Binary(data))) if data == "jelszó-próba".as_bytes())
    );
    socket
        .send(text(json!({ "type": "taken", "bytes": 13 })))
        .await
        .unwrap();
    socket
        .send(text(
            json!({ "type": "resize", "columns": 100, "rows": 40 }),
        ))
        .await
        .unwrap();
    socket
        .send(Message::Binary(b"bye".to_vec().into()))
        .await
        .unwrap();
    assert_eq!(
        notice!(socket),
        json!({ "type": "ended", "reason": "exited", "exit_code": 3 })
    );
    let list = async || {
        call(
            ctx.app,
            "GET",
            &format!("{device}/terminals"),
            Some(ctx.manager),
            None,
            &[],
        )
        .await
        .1
    };
    let ended = async |shells: &Shells| {
        for _ in 0..400 {
            if shells.ended.load(Ordering::Acquire) {
                // The agent still reports the end before it takes another terminal.
                tokio::time::sleep(Duration::from_millis(150)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the shell outlived its terminal");
    };
    ended(&shells).await;

    // Closing the page, stopping it from the list, and a cut connection each end the shell.
    let (_, socket) = start("service").await;
    drop(socket);
    ended(&shells).await;
    let (_, mut socket) = start("service").await;
    let open_now = list().await;
    assert_eq!(open_now[0]["ending"], Value::Null, "{open_now}");
    let stop = format!("{device}/terminals/{}", open_now[0]["id"].as_str().unwrap());
    assert_eq!(
        call(ctx.app, "DELETE", &stop, Some(ctx.outsider), None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(ctx.app, "DELETE", &stop, Some(ctx.manager), None, &[])
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(notice!(socket)["reason"], "stopped");
    ended(&shells).await;

    // A right taken away ends the open terminal by itself.
    let (_, mut socket) = start("service").await;
    let suspend = async |admin: &mut PgConnection, enabled: bool| {
        sqlx::query("UPDATE midas.tenant_memberships SET enabled = $2 WHERE tenant_id = $1")
            .bind(ctx.tenant)
            .bind(enabled)
            .execute(&mut *admin)
            .await
            .unwrap();
    };
    suspend(admin, false).await;
    assert_eq!(notice!(socket)["reason"], "denied");
    suspend(admin, true).await;
    ended(&shells).await;

    let (_, mut socket) = start("service").await;
    agent.cut().await;
    assert_eq!(notice!(socket)["reason"], "connection");
    ended(&shells).await;

    let history = list().await;
    let endings: Vec<&str> = history
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|terminal| terminal["ending"].as_str())
        .collect();
    assert_eq!(
        endings,
        ["connection", "denied", "stopped", "closed", "exited"]
    );
    let events: Vec<(String, String)> = sqlx::query_as("SELECT action, details::text FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'terminal.%' ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    let count = |name: &str| events.iter().filter(|(action, _)| action == name).count();
    assert_eq!(
        (
            count("terminal.open"),
            count("terminal.stop"),
            count("terminal.end")
        ),
        (5, 1, 5)
    );
    assert!(
        events
            .iter()
            .all(|(_, details)| !details.contains("jelszó"))
    );
    assert!(events[0].1.contains("Kovács"), "{}", events[0].1);
    serving.abort();
}

/// The agent's real file work in a folder of this test, beside made-up services.
struct Workshop;
struct Services;

impl midas_agent_core::tools::System for Services {
    fn services(
        &self,
    ) -> Result<Vec<midas_protocol::tools::Service>, midas_protocol::tools::Problem> {
        Ok(vec![midas_protocol::tools::Service {
            name: "Spooler".into(),
            label: "Nyomtatásisor-kezelő".into(),
            state: "running".into(),
            automatic: true,
        }])
    }
    fn service(
        &self,
        name: &str,
        _: midas_protocol::tools::Action,
    ) -> Result<(), midas_protocol::tools::Problem> {
        match name {
            "Spooler" => Ok(()),
            _ => Err(midas_protocol::tools::Problem::NotFound),
        }
    }
}

impl midas_agent_core::terminal::Consoles for Workshop {
    fn offers(&self) -> Vec<midas_agent_core::terminal::Offer> {
        use midas_remote_auth::terminal::{Program, RunAs};
        vec![midas_agent_core::terminal::Offer {
            program: Program::Tools(midas_protocol::tools::Scope::ALL),
            run_as: RunAs::Service,
            identity: "NT AUTHORITY\\SYSTEM".into(),
        }]
    }
    fn open(
        &self,
        offer: &midas_agent_core::terminal::Offer,
        _: midas_protocol::terminal::Size,
    ) -> Result<midas_agent_core::terminal::Console, midas_protocol::terminal::Refusal> {
        let midas_remote_auth::terminal::Program::Tools(scope) = offer.program else {
            return Err(midas_protocol::terminal::Refusal::Unavailable);
        };
        midas_agent_core::tools::open(scope, Box::new(|| Ok(Box::new(Services))))
            .map_err(|_| midas_protocol::terminal::Refusal::Failed)
    }
}

/// Files and services from the browser's socket to the device and back: only within the
/// operator's rights, each change audited with its result.
pub async fn tools(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let folder = std::env::temp_dir().join(format!("midas-server-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let inside = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = ctx.app.clone();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let host = midas_agent_core::terminal::Host {
        consoles: Arc::new(Workshop),
        tools: true,
        tenant: ctx.tenant,
        device: ctx.device,
    };
    let agent = connect_with(ctx, echo, Some(host));
    macro_rules! next {
        ($socket:expr) => {
            loop {
                match tokio::time::timeout(Duration::from_secs(20), $socket.next()).await {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        break serde_json::from_str::<Value>(&text).unwrap();
                    }
                    Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break Value::Null,
                    Ok(Some(Ok(_))) => {}
                    other => panic!("the tools went silent: {other:?}"),
                }
            }
        };
    }
    let text = |value: Value| Message::Text(value.to_string().into());
    let connect = async |client: &Client| {
        let path = format!(
            "ws://{address}/api/tenants/{}/devices/{}/tools",
            ctx.tenant, ctx.device
        );
        let mut request = path.into_client_request().unwrap();
        let headers = request.headers_mut();
        headers.insert("origin", ORIGIN.parse().unwrap());
        headers.insert("cookie", client.cookie().parse().unwrap());
        tokio_tungstenite::connect_async(request)
            .await
            .map(|(socket, _)| socket)
    };
    assert!(connect(ctx.outsider).await.is_err());
    // Opens once the agent has connected; the answer names what was offered.
    let start = async || {
        for _ in 0..400 {
            let mut socket = connect(ctx.manager).await.unwrap();
            let hello = json!({ "csrf_token": ctx.manager.csrf() });
            socket.send(text(hello)).await.unwrap();
            let choices = next!(socket);
            if choices["type"] == "choices" {
                assert_eq!(choices["choices"][0]["shell"], "tools.rws");
                let open = json!({ "type": "open", "shell": "tools.rws", "run_as": "service", "columns": 80, "rows": 25 });
                socket.send(text(open)).await.unwrap();
                assert_eq!(next!(socket), json!({ "type": "opened" }));
                return socket;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the agent did not connect");
    };
    let mut socket = start().await;
    macro_rules! ask {
        ($socket:expr, $request:tt) => {{
            $socket.send(text(json!($request))).await.unwrap();
            next!($socket)
        }};
    }
    let made = ask!(socket, { "type": "make_folder", "id": 1, "path": inside("új") });
    assert_eq!(made, json!({ "type": "done", "id": 1 }));
    let ready = ask!(socket, { "type": "upload", "id": 2, "folder": inside("új"), "name": "a.txt", "size": 5, "overwrite": false });
    assert_eq!(ready, json!({ "type": "ready", "id": 2 }));
    let mut data = vec![1u8];
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.extend_from_slice(b"hello");
    socket.send(Message::Binary(data.into())).await.unwrap();
    assert_eq!(next!(socket)["offset"], 5);
    let stored = ask!(socket, { "type": "upload_end", "id": 2 });
    assert_eq!(stored["type"], "stored", "{stored}");
    let listing = ask!(socket, { "type": "list", "id": 3, "path": inside("új") });
    assert_eq!(listing["entries"][0]["name"], "a.txt", "{listing}");
    let sending = ask!(socket, { "type": "download", "id": 4, "path": inside("új/a.txt").replace('/', std::path::MAIN_SEPARATOR_STR) });
    assert_eq!(sending["size"], 5, "{sending}");
    let part = socket.next().await.unwrap().unwrap();
    assert!(part.into_data().ends_with(b"hello"));
    let sent = next!(socket);
    assert_eq!(sent["sha256"], stored["sha256"]);
    let services = ask!(socket, { "type": "services", "id": 5 });
    assert_eq!(services["services"][0]["name"], "Spooler");
    for (id, name, expected) in [(6, "Spooler", "done"), (7, "Nincs", "failed")] {
        let answer =
            ask!(socket, { "type": "service", "id": id, "name": name, "action": "restart" });
        assert_eq!(answer["type"], expected);
    }

    // One session at a time; and with only the right to read, nothing changes.
    let mut second = connect(ctx.manager).await.unwrap();
    let hello = json!({ "csrf_token": ctx.manager.csrf() });
    second.send(text(hello)).await.unwrap();
    assert_eq!(next!(second)["reason"], "busy");
    let deny = "INSERT INTO midas.permission_overrides (tenant_id, id, operator_id, permission, effect) SELECT $1, gen_random_uuid(), m.operator_id, p, 'deny' FROM midas.tenant_memberships m, unnest(ARRAY['files.write', 'system.manage']) p WHERE m.tenant_id = $1";
    sqlx::query(deny)
        .bind(ctx.tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
    let cut = ask!(socket, { "type": "make_folder", "id": 8, "path": inside("tilos") });
    assert_eq!(cut["reason"], "denied", "{cut}");
    assert!(!folder.join("tilos").exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut socket = start().await;
    let refused = ask!(socket, { "type": "make_folder", "id": 1, "path": inside("tilos") });
    assert_eq!(refused["problem"], "not_granted", "{refused}");
    let listing = ask!(socket, { "type": "list", "id": 2, "path": inside("") });
    assert_eq!(listing["type"], "listing", "{listing}");
    sqlx::query("DELETE FROM midas.permission_overrides WHERE tenant_id = $1 AND effect = 'deny' AND permission IN ('files.write', 'system.manage')")
        .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    drop(socket);

    let events: Vec<(String, String, String)> = sqlx::query_as("SELECT action, outcome, details::text FROM midas.tenant_audit WHERE tenant_id = $1 AND (action LIKE 'tools.%' OR action LIKE 'files.%' OR action LIKE 'service.%') ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    let events: Vec<(String, String, Value)> = events
        .into_iter()
        .map(|(action, outcome, details)| {
            (action, outcome, serde_json::from_str(&details).unwrap())
        })
        .collect();
    let shown: Vec<(&str, &str, &str)> = events
        .iter()
        .map(|(action, outcome, details)| {
            (
                action.as_str(),
                outcome.as_str(),
                details["result"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shown[..8],
        [
            ("tools.open", "success", "issued"),
            ("files.change", "success", "done"),
            ("files.upload", "success", "done"),
            ("files.download", "success", "done"),
            ("service.change", "success", "done"),
            ("service.change", "failure", "not_found"),
            ("files.change", "failure", "interrupted"),
            ("tools.end", "success", "denied"),
        ]
    );
    assert_eq!(events[0].2["shell"], "tools.rws");
    assert_eq!(events[8].2["shell"], "tools.r");
    assert_eq!(events[2].2["sha256"], stored["sha256"]);
    agent.cut().await;
    serving.abort();
    let _ = std::fs::remove_dir_all(&folder);
}

#[derive(Default)]
struct Computer(Mutex<Vec<Vec<u8>>>, Mutex<midas_protocol::domain::Verified>);
impl midas_agent_core::domain::Target for Computer {
    fn apply(&self, package: &[u8]) -> Result<(), u32> {
        self.0.lock().unwrap().push(package.to_vec());
        Ok(())
    }
    fn verify(&self, _: &str) -> midas_protocol::domain::Verified {
        self.1.lock().unwrap().clone()
    }
    fn look(&self, domain: &str) -> midas_agent_core::domain::Local {
        assert_eq!(domain, "corp.example");
        midas_agent_core::domain::Local {
            checked: midas_protocol::domain::Checked {
                host_name: "PC-01".into(),
                edition: "Professional".into(),
                joinable: true,
                membership: midas_protocol::domain::Membership::Workgroup as i32,
                controller: "dc1.corp.example".into(),
                ..Default::default()
            },
            controller: None,
        }
    }
}

const PACKAGE: &[u8] = b"made-up computer account and password";

/// Stands in for creating a computer in the directory.
struct Creator;
impl midas_agent_core::domain::Provisioner for Creator {
    fn provision(
        &self,
        account: &midas_agent_core::directory::Credentials,
        details: &midas_protocol::domain::Details,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, u32> {
        assert_eq!(account.user, JOINER);
        if details.name == "LIMIT" {
            return Err(8557);
        }
        Ok(PACKAGE.to_vec().into())
    }
}

const JOINER: &str = "svc-midas-join@corp.example";
const JOIN_PASSWORD: &str = "Joining password 1!";

/// A directory with one unit in which the joining account may create computers, and one in which
/// it may not. It answers nothing but a bind and searches.
async fn joining_directory() -> (u16, String) {
    use futures_util::{SinkExt, StreamExt};
    use ldap3_proto::{
        LdapCodec, LdapPartialAttribute, LdapSearchResultEntry,
        proto::{LdapBindCred, LdapBindResponse, LdapMsg, LdapOp, LdapResult, LdapResultCode},
    };
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec![]).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = params.self_signed(&key).unwrap().pem();
    let issuer = Issuer::new(params, key);
    let key = KeyPair::generate().unwrap();
    let certificate = CertificateParams::new(vec!["localhost".into()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![rustls::pki_types::CertificateDer::from(
            certificate.der().to_vec(),
        )],
        rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(stream) = acceptor.accept(socket).await else {
                    return;
                };
                let (read, write) = tokio::io::split(stream);
                let mut requests = tokio_util::codec::FramedRead::new(read, LdapCodec::default());
                let mut responses =
                    tokio_util::codec::FramedWrite::new(write, LdapCodec::default());
                let result = |code| LdapResult {
                    code,
                    matcheddn: String::new(),
                    message: String::new(),
                    referral: vec![],
                };
                while let Some(Ok(message)) = requests.next().await {
                    let mut replies = Vec::new();
                    match message.op {
                        LdapOp::BindRequest(request) => {
                            let known = request.dn == JOINER
                                && matches!(&request.cred, LdapBindCred::Simple(pw) if pw == JOIN_PASSWORD);
                            let code = if known {
                                LdapResultCode::Success
                            } else {
                                LdapResultCode::InvalidCredentials
                            };
                            replies.push(LdapOp::BindResponse(LdapBindResponse {
                                res: result(code),
                                saslcreds: None,
                            }));
                        }
                        LdapOp::SearchRequest(request) => {
                            let asked = format!("{:?}", request.filter);
                            for (unit, class) in [
                                ("OU=Workstations,DC=corp,DC=example", "computer"),
                                ("OU=Locked,OU=Workstations,DC=corp,DC=example", "user"),
                                ("OU=Elsewhere,DC=corp,DC=example", "computer"),
                            ] {
                                if !asked.contains('$')
                                    && midas_protocol::directory::within(unit, &request.base)
                                {
                                    let attributes = vec![LdapPartialAttribute {
                                        atype: "allowedChildClassesEffective".into(),
                                        vals: vec![class.as_bytes().to_vec()],
                                    }];
                                    replies.push(LdapOp::SearchResultEntry(
                                        LdapSearchResultEntry {
                                            dn: unit.into(),
                                            attributes,
                                        },
                                    ));
                                }
                            }
                            replies.push(LdapOp::SearchResultDone(result(LdapResultCode::Success)));
                        }
                        _ => return,
                    }
                    for op in replies {
                        let reply = LdapMsg {
                            msgid: message.msgid,
                            op,
                            ctrl: vec![],
                        };
                        if responses.send(reply).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    (port, ca)
}

/// Before joining a domain: the device and the connector are both asked, a right of its own is
/// needed, and what was found is kept and audited.
pub async fn domain(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let (port, ca) = joining_directory().await;
    let base = format!("/api/tenants/{}", ctx.tenant);
    let path = format!("{base}/devices/{}/domain-join", ctx.device);
    let send = async |client: &Client, method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(client), body, &[]).await;
        (status, value)
    };
    sqlx::query("DELETE FROM midas.directory_connectors WHERE tenant_id = $1")
        .bind(ctx.tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
    assert_eq!(
        send(ctx.manager, "GET", &path, None).await,
        (StatusCode::OK, Value::Null),
        "without a connector there is no domain to join"
    );
    // A revision of its own: another agent of this test takes a known one for a repetition.
    sqlx::query("INSERT INTO midas.directory_connectors (tenant_id, device_id, domain, url, ca_pem, base_dns, revision) VALUES ($1, $2, 'corp.example', $3, $4, ARRAY['OU=Workstations,DC=corp,DC=example'], 500)")
        .bind(ctx.tenant).bind(ctx.device).bind(format!("ldaps://localhost:{port}")).bind(ca)
        .execute(&mut *admin).await.unwrap();

    let check = |unit: &str, name: &str| Some(json!({ "unit": unit, "name": name }));
    let good = "OU=Workstations,DC=corp,DC=example";
    for (unit, name) in [
        ("OU=Elsewhere,DC=corp,DC=example", "PC-01"),
        (good, "a)(cn=*"),
    ] {
        assert_eq!(
            send(ctx.manager, "POST", &path, check(unit, name)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        send(ctx.outsider, "POST", &path, check(good, "PC-01"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Nobody answers: the check says so instead of failing itself.
    let last = async || send(ctx.manager, "GET", &path, None).await.1["last"].clone();
    let done = send(ctx.manager, "POST", &path, check(good, "PC-01")).await;
    assert_eq!(done.0, StatusCode::CREATED, "{}", done.1);
    let away = last().await;
    assert_eq!(away["ready"], false);
    assert_eq!(away["items"][0]["code"], "offline", "{away}");

    let mut settings = settings(ctx, echo);
    let computer = Arc::new(Computer::default());
    let joins = std::env::temp_dir().join(format!("midas-joins-{}", uuid::Uuid::new_v4()));
    settings.domain = midas_agent_core::domain::Host {
        target: Some(computer.clone()),
        journal: Some(Arc::new(Journal::open(joins.clone()).unwrap())),
        account: Some(midas_agent_core::directory::Credentials {
            user: JOINER.into(),
            password: JOIN_PASSWORD.to_owned().into(),
        }),
        provisioner: Some(Arc::new(Creator)),
        identity: Some((ctx.tenant, ctx.device)),
        ..Default::default()
    };
    let agent = start_agent(settings);
    for attempt in 0.. {
        let plan = send(ctx.manager, "GET", &path, None).await.1;
        if plan["target_ready"] == true {
            assert_eq!(plan["connector_ready"], true);
            assert_eq!(plan["connector_creates"], true);
            assert_eq!(plan["domain"], "corp.example");
            break;
        }
        assert!(attempt < 200, "the agent did not connect");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let (status, units) = send(ctx.manager, "POST", &format!("{path}/units"), None).await;
    assert_eq!(status, StatusCode::OK, "{units}");
    let locked = "OU=Locked,OU=Workstations,DC=corp,DC=example";
    assert_eq!(units["units"], json!([locked, good]));

    send(ctx.manager, "POST", &path, check(good, "NEW-01")).await;
    let ready = last().await;
    assert_eq!(ready["ready"], true, "{ready}");
    assert_eq!(
        (&ready["name"], &ready["current_name"], &ready["unit"]),
        (&json!("NEW-01"), &json!("PC-01"), &json!(good))
    );
    let code = |check: &Value, id: &str| {
        check["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap_or_else(|| panic!("{id} is not in {check}"))["code"]
            .clone()
    };
    assert_eq!(code(&ready, "name"), "rename");
    assert_eq!(code(&ready, "right"), "granted");
    send(ctx.manager, "POST", &path, check(locked, "PC-01")).await;
    let refused = last().await;
    assert_eq!(refused["ready"], false);
    assert_eq!(code(&refused, "right"), "missing");

    // Only the latest check without an obstacle starts a join, and only as it was shown.
    let begin = format!("{path}/start");
    let start = |check: &Value, reuse: bool| Some(json!({ "check": check["id"], "reuse": reuse }));
    for (check, reuse) in [(&refused, false), (&ready, false)] {
        let answer = send(ctx.manager, "POST", &begin, start(check, reuse)).await;
        assert_eq!(answer.0, StatusCode::CONFLICT);
    }
    let fresh = async |name: &str| {
        send(ctx.manager, "POST", &path, check(good, name)).await;
        last().await
    };
    let join = async || send(ctx.manager, "GET", &path, None).await.1["join"].clone();
    let until = async |status: &str| {
        for _ in 0..400 {
            let join = join().await;
            if join["status"] == status {
                return join;
            }
            ctx.enrollment.script_tick().await.unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never became {status}: {}", join().await);
    };
    let limit = fresh("LIMIT").await;
    let answer = send(ctx.manager, "POST", &begin, start(&limit, true)).await;
    assert_eq!(answer.0, StatusCode::CONFLICT, "nothing to take over");
    let answer = send(ctx.outsider, "POST", &begin, start(&limit, false)).await;
    assert_eq!(answer.0, StatusCode::NOT_FOUND);
    let answer = send(ctx.manager, "POST", &begin, start(&limit, false)).await;
    assert_eq!(answer.0, StatusCode::ACCEPTED, "{}", answer.1);
    let failed = until("failed").await;
    assert_eq!(
        (&failed["reason"], &failed["error"]),
        (&json!("directory"), &json!(8557))
    );

    // Packages that wait: too old, somebody else's key, and withdrawn by the operator.
    let waiting = async |admin: &mut PgConnection, check: &Value, kept: i32| {
        let id = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO midas.domain_joins (tenant_id, id, device_id, connector_id, check_id, operator_id, domain, unit, name, reuse, status, recipient, sealed, sealed_until) SELECT tenant_id, $2, device_id, device_id, id, operator_id, domain, unit, name, false, 'provisioned', $4, $5, clock_timestamp() + make_interval(secs => $6::integer) FROM midas.domain_checks WHERE tenant_id = $1 AND id = $3::uuid")
            .bind(ctx.tenant).bind(id).bind(check["id"].as_str().unwrap())
            .bind(vec![9u8; 32]).bind(vec![1u8; 64]).bind(kept)
            .execute(&mut *admin).await.unwrap();
        id
    };
    let kept = async |admin: &mut PgConnection| -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM midas.domain_joins WHERE tenant_id = $1 AND (sealed IS NOT NULL OR recipient IS NOT NULL)")
            .bind(ctx.tenant).fetch_one(&mut *admin).await.unwrap()
    };
    waiting(admin, &limit, -1).await;
    until("expired").await;
    let withdrawn = waiting(admin, &limit, 600).await;
    let one = format!("{path}/{withdrawn}");
    assert_eq!(kept(admin).await, 1);
    let answer = send(ctx.manager, "DELETE", &one, None).await;
    assert_eq!(answer.0, StatusCode::NO_CONTENT);
    assert_eq!(join().await["status"], "cancelled");
    let answer = send(ctx.manager, "DELETE", &one, None).await;
    assert_eq!(answer.0, StatusCode::CONFLICT);
    waiting(admin, &limit, 600).await;
    assert_eq!(until("failed").await["reason"], "key_lost");
    assert!(computer.0.lock().unwrap().is_empty());
    assert_eq!(kept(admin).await, 0, "no package outlives its join");

    let ready = fresh("NEW-01").await;
    let answer = send(ctx.manager, "POST", &begin, start(&ready, false)).await;
    assert_eq!(answer.0, StatusCode::ACCEPTED, "{}", answer.1);
    let applied = until("applied").await;
    assert_eq!(applied["name"], "NEW-01");
    assert_eq!(*computer.0.lock().unwrap(), [PACKAGE]);
    assert_eq!(kept(admin).await, 0);
    let answer = send(ctx.manager, "POST", &begin, start(&ready, false)).await;
    assert_eq!(answer.0, StatusCode::CONFLICT, "one at a time");

    // Without a restart the device's answer settles nothing.
    let member = |uptime: u64, trusted: bool| midas_protocol::domain::Verified {
        membership: midas_protocol::domain::Membership::Domain as i32,
        domain: "corp.example".into(),
        host_name: "NEW-01".into(),
        trusted,
        trust_error: if trusted { 0 } else { 1311 },
        uptime_seconds: Some(uptime),
        ..Default::default()
    };
    let answers = |verified| *computer.1.lock().unwrap() = verified;
    // As if the package had been taken and the device last asked a while ago.
    let later = async |admin: &mut PgConnection| {
        sqlx::query("UPDATE midas.domain_joins SET applied_at = applied_at - interval '10 minutes', returned_at = returned_at - interval '10 minutes', asked_at = NULL WHERE tenant_id = $1 AND status IN ('applied', 'uncertain')")
            .bind(ctx.tenant).execute(&mut *admin).await.unwrap();
    };
    let asked = async |admin: &mut PgConnection| {
        for _ in 0..400 {
            ctx.enrollment.script_tick().await.unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            let open: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.domain_joins WHERE tenant_id = $1 AND status IN ('applied', 'uncertain') AND asked_at IS NULL")
                .bind(ctx.tenant).fetch_one(&mut *admin).await.unwrap();
            if open == 0 {
                return;
            }
        }
        panic!("the device was never asked");
    };
    answers(member(1_000_000, true));
    later(admin).await;
    asked(admin).await;
    assert_eq!(join().await["status"], "applied");
    // It is back, and the domain does not accept it yet; that is asked again, not redone.
    answers(member(30, false));
    later(admin).await;
    asked(admin).await;
    let back = join().await;
    assert_eq!(
        (&back["status"], &back["reason"], &back["error"]),
        (&json!("applied"), &json!("trust"), &json!(1311))
    );
    assert_ne!(back["returned_at"], Value::Null);
    answers(member(60, true));
    later(admin).await;
    until("joined").await;
    assert_eq!(computer.0.lock().unwrap().len(), 1, "taken once");

    // One whose end nobody knows blocks another until a restart shows what became of it.
    let next = fresh("NEXT-01").await;
    sqlx::query("INSERT INTO midas.domain_joins (tenant_id, id, device_id, connector_id, check_id, operator_id, domain, unit, name, reuse, status, reason, applied_at) SELECT tenant_id, gen_random_uuid(), device_id, device_id, id, operator_id, domain, unit, name, false, 'uncertain', 'interrupted', clock_timestamp() FROM midas.domain_checks WHERE tenant_id = $1 AND id = $2::uuid")
        .bind(ctx.tenant).bind(next["id"].as_str().unwrap()).execute(&mut *admin).await.unwrap();
    let answer = send(ctx.manager, "POST", &begin, start(&next, false)).await;
    assert_eq!(answer.0, StatusCode::CONFLICT, "not repeated blindly");
    answers(midas_protocol::domain::Verified {
        membership: midas_protocol::domain::Membership::Workgroup as i32,
        ..member(30, false)
    });
    later(admin).await;
    assert_eq!(until("failed").await["reason"], "not_member");
    agent.cut().await;
    let _ = std::fs::remove_dir_all(&joins);
    let joined: Vec<(String, String)> = sqlx::query_as("SELECT action, details::text FROM midas.tenant_audit WHERE tenant_id = $1 AND action LIKE 'domain.join%' ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    let ends: Vec<Value> = joined
        .iter()
        .filter(|(action, _)| action == "domain.join_end")
        .map(|(_, details)| serde_json::from_str::<Value>(details).unwrap()["result"].clone())
        .collect();
    assert_eq!(
        ends,
        [
            "failed",
            "expired",
            "cancelled",
            "failed",
            "applied",
            "joined",
            "failed"
        ]
    );
    let grants = joined
        .iter()
        .filter(|(action, _)| action == "domain.join_grant")
        .count();
    assert_eq!(grants, 3, "one failed creation, and both parts of the join");

    let events: Vec<String> = sqlx::query_scalar("SELECT details->>'result' FROM midas.tenant_audit WHERE tenant_id = $1 AND action = 'domain.check' ORDER BY sequence")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    assert_eq!(
        events,
        ["not_ready", "ready", "not_ready", "ready", "ready", "ready"]
    );
    sqlx::query("DELETE FROM midas.directory_connectors WHERE tenant_id = $1")
        .bind(ctx.tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
}

/// The emergency stop with work of every kind under way, and the way back.
pub async fn halt(ctx: &Context<'_>, admin: &mut PgConnection, echo: &Arc<Echo>) {
    let customer = format!("/api/tenants/{}", ctx.tenant);
    let device = format!("{customer}/devices/{}", ctx.device);
    let (stop, platform) = (
        format!("{customer}/emergency-stop"),
        "/api/platform/emergency-stop",
    );
    let send = async |method: &str, path: &str, body: Option<Value>| {
        let (status, value, _) = call(ctx.app, method, path, Some(ctx.manager), body, &[]).await;
        (status, value)
    };
    let why = json!({ "reason": "Gyanús belépés az ügyfélnél" });
    let name: String = sqlx::query_scalar("SELECT name FROM midas.devices WHERE id = $1")
        .bind(ctx.device)
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    let directory = std::env::temp_dir().join(format!("midas-halt-{}", uuid::Uuid::new_v4()));
    let host = midas_agent_core::restart::Host {
        restarter: Arc::new(Machine::default()),
        journal: Arc::new(Journal::open(directory).unwrap()),
        tenant: ctx.tenant,
        device: ctx.device,
    };
    let generation = uuid::Uuid::new_v4();
    let broker = Arc::new(super::remote_transport::Broker::new(generation));
    let mut agent = settings(ctx, echo);
    agent.restarts = Some(host);
    agent
        .capabilities
        .push(midas_protocol::sessions::CAPABILITY.into());
    agent.remote = Some(
        midas_agent_core::remote::transport::Backend::new(ctx.tenant, ctx.device, broker.clone())
            .unwrap(),
    );
    agent.sessions = Some(midas_agent_core::sessions::Probe::new(Arc::new(
        move || {
            Some(vec![midas_protocol::sessions::OsSession {
                id: 2,
                generation: generation.as_bytes().to_vec(),
                presence: midas_protocol::sessions::Presence::Vacant as i32,
                station: "Console".into(),
                console: true,
                ..Default::default()
            }])
        },
    )));
    let agent = start_agent(agent);
    let mut view = Value::Null;
    for _ in 0..200 {
        let (status, found) = send("POST", &format!("{device}/remote-sessions"), None).await;
        if status == StatusCode::OK {
            view = found;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let before: (String, String, bool, Option<i64>, Option<i64>, bool) = sqlx::query_as("SELECT d.kind, d.platform, d.unattended_enabled, d.unattended_window_start, d.unattended_window_end, t.unattended_enabled FROM midas.devices d JOIN midas.tenants t ON t.id = d.tenant_id WHERE d.id = $1")
        .bind(ctx.device).fetch_one(&mut *admin).await.unwrap();
    sqlx::query("UPDATE midas.tenants SET unattended_enabled = true WHERE id = $1")
        .bind(ctx.tenant)
        .execute(&mut *admin)
        .await
        .unwrap();
    sqlx::query("UPDATE midas.devices SET kind = 'server', platform = 'windows', unattended_enabled = true, unattended_window_start = floor(extract(epoch FROM clock_timestamp()))::bigint - 60, unattended_window_end = floor(extract(epoch FROM clock_timestamp()))::bigint + 600 WHERE id = $1")
        .bind(ctx.device).execute(&mut *admin).await.unwrap();
    let remote = json!({
        "mode": "administrative", "uac": true, "reason": "Vészleállítási próba",
        "session": view["sessions"][0]["selection"],
    });
    let (status, session) = send(
        "POST",
        &format!("{device}/unattended-requests"),
        Some(remote.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    assert!(broker.allowed());
    let session = format!(
        "{device}/remote-requests/{}",
        session["id"].as_str().unwrap()
    );
    let (_, offered) = send("GET", &format!("{device}/scripts"), None).await;
    let script = |name: &str| {
        let offered = offered.as_array().unwrap();
        offered.iter().find(|s| s["name"] == name).unwrap()["id"].clone()
    };
    let runs = format!("{device}/script-runs");
    let endless =
        json!({ "script": script("Futás wait"), "version": 1, "parameters": { "Path": "x" } });
    let restart = json!({
        "confirm": name, "warning_seconds": 60, "postponements": 0,
        "outside_window": true, "wait_seconds": 3600,
    });
    let job = json!({
        "script": script("Futás echo"), "version": 1, "parameters": { "Path": "x" },
        "devices": [ctx.device], "every": "once", "zone": "Europe/Budapest",
        "window_seconds": 3600,
    });
    let mut started = Value::Null;
    for _ in 0..200 {
        let (status, run) = send("POST", &runs, Some(endless.clone())).await;
        if status == StatusCode::ACCEPTED {
            started = run;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let running = format!("{runs}/{}", started["id"].as_str().unwrap());
    let until = async |path: &str, wanted: &str| {
        for _ in 0..400 {
            let view = send("GET", path, None).await.1;
            if view["status"] == wanted {
                return view;
            }
            ctx.enrollment.script_tick().await.unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never became {wanted}: {}", send("GET", path, None).await.1);
    };
    until(&running, "running").await;
    let restarts = format!("{device}/restarts");
    let jobs = format!("{customer}/script-jobs");
    assert_eq!(
        send("POST", &restarts, Some(restart.clone())).await.0,
        StatusCode::ACCEPTED
    );
    let (status, waiting) = send("POST", &jobs, Some(job.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{waiting}");
    ctx.enrollment.script_tick().await.unwrap();

    let (status, _, _) = call(
        ctx.app,
        "POST",
        &stop,
        Some(ctx.outsider),
        Some(why.clone()),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        send("POST", platform, Some(why.clone())).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send("POST", &stop, Some(json!({ "reason": " " }))).await.0,
        StatusCode::BAD_REQUEST
    );
    // Stopping has to be quick, so an older sign-in is enough; lifting asks for a fresh one.
    let age = async |admin: &mut PgConnection, minutes: i32| {
        sqlx::query("UPDATE midas.browser_sessions SET authenticated_at = clock_timestamp() - make_interval(mins => $1)")
            .bind(minutes).execute(admin).await.unwrap();
    };
    age(admin, 20).await;
    let (status, ended) = send("POST", &stop, Some(why.clone())).await;
    assert_eq!(status, StatusCode::OK, "{ended}");
    assert_eq!(
        ended,
        json!({ "remote": 1, "terminals": 0, "scripts": 1, "restarts": 1, "joins": 0 })
    );
    assert_eq!(
        send("POST", &stop, Some(why.clone())).await.0,
        StatusCode::CONFLICT
    );
    broker.stopped().await;
    assert_eq!(send("GET", &session, None).await.1["state"], "ended");
    until(&running, "cancelled").await;
    let latest = send("GET", &restarts, None).await.1[0].clone();
    assert_eq!(
        (&latest["status"], &latest["reason"]),
        (&json!("cancelled"), &json!("halted"))
    );
    let (_, stops) = send("GET", &stop, None).await;
    assert_eq!(stops["tenant"]["reason"], why["reason"]);
    assert_eq!(stops["platform"], Value::Null);
    age(admin, 0).await;
    let unattended = format!("{device}/unattended-requests");
    for (path, body) in [
        (&runs, &endless),
        (&restarts, &restart),
        (&jobs, &job),
        (&unattended, &remote),
    ] {
        let (status, answer) = send("POST", path, Some(body.clone())).await;
        assert_eq!(status, StatusCode::LOCKED, "{path}: {answer}");
        assert_eq!(answer["error"], "emergency_stop");
    }
    // The device is back on a new connection, and its scheduled work waits.
    let ran = echo.ran.lock().unwrap().len();
    let scheduled = async || {
        let (_, listed) = send("GET", &runs, None).await;
        let listed = listed.as_array().unwrap().clone();
        listed
            .into_iter()
            .find(|run| run["job_id"] == waiting["id"])
            .unwrap()
    };
    for _ in 0..40 {
        ctx.enrollment.script_tick().await.unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let run = scheduled().await;
    assert_eq!(
        (&run["status"], &run["reason"]),
        (&json!("waiting"), &json!("halted"))
    );
    assert_eq!(echo.ran.lock().unwrap().len(), ran);
    // A restart of the server finds the stop in the database.
    ctx.enrollment.load_halt().await.unwrap();

    age(admin, 20).await;
    let (status, answer) = send("DELETE", &stop, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["error"], "fresh_passkey_required");
    age(admin, 0).await;
    assert_eq!(send("DELETE", &stop, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send("DELETE", &stop, None).await.0, StatusCode::CONFLICT);
    let done = format!("{runs}/{}", run["id"].as_str().unwrap());
    until(&done, "exited").await;

    // The whole platform: only its administrators, and it holds for every customer.
    let administer = async |admin: &mut PgConnection, on: bool| {
        sqlx::query("UPDATE midas.operators o SET platform_admin = $2 FROM midas.tenant_memberships m WHERE m.operator_id = o.id AND m.tenant_id = $1")
            .bind(ctx.tenant).bind(on).execute(admin).await.unwrap();
    };
    administer(admin, true).await;
    assert_eq!(
        send("POST", platform, Some(why.clone())).await.0,
        StatusCode::OK
    );
    assert_eq!(
        send("POST", &runs, Some(endless.clone())).await.0,
        StatusCode::LOCKED
    );
    for path in [stop.as_str(), platform] {
        let (_, stops) = send("GET", path, None).await;
        assert_eq!(stops["tenant"], Value::Null);
        assert_eq!(stops["platform"]["reason"], why["reason"]);
    }
    assert_eq!(
        send("DELETE", platform, None).await.0,
        StatusCode::NO_CONTENT
    );
    administer(admin, false).await;
    let recorded: Vec<(String, String)> = sqlx::query_as("SELECT action, details->>'scope' FROM (SELECT * FROM midas.tenant_audit WHERE tenant_id = $1 UNION ALL SELECT * FROM (SELECT tenant_id, sequence, occurred_at, action, outcome, actor_operator_id, actor_session_id, subject_operator_id, device_id, source, details, previous_hash, hash FROM midas.platform_audit) p) a WHERE action LIKE 'emergency.%' ORDER BY occurred_at")
        .bind(ctx.tenant).fetch_all(&mut *admin).await.unwrap();
    let kinds: Vec<_> = recorded
        .iter()
        .map(|(action, scope)| (action.as_str(), scope.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("emergency.stop", "tenant"),
            ("emergency.lift", "tenant"),
            ("emergency.stop", "platform"),
            ("emergency.lift", "platform"),
        ]
    );
    agent.cut().await;
    sqlx::query("UPDATE midas.devices SET kind = $2, platform = $3, unattended_enabled = $4, unattended_window_start = $5, unattended_window_end = $6 WHERE id = $1")
        .bind(ctx.device).bind(before.0).bind(before.1).bind(before.2).bind(before.3).bind(before.4)
        .execute(&mut *admin).await.unwrap();
    sqlx::query("UPDATE midas.tenants SET unattended_enabled = $2 WHERE id = $1")
        .bind(ctx.tenant)
        .bind(before.5)
        .execute(&mut *admin)
        .await
        .unwrap();
}
