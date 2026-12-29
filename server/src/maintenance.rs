//! Maintenance windows: when scheduled work may start on a device. A device follows the window of
//! its highest-priority group, else its site's, else the customer's, in the policy's order. A
//! server without any window never starts scheduled work; a workstation without one may at any time.

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::Enrollment,
    policy::Level,
};

type Result<T> = std::result::Result<T, AccessError>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSpec {
    /// One bit for each day the window opens on, Monday first.
    pub days: i32,
    /// Local time of opening, in minutes from midnight.
    pub start_minute: i32,
    pub duration_minutes: i32,
    /// An IANA time zone.
    pub zone: String,
}

/// Something a window can be set for, with its window when it has one of its own.
#[derive(Debug, Serialize)]
pub struct Scope {
    pub level: String,
    pub id: Uuid,
    pub name: String,
    pub days: Option<i32>,
    pub start_minute: Option<i32>,
    pub duration_minutes: Option<i32>,
    pub zone: Option<String>,
}
crate::database::postgres_row!(Scope {
    level,
    id,
    name,
    days,
    start_minute,
    duration_minutes,
    zone
});

/// The window a device follows now.
#[derive(Debug, Serialize)]
pub struct DeviceWindow {
    pub level: String,
    pub name: String,
    pub days: i32,
    pub start_minute: i32,
    pub duration_minutes: i32,
    pub zone: String,
    pub open: bool,
    /// The current opening, or the next one.
    pub opens_at: i64,
    pub closes_at: i64,
}

#[derive(Debug, Serialize)]
pub struct DeviceMaintenance {
    /// Servers need a window; without one scheduled work waits.
    pub required: bool,
    pub window: Option<DeviceWindow>,
}

struct Followed {
    server: bool,
    level: Option<String>,
    name: Option<String>,
    days: Option<i32>,
    start_minute: Option<i32>,
    duration_minutes: Option<i32>,
    zone: Option<String>,
}
crate::database::postgres_row!(Followed {
    server,
    level,
    name,
    days,
    start_minute,
    duration_minutes,
    zone
});

/// The current or next opening at `now`, from openings in time order; ones that touch are one.
fn opening(starts: &[i64], seconds: i64, now: i64) -> Option<(i64, i64)> {
    let mut current: Option<(i64, i64)> = None;
    for start in starts {
        let end = start + seconds;
        match &mut current {
            Some((_, closes)) if *start <= *closes => *closes = end.max(*closes),
            Some((_, closes)) if *closes > now => break,
            _ => current = Some((*start, end)),
        }
    }
    current.filter(|(_, closes)| *closes > now)
}

