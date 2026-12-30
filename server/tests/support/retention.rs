//! What goes when its time is over, what stays, and what is left of a customer who left.

use std::{sync::Arc, time::Duration};

use midas_server::{
    alerts::Mailer,
    checkpoints::{Checkpoints, Evidence, Kind, Signer, Sink, compare},
    database::{Database, driver as sqlx},
    enrollment::{Authority, Enrollment},
    install::customer::{TABLES, delete_sql, export_sql, people_sql},
};
use sqlx::PgConnection;
use sqlx_core::sql_str::AssertSqlSafe;
use uuid::Uuid;

use super::enrollment::authority;

/// Every kind of history ends `AGE` ago; the customer, its device and its script share one number.
const HISTORY: &str = "
INSERT INTO midas.script_jobs (tenant_id, id, script_id, version, parameters, operator_id, starts_at, every, zone, window_seconds, created_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 1, '[]', 'TENANT', clock_timestamp() - interval 'AGE', 'once', 'UTC', 300, clock_timestamp() - interval 'AGE');
INSERT INTO midas.script_job_devices (tenant_id, job_id, device_id) VALUES ('TENANT', 'ENTRY', 'TENANT');
INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary, opened_at, resolved_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 'disk.full', 'warning', 'Full', clock_timestamp() - interval 'AGE', clock_timestamp() - interval 'AGE');
INSERT INTO midas.alert_notifications (tenant_id, id, alert_id, recipient, status) VALUES ('TENANT', 'ENTRY', 'ENTRY', 'a@example.com', 'sent');
INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, operator_id, parameters, status, output, job_id, due_at, expires_at, finished_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 'TENANT', 1, 'TENANT', '[]', 'exited', 'printed', 'ENTRY', clock_timestamp(), clock_timestamp(), clock_timestamp() - interval 'AGE');
INSERT INTO midas.terminals (tenant_id, id, device_id, operator_id, shell, run_as, identity, ending, ended_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 'TENANT', 'cmd', 'service', 'SYSTEM', 'closed', clock_timestamp() - interval 'AGE');
INSERT INTO midas.device_restarts (tenant_id, id, device_id, operator_id, warning_seconds, postponements, outside_window, status, expires_at, finished_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 'TENANT', 60, 0, false, 'returned', clock_timestamp(), clock_timestamp() - interval 'AGE');
INSERT INTO midas.patch_runs (tenant_id, id, device_id, status, finished_at) VALUES ('TENANT', 'ENTRY', 'TENANT', 'done', clock_timestamp() - interval 'AGE');
INSERT INTO midas.domain_checks (tenant_id, id, device_id, connector_revision, domain, unit, name, current_name, ready, items, created_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 1, 'example.com', 'OU=PC', 'PC', 'PC', true, '[]', clock_timestamp() - interval 'AGE');
INSERT INTO midas.domain_joins (tenant_id, id, device_id, connector_id, check_id, operator_id, domain, unit, name, reuse, status, finished_at)
    VALUES ('TENANT', 'ENTRY', 'TENANT', 'TENANT', 'ENTRY', 'TENANT', 'example.com', 'OU=PC', 'PC', false, 'failed', clock_timestamp() - interval 'AGE');
INSERT INTO midas.device_connectivity (tenant_id, device_id, at, online) VALUES ('TENANT', 'TENANT', clock_timestamp() - interval 'AGE', true);
";
const KINDS: [&str; 10] = [
    "script_jobs",
    "script_job_devices",
    "alerts",
    "alert_notifications",
    "script_runs",
    "terminals",
    "device_restarts",
    "patch_runs",
    "domain_checks",
    "domain_joins",
];

async fn run(admin: &mut PgConnection, sql: String) {
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(admin)
        .await
        .unwrap();
}

async fn customer(admin: &mut PgConnection, tenant: Uuid) {
    run(admin, format!("
INSERT INTO midas.tenants (id, name) VALUES ('{tenant}', 'Retention');
INSERT INTO midas.operators (id, login, display_name) VALUES ('{tenant}', 'retention-{tenant}', 'Retention Operator');
INSERT INTO midas.devices (tenant_id, id, name, kind, platform) VALUES ('{tenant}', '{tenant}', 'PC', 'workstation', 'windows');
INSERT INTO midas.scripts (tenant_id, id, name) VALUES ('{tenant}', '{tenant}', 'Script');
INSERT INTO midas.script_versions (tenant_id, script_id, version, language, body, parameters, timeout_seconds, sha256)
    VALUES ('{tenant}', '{tenant}', 1, 'cmd', 'ver', '[]', 60, sha256('ver'));
INSERT INTO midas.alert_channels (tenant_id, id, kind, label, host, sealed)
    VALUES ('{tenant}', '{tenant}', 'teams', 'Team', 'example.com', sha256('a') || sha256('b'));
INSERT INTO midas.tenant_audit (tenant_id, action, outcome, actor_operator_id, details)
    SELECT '{tenant}', 'device.refresh', 'success', '{tenant}', '{{}}' FROM generate_series(1, 3);
")).await;
}

async fn history(admin: &mut PgConnection, tenant: Uuid, age: &str) -> Uuid {
    let entry = Uuid::new_v4();
    let sql = HISTORY
        .replace("TENANT", &tenant.to_string())
        .replace("ENTRY", &entry.to_string())
        .replace("AGE", age);
    run(admin, sql).await;
    entry
}

async fn rows(admin: &mut PgConnection, table: &str, tenant: Uuid) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM midas.{table} WHERE tenant_id = '{tenant}'"
    )))
    .fetch_one(admin)
    .await
    .unwrap()
}

