//! What the server knows about the devices of a customer over some days, as a record to be
//! completed and signed: for the week with the test devices and for the pilot.

use std::fmt::Write;

use serde::Deserialize;
use time::{Date, macros::format_description};
use uuid::Uuid;

use super::{Access, Layout, Result, files, step, system};

/// Shorter ones are restarts and changes of network.
const OUTAGE_MINUTES: u32 = 5;
const LISTED_OUTAGES: u32 = 100;
/// The minute samples that show a longer time are kept as hours for thirteen months.
pub const MOST_DAYS: u16 = 92;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Hungarian,
    English,
}

#[derive(Debug, Deserialize)]
pub struct Outage {
    pub since: String,
    pub until: String,
    pub minutes: i64,
    pub over: bool,
}

#[derive(Debug, Deserialize)]
pub struct Device {
    #[serde(default)]
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub platform: String,
    pub os: Option<String>,
    pub agent_version: Option<String>,
    pub enrollment: String,
    /// Nothing for a device that never connected.
    pub since: Option<String>,
    pub online_percent: Option<f64>,
    pub expected_minutes: i64,
    pub measured_minutes: i64,
    pub inventory_at: Option<String>,
    pub health_at: Option<String>,
    pub alerts: i64,
    pub alerts_open: i64,
    pub failed_runs: i64,
    pub outages: Vec<Outage>,
}

#[derive(Debug, Deserialize)]
pub struct Record {
    pub customer: String,
    pub from: String,
    pub until: String,
    pub made_at: String,
    /// Whole hours that have passed of the time asked for.
    pub hours: i64,
    pub devices: Vec<Device>,
}