/// The device's window at this moment; `None` for a device outside the transaction's tenant.
pub(crate) async fn of_device(
    tx: &mut PgConnection,
    device: Uuid,
) -> Result<Option<DeviceMaintenance>> {
    let row: Option<Followed> = sqlx::query_as("SELECT d.kind = 'server' AS server, w.level, w.name, w.days, w.start_minute, w.duration_minutes, w.zone FROM midas.devices d LEFT JOIN LATERAL (SELECT m.*, coalesce(g.name, s.name, t.name) AS name FROM midas.maintenance_windows m JOIN midas.tenants t ON t.id = m.tenant_id LEFT JOIN midas.sites s ON m.level = 'site' AND s.tenant_id = m.tenant_id AND s.id = m.scope_id LEFT JOIN midas.device_groups g ON m.level = 'group' AND g.tenant_id = m.tenant_id AND g.id = m.scope_id WHERE m.tenant_id = d.tenant_id AND (m.level = 'tenant' OR (m.level = 'site' AND m.scope_id = d.site_id) OR (m.level = 'group' AND EXISTS (SELECT 1 FROM midas.device_group_members x WHERE x.tenant_id = d.tenant_id AND x.device_id = d.id AND x.group_id = m.scope_id))) ORDER BY CASE m.level WHEN 'group' THEN 0 WHEN 'site' THEN 1 ELSE 2 END, g.policy_priority DESC, g.name DESC, g.id DESC LIMIT 1) w ON true WHERE d.id = $1")
        .bind(device).fetch_optional(&mut *tx).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let (
        Some(level),
        Some(name),
        Some(days),
        Some(start_minute),
        Some(duration_minutes),
        Some(zone),
    ) = (
        row.level,
        row.name,
        row.days,
        row.start_minute,
        row.duration_minutes,
        row.zone,
    )
    else {
        return Ok(Some(DeviceMaintenance {
            required: row.server,
            window: None,
        }));
    };
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *tx)
            .await?;
    // From yesterday, whose window may still be open, to the same day next week.
    let starts: Vec<i64> = sqlx::query_scalar("SELECT extract(epoch FROM (o.day + make_interval(mins => $2)) AT TIME ZONE $3)::bigint FROM (SELECT (to_timestamp($4::bigint) AT TIME ZONE $3)::date + n AS day FROM generate_series(-1, 8) n) o WHERE ($1 >> (extract(isodow FROM o.day)::integer - 1)) & 1 = 1 ORDER BY o.day")
        .bind(days).bind(start_minute).bind(&zone).bind(now).fetch_all(&mut *tx).await?;
    let (opens_at, closes_at) =
        opening(&starts, i64::from(duration_minutes) * 60, now).ok_or(AccessError::Unavailable)?;
    Ok(Some(DeviceMaintenance {
        required: row.server,
        window: Some(DeviceWindow {
            level,
            name,
            days,
            start_minute,
            duration_minutes,
            zone,
            open: opens_at <= now,
            opens_at,
            closes_at,
        }),
    }))
}

/// Why scheduled work of this length may not start on the device now.
pub(crate) async fn blocked(
    tx: &mut PgConnection,
    device: Uuid,
    seconds: i64,
) -> Result<Option<&'static str>> {
    let maintenance = of_device(tx, device)
        .await?
        .ok_or(AccessError::Unavailable)?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *tx)
            .await?;
    Ok(maintenance.blocks(seconds, now))
}

impl DeviceMaintenance {
    /// Why scheduled work of this length may not start now; it has to end within the window.
    fn blocks(&self, seconds: i64, now: i64) -> Option<&'static str> {
        match &self.window {
            None if self.required => Some("no_window"),
            None => None,
            Some(window) if seconds > window.closes_at - window.opens_at => Some("window_short"),
            Some(window) if now < window.opens_at || now + seconds > window.closes_at => {
                Some("window")
            }
            Some(_) => None,
        }
    }
}

