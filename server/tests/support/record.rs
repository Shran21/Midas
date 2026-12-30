//! The record of a trial against two days whose outages and measurements are known.

use midas_server::{
    database::driver as sqlx,
    install::report::{Record, day, report_sql},
};
use sqlx::PgConnection;
use sqlx_core::sql_str::AssertSqlSafe;
use uuid::Uuid;

async fn run(admin: &mut PgConnection, sql: String) {
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(admin)
        .await
        .unwrap();
}

async fn read(admin: &mut PgConnection, tenant: Uuid, from: &str, days: u16) -> Record {
    let sql = report_sql(tenant, day(from).unwrap(), days);
    let text: String = sqlx::query_scalar(AssertSqlSafe(sql))
        .fetch_one(admin)
        .await
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

pub async fn verify(admin: &mut PgConnection) {
    let [tenant, other, known, silent, late, never] = std::array::from_fn(|_| Uuid::new_v4());
    // Two days that are over, in a zone where every day has 24 hours.
    run(admin, "SET TimeZone = 'UTC'".into()).await;
    let from: String = sqlx::query_scalar("SELECT (current_date - 3)::text")
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    run(admin, format!("
INSERT INTO midas.tenants (id, name) VALUES ('{tenant}', 'Record'), ('{other}', 'Other');
INSERT INTO midas.devices (tenant_id, id, name, kind, platform, agent_version) VALUES
    ('{tenant}', '{known}', 'a-known', 'server', 'linux', '0.4.0'), ('{tenant}', '{silent}', 'b-silent', 'workstation', 'windows', NULL),
    ('{tenant}', '{late}', 'c-late', 'workstation', 'windows', NULL), ('{tenant}', '{never}', 'd-never', 'workstation', 'windows', NULL),
    ('{other}', '{other}', 'foreign', 'server', 'linux', NULL);
INSERT INTO midas.device_connectivity (tenant_id, device_id, at, online)
    SELECT t::uuid, d::uuid, '{from}'::timestamptz + make_interval(mins => m), o FROM (VALUES
        ('{tenant}', '{known}', -7200, true), ('{tenant}', '{known}', 600, false), ('{tenant}', '{known}', 665, true),
        ('{tenant}', '{known}', 1430, false), ('{tenant}', '{known}', 1450, true),
        ('{tenant}', '{known}', 1800, false), ('{tenant}', '{known}', 1803, true),
        ('{tenant}', '{known}', 3000, false),
        ('{tenant}', '{silent}', -3000, true), ('{tenant}', '{silent}', -1440, false),
        ('{tenant}', '{late}', 1440, true), ('{other}', '{other}', 60, false)) v (t, d, m, o);
INSERT INTO midas.device_metrics_hourly (tenant_id, device_id, hour, samples, cpu_avg_permille, cpu_max_permille, memory_used_avg, memory_used_max, memory_total, disk_used_max, disk_total, net_rx, net_tx)
    SELECT '{tenant}', '{known}', '{from}'::timestamptz + make_interval(hours => h), 60, 1, 1, 1, 1, 1, 1, 1, 0, 0 FROM generate_series(-1, 23) h;
INSERT INTO midas.device_metrics (tenant_id, device_id, at, cpu_permille, memory_used, memory_total, disk_used, disk_total, net_rx, net_tx)
    SELECT '{tenant}', '{known}', '{from}'::timestamptz + make_interval(mins => m), 1, 1, 1, 1, 1, 0, 0
    FROM (SELECT generate_series(60, 69) UNION ALL SELECT generate_series(1500, 1509)) x (m);
INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary, opened_at, resolved_at) VALUES
    ('{tenant}', gen_random_uuid(), '{known}', 'disk.full', 'warning', 'Full', '{from}'::timestamptz + interval '1 hour', NULL),
    ('{tenant}', gen_random_uuid(), '{known}', 'device.offline', 'warning', 'Off', '{from}'::timestamptz + interval '10 hours', '{from}'::timestamptz + interval '11 hours'),
    ('{tenant}', gen_random_uuid(), '{known}', 'services.down', 'warning', 'Old', '{from}'::timestamptz - interval '10 hours', '{from}'::timestamptz - interval '1 hour');
INSERT INTO midas.patch_runs (tenant_id, id, device_id, status, created_at) VALUES
    ('{tenant}', gen_random_uuid(), '{known}', 'failed', '{from}'::timestamptz + interval '5 hours'),
    ('{tenant}', gen_random_uuid(), '{known}', 'done', '{from}'::timestamptz + interval '6 hours');
")).await;

    let record = read(admin, tenant, &from, 2).await;
    assert_eq!((record.customer.as_str(), record.hours), ("Record", 48));
    let names: Vec<_> = record.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["a-known", "b-silent", "c-late", "d-never"]);
    let [first, second, third, fourth] = record.devices.as_slice() else {
        panic!("four devices");
    };
    // Outages of 65 and 20 minutes, the second across midnight, and one too short to be listed.
    let lengths: Vec<_> = first.outages.iter().map(|o| (o.minutes, o.over)).collect();
    assert_eq!(lengths, [(65, true), (20, true)]);
    let online = 100.0 * f64::from(2880 - 65 - 20 - 3) / 2880.0;
    assert!((first.online_percent.unwrap() - online).abs() < 0.001);
    assert_eq!(
        (first.expected_minutes, first.measured_minutes),
        (2880, 1450)
    );
    assert_eq!(
        (first.alerts, first.alerts_open, first.failed_runs),
        (2, 1, 1)
    );
    assert_eq!(second.online_percent, Some(0.0));
    let lengths: Vec<_> = second.outages.iter().map(|o| (o.minutes, o.over)).collect();
    assert_eq!(lengths, [(2880, false)]);
    // The time before its first sign of life is not held against a device.
    assert_eq!(
        (third.online_percent, third.expected_minutes),
        (Some(100.0), 1440)
    );
    assert_eq!(
        (fourth.online_percent, fourth.since.as_deref()),
        (None, None)
    );

    let tomorrow: String = sqlx::query_scalar("SELECT (current_date + 1)::text")
        .fetch_one(&mut *admin)
        .await
        .unwrap();
    assert_eq!(read(admin, tenant, &tomorrow, 7).await.hours, 0);
    run(admin, "RESET TimeZone".into()).await;
}