/// Stretches with one state each follow from the changes that were noted; the time before a
/// device's first sign of life does not count.
pub fn report_sql(tenant: Uuid, from: Date, days: u16) -> String {
    format!(
        "WITH span AS (
    SELECT a, greatest(a, least(a + interval '{days} days', date_trunc('hour', clock_timestamp()))) AS b
    FROM (SELECT '{from}'::timestamp::timestamptz AS a) asked
), stretch AS (
    SELECT * FROM (
        SELECT c.device_id, c.online, greatest(c.at, s.a) AS since,
            least(coalesce(lead(c.at) OVER (PARTITION BY c.device_id ORDER BY c.at), s.b), s.b) AS until, s.b
        FROM midas.device_connectivity c, span s WHERE c.tenant_id = '{tenant}' AND c.at < s.b
    ) clipped WHERE until > since
), linked AS (
    SELECT device_id, min(since) AS since,
        100 * coalesce(sum(extract(epoch FROM until - since)) FILTER (WHERE online), 0) / sum(extract(epoch FROM until - since)) AS online_percent,
        round(sum(extract(epoch FROM until - since)) / 60)::bigint AS expected
    FROM stretch GROUP BY device_id
), measured AS (
    SELECT x.device_id, sum(x.samples)::bigint AS samples FROM (
        SELECT h.device_id, h.hour, h.samples FROM midas.device_metrics_hourly h, span s
            WHERE h.tenant_id = '{tenant}' AND h.hour >= s.a AND h.hour < s.b
        UNION ALL
        SELECT m.device_id, date_trunc('hour', m.at), count(*) FROM midas.device_metrics m, span s
            WHERE m.tenant_id = '{tenant}' AND m.at >= s.a AND m.at < s.b AND NOT EXISTS (
                SELECT 1 FROM midas.device_metrics_hourly h WHERE h.tenant_id = m.tenant_id
                    AND h.device_id = m.device_id AND h.hour = date_trunc('hour', m.at))
            GROUP BY 1, 2
    ) x GROUP BY x.device_id
)
SELECT json_build_object(
    'customer', (SELECT name FROM midas.tenants WHERE id = '{tenant}'),
    'from', {from_text}, 'until', {until_text}, 'made_at', {made_text},
    'hours', floor(extract(epoch FROM s.b - s.a) / 3600)::bigint,
    'devices', coalesce((SELECT json_agg(json_build_object(
        'id', d.id, 'name', d.name, 'kind', d.kind, 'platform', d.platform,
        'os', (SELECT i.value FROM midas.device_inventory i WHERE i.tenant_id = d.tenant_id AND i.device_id = d.id AND i.kind = 'os' AND i.key IN ('long_version', 'name') ORDER BY i.key = 'long_version' DESC LIMIT 1),
        'agent_version', d.agent_version, 'enrollment', d.enrollment,
        'since', {since_text}, 'online_percent', l.online_percent,
        'expected_minutes', coalesce(l.expected, 0),
        'measured_minutes', least(coalesce(m.samples, 0), coalesce(l.expected, 0)),
        'inventory_at', {inventory_text}, 'health_at', {health_text},
        'alerts', (SELECT count(*) FROM midas.alerts a WHERE a.tenant_id = d.tenant_id AND a.device_id = d.id AND a.opened_at >= s.a AND a.opened_at < s.b),
        'alerts_open', (SELECT count(*) FROM midas.alerts a WHERE a.tenant_id = d.tenant_id AND a.device_id = d.id AND a.opened_at < s.b AND (a.resolved_at IS NULL OR a.resolved_at >= s.b)),
        'failed_runs', (SELECT count(*) FROM midas.script_runs r WHERE r.tenant_id = d.tenant_id AND r.device_id = d.id AND r.created_at >= s.a AND r.created_at < s.b AND (r.status IN ('timed_out', 'refused', 'lost') OR r.status = 'exited' AND r.exit_code <> 0))
            + (SELECT count(*) FROM midas.patch_runs r WHERE r.tenant_id = d.tenant_id AND r.device_id = d.id AND r.created_at >= s.a AND r.created_at < s.b AND r.status IN ('failed', 'refused')),
        'outages', coalesce((SELECT json_agg(json_build_object('since', {o_since}, 'until', {o_until}, 'minutes', round(extract(epoch FROM o.until - o.since) / 60)::bigint, 'over', o.until < o.b) ORDER BY o.since)
            FROM (SELECT * FROM stretch t WHERE t.device_id = d.id AND NOT t.online AND t.until - t.since >= interval '{OUTAGE_MINUTES} minutes' ORDER BY t.since LIMIT {LISTED_OUTAGES}) o), '[]')
        ) ORDER BY lower(d.name), d.id)
        FROM midas.devices d LEFT JOIN linked l ON l.device_id = d.id LEFT JOIN measured m ON m.device_id = d.id
        WHERE d.tenant_id = '{tenant}' AND d.enrollment IN ('active', 'revoked') AND NOT d.quick), '[]')
)::text FROM span s;",
        from_text = moment("s.a"),
        until_text = moment("s.b"),
        made_text = moment("clock_timestamp()"),
        since_text = moment("l.since"),
        inventory_text = moment("d.inventory_reconciled_at"),
        health_text = moment("d.health_reported_at"),
        o_since = moment("o.since"),
        o_until = moment("o.until"),
    )
}

/// In the time zone of the database, which is the server's, with its distance from UTC.
fn moment(value: &str) -> String {
    format!("to_char({value}, 'YYYY-MM-DD HH24:MI TZH:TZM')")
}

/// A cell of a table; a name may hold what would end it.
fn cell(text: &str) -> String {
    let line = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    line.collect::<String>()
        .replace('\\', "\\\\")
        .replace('|', "\\|")
}

fn duration(minutes: i64) -> String {
    match minutes / 60 {
        0 => format!("{minutes} min"),
        hours => format!("{hours} h {} min", minutes % 60),
    }
}