impl Enrollment {
    pub async fn maintenance_windows(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<Scope>> {
        self.policy_operator(sessions, token, tenant, Permission::PolicyManage, false)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let scopes = sqlx::query_as("SELECT o.level, o.id, o.name, w.days, w.start_minute, w.duration_minutes, w.zone FROM (SELECT 0 AS rank, 'tenant' AS level, id, name FROM midas.tenants WHERE id = $1 UNION ALL SELECT 1, 'site', id, name FROM midas.sites UNION ALL SELECT 2, 'group', id, name FROM midas.device_groups) o LEFT JOIN midas.maintenance_windows w ON w.tenant_id = $1 AND w.level = o.level AND w.scope_id = o.id ORDER BY o.rank, lower(o.name), o.id")
            .bind(tenant).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(scopes)
    }

    pub async fn set_maintenance_window(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        (level, scope): (Level, Uuid),
        spec: &WindowSpec,
    ) -> Result<()> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::PolicyManage, true)
            .await?;
        if !(1..=127).contains(&spec.days)
            || !(0..1440).contains(&spec.start_minute)
            || !(30..=1440).contains(&spec.duration_minutes)
        {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        if !zone_known(&mut tx, &spec.zone).await? {
            return Err(AccessError::InvalidInput);
        }
        Self::scope_exists(&mut tx, tenant, level, scope).await?;
        sqlx::query("INSERT INTO midas.maintenance_windows (tenant_id, level, scope_id, days, start_minute, duration_minutes, zone, updated_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (tenant_id, level, scope_id) DO UPDATE SET days = EXCLUDED.days, start_minute = EXCLUDED.start_minute, duration_minutes = EXCLUDED.duration_minutes, zone = EXCLUDED.zone, updated_by = EXCLUDED.updated_by, updated_at = clock_timestamp()")
            .bind(tenant).bind(level.as_str()).bind(scope).bind(spec.days).bind(spec.start_minute)
            .bind(spec.duration_minutes).bind(&spec.zone).bind(identity.operator_id)
            .execute(&mut *tx).await?;
        let mut event = Event::new(
            Action::MaintenanceWindowSet,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("level", level.as_str())
        .detail("scope_id", scope.to_string())
        .detail("days", spec.days)
        .detail("start_minute", spec.start_minute)
        .detail("duration_minutes", spec.duration_minutes)
        .detail("zone", spec.zone.as_str());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Removes a scope's own window, so it inherits again; `false` when there was none.
    pub async fn clear_maintenance_window(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        (level, scope): (Level, Uuid),
    ) -> Result<bool> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::PolicyManage, true)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let removed =
            sqlx::query("DELETE FROM midas.maintenance_windows WHERE level = $1 AND scope_id = $2")
                .bind(level.as_str())
                .bind(scope)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                > 0;
        if removed {
            let mut event = Event::new(
                Action::MaintenanceWindowClear,
                Outcome::Success,
                Actor::session(&identity),
            )
            .detail("level", level.as_str())
            .detail("scope_id", scope.to_string());
            event.tenant = Some(tenant);
            audit::append_tenant(&mut tx, &event).await?;
        }
        tx.commit().await?;
        Ok(removed)
    }

    pub async fn device_maintenance(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<DeviceMaintenance> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::DeviceRead)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let maintenance = of_device(&mut tx, device)
            .await?
            .ok_or(AccessError::Denied)?;
        tx.commit().await?;
        Ok(maintenance)
    }
}

pub(crate) async fn zone_known(tx: &mut PgConnection, zone: &str) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
            .bind(zone)
            .fetch_one(&mut *tx)
            .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;
    const DAY: i64 = 24 * HOUR;

    #[test]
    fn the_current_opening_wins_and_touching_ones_join() {
        let starts = [0, 2 * DAY, 3 * DAY];
        assert_eq!(opening(&starts, 2 * HOUR, HOUR), Some((0, 2 * HOUR)));
        assert_eq!(
            opening(&starts, 2 * HOUR, 2 * HOUR),
            Some((2 * DAY, 2 * DAY + 2 * HOUR)),
            "closed at its very end"
        );
        assert_eq!(opening(&starts, DAY, 2 * DAY + 1), Some((2 * DAY, 4 * DAY)));
        assert_eq!(opening(&starts, HOUR, 5 * DAY), None);
    }

    #[test]
    fn work_starts_only_when_it_ends_within_the_window() {
        let window = |required, opens_at, closes_at| DeviceMaintenance {
            required,
            window: Some(DeviceWindow {
                level: "site".into(),
                name: String::new(),
                days: 1,
                start_minute: 0,
                duration_minutes: 60,
                zone: "UTC".into(),
                open: false,
                opens_at,
                closes_at,
            }),
        };
        let none = |required| DeviceMaintenance {
            required,
            window: None,
        };
        assert_eq!(none(true).blocks(1, 0), Some("no_window"));
        assert_eq!(none(false).blocks(1, 0), None);
        let hour = window(false, 100, 100 + HOUR);
        assert_eq!(hour.blocks(60, 99), Some("window"));
        assert_eq!(hour.blocks(60, 100), None);
        assert_eq!(hour.blocks(60, 40 + HOUR), None);
        assert_eq!(hour.blocks(60, 41 + HOUR), Some("window"));
        assert_eq!(hour.blocks(HOUR + 1, 100), Some("window_short"));
    }
}