async fn output(admin: &mut PgConnection, run: Uuid) -> (String, bool) {
    sqlx::query_as("SELECT output, output_removed FROM midas.script_runs WHERE id = $1")
        .bind(run)
        .fetch_one(admin)
        .await
        .unwrap()
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let (ca, _, key) = authority("Retention agent CA");
    let enrollment = Enrollment::new(database, Authority::from_pem(&ca.pem(), &key).unwrap());
    let [short, usual] = [Uuid::new_v4(), Uuid::new_v4()];
    for tenant in [short, usual] {
        customer(admin, tenant).await;
        history(admin, tenant, "400 days").await;
    }
    run(admin, format!("INSERT INTO midas.policy_values (tenant_id, level, scope_id, key, value, updated_by) VALUES ('{short}', 'tenant', '{short}', 'retention.history_days', 30, '{short}'), ('{short}', 'tenant', '{short}', 'retention.output_days', 2, '{short}')")).await;
    let mut kept = Vec::new();
    for tenant in [short, usual] {
        for age in ["40 days", "20 days", "1 day"] {
            kept.push(history(admin, tenant, age).await);
        }
        // What is still going on has no end that could be long ago.
        run(admin, format!("
INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, parameters, created_at) VALUES ('{tenant}', gen_random_uuid(), '{tenant}', '{tenant}', 1, '[]', clock_timestamp() - interval '900 days');
INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary, opened_at) VALUES ('{tenant}', '{tenant}', '{tenant}', 'health.cpu', 'warning', 'Busy', clock_timestamp() - interval '900 days');
INSERT INTO midas.remediations (tenant_id, id, alert_kind, severity, level, scope_id, script_id, version, parameters, operator_id, delay_seconds, max_runs, pause_seconds, hourly, outside_window) VALUES ('{tenant}', '{tenant}', 'health.cpu', 'warning', 'tenant', '{tenant}', '{tenant}', 1, '[]', '{tenant}', 0, 3, 600, 1, true);
INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, parameters, status, remediation_id, alert_id, due_at, expires_at, finished_at) VALUES ('{tenant}', gen_random_uuid(), '{tenant}', '{tenant}', 1, '[]', 'exited', '{tenant}', '{tenant}', clock_timestamp(), clock_timestamp(), clock_timestamp() - interval '800 days');
INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, parameters, status, settled, output, finished_at) VALUES ('{tenant}', gen_random_uuid(), '{tenant}', '{tenant}', 1, '[]', 'lost', false, 'part', clock_timestamp() - interval '800 days');
")).await;
    }

    enrollment.retain().await.unwrap();
    enrollment.retain().await.unwrap();
    for table in KINDS {
        // The waiting run and the one an open alert caused; the open alert itself.
        let open = match table {
            "script_runs" => 2,
            "alerts" => 1,
            _ => 0,
        };
        assert_eq!(rows(admin, table, short).await, 2 + open, "{table}");
        assert_eq!(rows(admin, table, usual).await, 3 + open, "{table}");
    }
    assert_eq!(rows(admin, "device_connectivity", short).await, 2);
    assert_eq!(rows(admin, "tenant_audit", short).await, 3);
    let gone = (String::new(), true);
    let there = ("printed".to_owned(), false);
    let expected = [
        None,
        Some(&gone),
        Some(&there),
        Some(&gone),
        Some(&there),
        Some(&there),
    ];
    for (run, expected) in kept.iter().zip(expected) {
        if let Some(expected) = expected {
            assert_eq!(output(admin, *run).await, *expected);
        }
    }

    // A device that has been silent for years still says since when.
    run(admin, format!("DELETE FROM midas.device_connectivity WHERE tenant_id = '{short}'; INSERT INTO midas.device_connectivity (tenant_id, device_id, at, online) SELECT '{short}', '{short}', clock_timestamp() - make_interval(days => n), n = 900 FROM unnest(ARRAY[900, 800]) n")).await;
    enrollment.retain().await.unwrap();
    let last: Vec<bool> =
        sqlx::query_scalar("SELECT online FROM midas.device_connectivity WHERE tenant_id = $1")
            .bind(short)
            .fetch_all(&mut *admin)
            .await
            .unwrap();
    assert_eq!(last, [false]);

    // Only what described a device that is no longer managed goes, and only in time.
    for (tenant, days) in [(short, 40), (usual, 300)] {
        run(admin, format!("UPDATE midas.devices SET enrollment = 'revoked', decided_at = clock_timestamp() - make_interval(days => {days}) WHERE tenant_id = '{tenant}'; INSERT INTO midas.device_inventory (tenant_id, device_id, kind, key, value, generation) VALUES ('{tenant}', '{tenant}', 'admin', 'PC/owner', '', 1);")).await;
    }
    enrollment.retain().await.unwrap();
    assert_eq!(rows(admin, "device_inventory", short).await, 0);
    assert_eq!(rows(admin, "device_inventory", usual).await, 1);
    assert_eq!(rows(admin, "devices", short).await, 1);

    departures(database, admin, short, usual).await;
}

