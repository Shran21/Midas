//! Reports for a customer about its own devices: made when somebody asks, or sent every week or
//! month. Nothing is kept but the fact; the file is made anew from what the server knows.

mod pdf;
mod schedule;

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use schedule::{NewSchedule, ReportDelivery, ScheduleView, Schedules};

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::Enrollment,
    install::report::{Language, MOST_DAYS, Record, day, report_sql},
};

type Result<T> = std::result::Result<T, AccessError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Pdf,
    Csv,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportRequest {
    /// The first day, such as `2027-01-01`.
    pub from: String,
    pub days: u16,
    /// An IANA time zone, in which days begin and times are written.
    pub zone: String,
    pub language: String,
    pub format: Format,
}

pub struct Report {
    pub name: String,
    pub format: Format,
    pub bytes: Vec<u8>,
}

/// What was done for the customer in the time of the report.
#[derive(Debug, Deserialize)]
pub struct Work {
    pub sessions: i64,
    pub quick: i64,
    pub recordings: i64,
    pub scripts: i64,
    pub updates: i64,
    pub restarts: i64,
    pub warnings: i64,
    pub criticals: i64,
    pub open: i64,
    /// Alerts by cause, the most frequent first.
    pub causes: Vec<(String, i64)>,
    /// Updates each device lacks now.
    pub missing: Vec<(Uuid, i64)>,
}

pub(crate) fn language(text: &str) -> Result<Language> {
    match text {
        "hu" => Ok(Language::Hungarian),
        "en" => Ok(Language::English),
        _ => Err(AccessError::InvalidInput),
    }
}

fn work_sql(tenant: Uuid, from: time::Date, days: u16) -> String {
    format!(
        "WITH span AS (SELECT a, a + interval '{days} days' AS b FROM (SELECT '{from}'::timestamp::timestamptz AS a) asked)
SELECT json_build_object(
    'sessions', (SELECT count(*) FROM midas.tenant_audit e WHERE e.tenant_id = '{tenant}' AND e.action = 'remote.session_end' AND e.occurred_at >= s.a AND e.occurred_at < s.b),
    'quick', (SELECT count(*) FROM midas.tenant_audit e WHERE e.tenant_id = '{tenant}' AND e.action = 'quick.claim' AND e.outcome = 'success' AND e.occurred_at >= s.a AND e.occurred_at < s.b),
    'recordings', (SELECT count(*) FROM midas.tenant_audit e WHERE e.tenant_id = '{tenant}' AND e.action = 'recording.start' AND e.occurred_at >= s.a AND e.occurred_at < s.b),
    'scripts', (SELECT count(*) FROM midas.script_runs r WHERE r.tenant_id = '{tenant}' AND r.finished_at >= s.a AND r.finished_at < s.b),
    'updates', (SELECT count(*) FROM midas.patch_runs r WHERE r.tenant_id = '{tenant}' AND r.finished_at >= s.a AND r.finished_at < s.b),
    'restarts', (SELECT count(*) FROM midas.device_restarts r WHERE r.tenant_id = '{tenant}' AND r.finished_at >= s.a AND r.finished_at < s.b),
    'warnings', (SELECT count(*) FROM midas.alerts a WHERE a.tenant_id = '{tenant}' AND a.severity = 'warning' AND a.opened_at >= s.a AND a.opened_at < s.b),
    'criticals', (SELECT count(*) FROM midas.alerts a WHERE a.tenant_id = '{tenant}' AND a.severity = 'critical' AND a.opened_at >= s.a AND a.opened_at < s.b),
    'open', (SELECT count(*) FROM midas.alerts a WHERE a.tenant_id = '{tenant}' AND a.opened_at < s.b AND (a.resolved_at IS NULL OR a.resolved_at >= s.b)),
    'causes', coalesce((SELECT json_agg(json_build_array(c.kind, c.n) ORDER BY c.n DESC, c.kind) FROM (SELECT a.kind, count(*) AS n FROM midas.alerts a WHERE a.tenant_id = '{tenant}' AND a.opened_at >= s.a AND a.opened_at < s.b GROUP BY a.kind) c), '[]'),
    'missing', coalesce((SELECT json_agg(json_build_array(d.id, p.n)) FROM (SELECT device_id, count(*) AS n FROM midas.device_patches WHERE tenant_id = '{tenant}' GROUP BY device_id) p JOIN midas.devices d ON d.id = p.device_id WHERE d.enrollment = 'active'), '[]')
)::text FROM span s"
    )
}