/// The record itself, with empty places for what only people can say.
pub fn page(record: &Record, server: &str, language: Language) -> String {
    let hungarian = language == Language::Hungarian;
    let say = |hu: &'static str, en: &'static str| if hungarian { hu } else { en };
    let number = |value: f64, digits: usize| {
        let text = format!("{value:.digits$}");
        if hungarian {
            text.replace('.', ",")
        } else {
            text
        }
    };
    let none = "–";
    let mut page = String::new();
    // Writing into a text cannot fail.
    let mut line = |text: String| {
        let _ = writeln!(page, "{text}");
    };
    line(format!(
        "# {}: {}\n",
        say("Jegyzőkönyv", "Record"),
        cell(&record.customer)
    ));
    line("| | |\n| --- | --- |".to_owned());
    for (name, value) in [
        (say("Kezdete", "Start"), record.from.clone()),
        (say("Vége", "End"), record.until.clone()),
        (
            say("Eltelt idő", "Time covered"),
            format!("{} h", record.hours),
        ),
        (say("Gépek", "Devices"), record.devices.len().to_string()),
        (
            say("A szerver verziója", "Version of the server"),
            server.to_owned(),
        ),
        (say("Készült", "Made at"), record.made_at.clone()),
    ] {
        line(format!("| {name} | {value} |"));
    }
    line(format!("\n## {}\n", say("Gépek", "Devices")));
    line(say(
        "| Gép | Rendszer | Agent | Első jelentkezés | Elérhető | Hiányzó mérés | Kiesés | Utolsó leltár | Utolsó állapotjelentés | Riasztás (nyitva) | Sikertelen futás |",
        "| Device | System | Agent | First contact | Reachable | Missing measurements | Outages | Last inventory | Last health report | Alerts (open) | Failed runs |",
    ).to_owned());
    line(format!("|{}", " --- |".repeat(11)));
    for device in &record.devices {
        let kind = match device.kind.as_str() {
            "server" => say("szerver", "server"),
            _ => say("munkaállomás", "workstation"),
        };
        let missing = device.expected_minutes - device.measured_minutes;
        let share = match device.expected_minutes {
            0 => none.to_owned(),
            expected => format!(
                "{} ({}%)",
                duration(missing),
                number(100.0 * missing as f64 / expected as f64, 1)
            ),
        };
        let revoked = match device.enrollment.as_str() {
            "revoked" => say(" (visszavonva)", " (revoked)"),
            _ => "",
        };
        line(format!(
            "| {}{revoked} | {}, {kind} | {} | {} | {} | {share} | {} | {} | {} | {} ({}) | {} |",
            cell(&device.name),
            cell(device.os.as_deref().unwrap_or(&device.platform)),
            cell(device.agent_version.as_deref().unwrap_or(none)),
            device.since.as_deref().unwrap_or(say("soha", "never")),
            device.online_percent.map_or(none.to_owned(), |percent| {
                // 100% has to mean every minute.
                let shown = if percent < 100.0 {
                    percent.min(99.99)
                } else {
                    percent
                };
                format!("{}%", number(shown, 2))
            }),
            device.outages.len(),
            device.inventory_at.as_deref().unwrap_or(none),
            device.health_at.as_deref().unwrap_or(none),
            device.alerts,
            device.alerts_open,
            device.failed_runs,
        ));
    }
    line(format!("\n## {}\n", say("Kiesések", "Outages")));
    line(say(
        "Öt percnél hosszabb szakaszok, amikor a gép nem volt kapcsolatban. A szerver a kiesést kb. másfél perc csend után jegyzi fel. Írd be az okot: tervezett leállás, alvás, hálózat vagy hiba.\n",
        "Stretches of more than five minutes without contact. The server notes an outage after about a minute and a half of silence. Fill in the reason: planned, asleep, network or a defect.\n",
    ).to_owned());
    line(
        say(
            "| Gép | Kezdete | Vége | Hossza | Oka |",
            "| Device | Start | End | Length | Reason |",
        )
        .to_owned(),
    );
    line(format!("|{}", " --- |".repeat(5)));
    for device in &record.devices {
        for outage in &device.outages {
            let until = match outage.over {
                true => outage.until.as_str(),
                false => say("még tart", "not over"),
            };
            line(format!(
                "| {} | {} | {until} | {} | |",
                cell(&device.name),
                outage.since,
                duration(outage.minutes)
            ));
        }
    }
    if record
        .devices
        .iter()
        .all(|device| device.outages.is_empty())
    {
        line("| – | | | | |".to_owned());
    }
    line(say(
        "\n## Amit a szerver nem tudhat\n\nA szerver saját leállásait ez a lista nem mutatja; azokat a szervert kívülről figyelő eszközből írd be.\n\n| Kérdés | Válasz |\n| --- | --- |\n| Jelentési szabályzat eltérései az alapértéktől | |\n| A szerver leállásai és okuk | |\n| Hálózatkiesés és újraindítás utáni visszatérés, pótolt mérések, riasztások viselkedése | |\n| Felmerült hibák, javításuk (commit) és újrapróbájuk | |\n| Még nyitott hibák | |\n| Bizonyítékok helye | |\n| Döntés: elfogadva / nincs elfogadva, indoklás | |\n| Név, dátum | |",
        "\n## What the server cannot know\n\nThis list does not show when the server itself was down; add that from the tool that watches the server from outside.\n\n| Question | Answer |\n| --- | --- |\n| Settings of the reporting policy other than the defaults | |\n| Downtime of the server and its reasons | |\n| Return after a lost network and a restart, measurements delivered later, behaviour of the alerts | |\n| Defects found, their fix (commit) and retest | |\n| Defects still open | |\n| Place of the evidence | |\n| Decision: accepted / not accepted, with the reason | |\n| Name, date | |",
    ).to_owned());
    page
}