/// `left` leaves in order; somebody shortened the log of `cut` before covering it up the same way.
async fn departures(database: &Database, admin: &mut PgConnection, left: Uuid, cut: Uuid) {
    let folder = std::env::temp_dir().join(format!("midas-departure-{}", Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let signer = Signer::new(&[7; 32]).unwrap();
    let auditor = signer.public_key();
    let checkpoints = Checkpoints::new(
        database,
        signer,
        "https://midas.example".into(),
        Duration::ZERO,
        vec![Sink::Folder(folder.clone())],
        Arc::new(Mailer::Disabled),
    );
    checkpoints.tick().await.unwrap();

    let tables: Vec<String> = sqlx::query_scalar(TABLES)
        .fetch_all(&mut *admin)
        .await
        .unwrap();
    assert!(tables.len() > 30 && !tables.contains(&"platform_audit".to_owned()));
    let mut exported = Vec::new();
    for sql in std::iter::once(export_sql(left, "tenants"))
        .chain([people_sql(left)])
        .chain(tables.iter().map(|table| export_sql(left, table)))
    {
        let lines: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_all(&mut *admin)
            .await
            .unwrap();
        exported.extend(lines);
    }
    let count = |table: &str| {
        let head = format!("{{\"table\" : \"{table}\"");
        exported
            .iter()
            .filter(|line| line.starts_with(&head))
            .count()
    };
    assert_eq!(
        [
            count("tenants"),
            count("operators"),
            count("devices"),
            count("tenant_audit")
        ],
        [1, 1, 1, 3]
    );
    assert!(
        exported
            .iter()
            .any(|line| line.contains("Retention Operator"))
    );
    assert!(!exported.iter().any(|line| line.contains("sealed\"")));
    assert!(!exported.iter().any(|line| line.contains(&cut.to_string())));

    let devices = rows(admin, "devices", cut).await;
    run(admin, delete_sql(left, &tables)).await;
    assert_eq!(rows(admin, "devices", cut).await, devices);
    let everywhere: Vec<String> = sqlx::query_scalar("SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = 'midas' AND c.relkind IN ('r', 'p') AND c.relname NOT IN ('platform_audit', 'audit_checkpoints', 'operators')")
        .fetch_all(&mut *admin).await.unwrap();
    for table in everywhere {
        let mentions: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT count(*) FROM midas.{table} t WHERE to_jsonb(t)::text LIKE '%{left}%'"
        )))
        .fetch_one(&mut *admin)
        .await
        .unwrap();
        assert_eq!(mentions, 0, "{table}");
    }

    run(admin, format!("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM midas.tenant_audit WHERE tenant_id = '{cut}' AND sequence > 1; COMMIT;")).await;
    run(admin, delete_sql(cut, &tables)).await;

    let files = std::fs::read_dir(&folder).unwrap().map(|entry| {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        (name, std::fs::read(entry.path()).unwrap())
    });
    let evidence = Evidence::read(files, &auditor).unwrap();
    let report = compare(database, &evidence).await.unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    let departed: Vec<_> = report
        .departures
        .iter()
        .map(|departure| (departure.tenant, departure.entries))
        .collect();
    assert_eq!(departed, [(left, 3)]);
    let found = |tenant: Uuid| {
        report
            .findings
            .iter()
            .find(|finding| finding.chain == tenant.to_string())
            .map(|finding| (finding.kind, finding.to))
    };
    assert_eq!(found(left), None);
    assert_eq!(found(cut), Some((Kind::Removed, 3)));
    // The log's own rules are in force again.
    let refused = sqlx::query("DELETE FROM midas.platform_audit")
        .execute(&mut *admin)
        .await
        .unwrap_err();
    assert_eq!(
        refused.as_database_error().unwrap().code().unwrap(),
        "42501"
    );
}