/// A field that no spreadsheet takes for a formula.
fn field(text: &str, separator: char) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let guarded = match line.starts_with(['=', '+', '-', '@']) {
        true => format!("'{line}"),
        false => line,
    };
    match guarded.contains([separator, '"']) {
        true => format!("\"{}\"", guarded.replace('"', "\"\"")),
        false => guarded,
    }
}

/// One line for each device, in the way spreadsheets of the language expect it.
fn csv(record: &Record, work: &Work, language: Language) -> Vec<u8> {
    let hungarian = language == Language::Hungarian;
    let separator = if hungarian { ';' } else { ',' };
    let heads: [&str; 10] = if hungarian {
        [
            "Gép",
            "Fajta",
            "Rendszer",
            "Agent",
            "Állapot",
            "Elérhető (%)",
            "Kiesések",
            "Riasztások",
            "Sikertelen futások",
            "Hiányzó frissítések",
        ]
    } else {
        [
            "Device",
            "Kind",
            "System",
            "Agent",
            "State",
            "Reachable (%)",
            "Outages",
            "Alerts",
            "Failed runs",
            "Missing updates",
        ]
    };
    // The mark tells spreadsheets that the text is UTF-8.
    let mut text = String::from("\u{feff}");
    let mut line = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|cell| field(cell, separator)).collect();
        let _ = write!(text, "{}\r\n", cells.join(&separator.to_string()));
    };
    line(&heads.map(str::to_owned));
    for device in &record.devices {
        let missing = work
            .missing
            .iter()
            .find(|(id, _)| *id == device.id)
            .map_or(0, |(_, count)| *count);
        let percent = device.online_percent.map_or(String::new(), |percent| {
            let text = format!("{percent:.2}");
            if hungarian {
                text.replace('.', ",")
            } else {
                text
            }
        });
        line(&[
            device.name.clone(),
            device.kind.clone(),
            device.os.clone().unwrap_or_else(|| device.platform.clone()),
            device.agent_version.clone().unwrap_or_default(),
            device.enrollment.clone(),
            percent,
            device.outages.len().to_string(),
            device.alerts.to_string(),
            device.failed_runs.to_string(),
            missing.to_string(),
        ]);
    }
    text.into_bytes()
}

impl Enrollment {
    /// Only what belongs to `tenant`: the queries name it, and the transaction sees nothing else.
    pub(crate) async fn compose(
        &self,
        tenant: Uuid,
        (from, days, zone): (time::Date, u16, &str),
        language: Language,
        format: Format,
    ) -> Result<Report> {
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        if !crate::maintenance::zone_known(&mut tx, zone).await? {
            return Err(AccessError::InvalidInput);
        }
        sqlx::query("SELECT set_config('TimeZone', $1, true)")
            .bind(zone)
            .execute(&mut *tx)
            .await?;
        // Only an identifier, a date and a number are written into these.
        let record: String = sqlx::query_scalar(sqlx_core::sql_str::AssertSqlSafe(report_sql(
            tenant, from, days,
        )))
        .fetch_one(&mut *tx)
        .await?;
        let work: String = sqlx::query_scalar(sqlx_core::sql_str::AssertSqlSafe(work_sql(
            tenant, from, days,
        )))
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        let unreadable = |error: serde_json::Error| {
            tracing::error!(%error, "a report could not be read");
            AccessError::Unavailable
        };
        let record: Record = serde_json::from_str(&record).map_err(unreadable)?;
        let work: Work = serde_json::from_str(&work).map_err(unreadable)?;
        if record.hours == 0 {
            // The time asked for has not begun.
            return Err(AccessError::InvalidInput);
        }
        let name = format!(
            "midas-{from}-{days}.{}",
            match format {
                Format::Pdf => "pdf",
                Format::Csv => "csv",
            }
        );
        let bytes = tokio::task::spawn_blocking(move || match format {
            Format::Pdf => pdf::write(&record, &work, language),
            Format::Csv => Ok(csv(&record, &work, language)),
        })
        .await
        .map_err(|_| AccessError::Unavailable)?
        .map_err(|error| {
            tracing::error!(error, "a report could not be written");
            AccessError::Unavailable
        })?;
        Ok(Report {
            name,
            format,
            bytes,
        })
    }