pub fn day(text: &str) -> Result<Date> {
    Date::parse(text, format_description!("[year]-[month]-[day]"))
        .map_err(|_| "the first day has to look like 2027-02-01".to_owned())
}

impl Layout {
    pub fn report_customer(
        &self,
        id: Uuid,
        from: Date,
        days: u16,
        language: Language,
        output: Option<&std::path::Path>,
    ) -> Result<()> {
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(format!("a record covers between 1 and {MOST_DAYS} days"));
        }
        let customer = self.customer(id)?;
        let settings = self.read_settings()?;
        let rows = self
            .cluster(&settings)
            .sql("midas", &report_sql(id, from, days))?;
        let record: Record = serde_json::from_str(rows.trim())
            .map_err(|error| format!("the record could not be read: {error}"))?;
        if record.hours == 0 {
            return Err("not even an hour of that time has passed yet".into());
        }
        let page = page(&record, env!("CARGO_PKG_VERSION"), language);
        let Some(output) = output else {
            print!("{page}");
            return Ok(());
        };
        let failed = |error: std::io::Error| format!("{}: {error}", output.display());
        let mut file = files::private(output).map_err(failed)?;
        system::permit(output, false, Access::Administrators)?;
        std::io::Write::write_all(&mut file, page.as_bytes()).map_err(failed)?;
        step(&format!("{}: {}", customer.name, output.display()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str) -> Device {
        Device {
            id: Uuid::nil(),
            name: name.into(),
            kind: "server".into(),
            platform: "linux".into(),
            os: None,
            agent_version: Some("0.4.0".into()),
            enrollment: "active".into(),
            since: Some("2027-02-01 00:00 +01:00".into()),
            online_percent: Some(99.999),
            expected_minutes: 600,
            measured_minutes: 594,
            inventory_at: None,
            health_at: None,
            alerts: 2,
            alerts_open: 1,
            failed_runs: 0,
            outages: vec![Outage {
                since: "2027-02-01 10:00 +01:00".into(),
                until: "2027-02-01 11:05 +01:00".into(),
                minutes: 65,
                over: true,
            }],
        }
    }

    #[test]
    fn a_record_shows_numbers_and_leaves_room_for_people() {
        let mut never = device("a|b\nc");
        (never.since, never.online_percent, never.expected_minutes) = (None, None, 0);
        never.measured_minutes = 0;
        never.outages.clear();
        let record = Record {
            customer: "Próba Kft.".into(),
            from: "2027-02-01 00:00 +01:00".into(),
            until: "2027-02-08 00:00 +01:00".into(),
            made_at: "2027-02-08 09:00 +01:00".into(),
            hours: 168,
            devices: vec![device("SRV"), never],
        };
        let hungarian = page(&record, "0.4.0", Language::Hungarian);
        assert!(hungarian.starts_with("# Jegyzőkönyv: Próba Kft.\n"));
        assert!(
            hungarian.contains("| 99,99% | 6 min (1,0%) | 1 |"),
            "{hungarian}"
        );
        assert!(hungarian.contains("| a\\|b c | linux, szerver | 0.4.0 | soha | – | – | 0 |"));
        assert!(hungarian.contains("| 1 h 5 min | |"));
        let english = page(&record, "0.4.0", Language::English);
        assert!(english.contains("| 99.99% |") && english.contains("What the server cannot know"));
        assert_eq!(hungarian.lines().count(), english.lines().count());
    }

    #[test]
    fn only_a_plain_day_reaches_the_query() {
        assert!(day("2027-02-30").is_err() && day("tomorrow").is_err());
        let sql = report_sql(Uuid::from_u128(7), day("2027-02-01").unwrap(), 7);
        assert!(sql.contains("'2027-02-01'::timestamp") && sql.contains("interval '7 days'"));
    }
}