    pub async fn make_report(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        request: &ReportRequest,
    ) -> Result<Report> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ReportRead, false)
            .await?;
        let from = day(&request.from).map_err(|_| AccessError::InvalidInput)?;
        let report = self
            .compose(
                tenant,
                (from, request.days, &request.zone),
                language(&request.language)?,
                request.format,
            )
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let mut event = Event::new(
            Action::ReportMake,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("from", request.from.as_str())
        .detail("days", request.days)
        .detail("name", report.name.as_str());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(report)
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub fn record(devices: usize) -> Record {
        let list: Vec<serde_json::Value> = (0..devices)
            .map(|at| {
                serde_json::json!({
                    "name": match at {
                        0 => "ŰRHAJÓ-ő".to_owned(),
                        1 => "=cmd|calc".to_owned(),
                        2 => "日本 🙂 \u{7}".to_owned(),
                        3 => "nagyon-hosszu-gepnev-".repeat(8),
                        _ => format!("PC-{at:03}"),
                    },
                    "id": Uuid::from_u128(at as u128 + 1),
                    "kind": "workstation", "platform": "windows",
                    "os": "Windows 11 Pro 24H2", "agent_version": "0.1.0",
                    "enrollment": "active", "since": "2027-01-01 00:00 +01:00",
                    "online_percent": 99.5 - at as f64 / 100.0,
                    "expected_minutes": 44640, "measured_minutes": 44000,
                    "inventory_at": null, "health_at": null,
                    "alerts": at, "alerts_open": 0, "failed_runs": 0,
                    "outages": [{"since": "2027-01-05 10:00 +01:00",
                        "until": "2027-01-05 11:10 +01:00", "minutes": 70, "over": true}],
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "customer": "Tűzoltó Kft. <b>", "from": "2027-01-01 00:00 +01:00",
            "until": "2027-02-01 00:00 +01:00", "made_at": "2027-02-01 06:00 +01:00",
            "hours": 744, "devices": list,
        }))
        .unwrap()
    }

    pub fn work() -> Work {
        serde_json::from_value(serde_json::json!({
            "sessions": 12, "quick": 1, "recordings": 0, "scripts": 7, "updates": 30,
            "restarts": 4, "warnings": 9, "criticals": 2, "open": 1,
            "causes": [["device.offline", 5], ["health.disk", 4]],
            "missing": [[Uuid::from_u128(1), 3]],
        }))
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_opens_in_a_spreadsheet_and_runs_nothing() {
        let bytes = csv(&samples::record(3), &samples::work(), Language::Hungarian);
        let text = String::from_utf8(bytes).unwrap();
        let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("Gép;Fajta;"));
        assert!(lines[1].starts_with("ŰRHAJÓ-ő;") && lines[1].ends_with(";3"));
        assert!(lines[1].contains(";99,50;"));
        assert!(lines[2].starts_with("'=cmd|calc;"));
        assert_eq!(field("a;\"b\"", ';'), "\"a;\"\"b\"\"\"");
        let english = csv(&samples::record(1), &samples::work(), Language::English);
        assert!(String::from_utf8(english).unwrap().contains(",99.50,"));
    }
}
