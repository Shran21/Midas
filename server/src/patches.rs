//! Updates of the operating system and of applications. Agents report what is missing, an operator approves exact revisions
//! for a group or the whole customer, and each device installs its approved ones within its
//! maintenance window. An installation counts as done only when a later search no longer finds
//! the updates missing.

use std::{collections::HashSet, sync::Arc, time::Duration};

use midas_protocol::{
    Body,
    patches::{
        Access, Deliver, Item, Kind, MAX_ARTICLES, MAX_ITEMS, MAX_MISSING, MAX_PACKAGE, MAX_TITLE,
        MAX_VERSION, Missing, Outcome as Installation, Phase, Prepare, Progress, Query, Report,
        Restart, Source,
    },
};
use midas_remote_auth::{
    Connection,
    patches::{Claims, MAX_LIFETIME_SECONDS, Whose, application_id, items_digest},
};
use prost::Message;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    maintenance,
    policy::Level,
    script_runs::{ANSWER, Order, Reserved},
};

type Result<T> = std::result::Result<T, AccessError>;
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

/// The window must still be open this long for an installation to start.
const ROOM_SECONDS: i64 = 3600;
/// How long one connection follows an installation; afterwards it is asked for.
const FOLLOWED: Duration = Duration::from_secs(6 * 3600);
const RESTART_WARNING: i32 = 15 * 60;
const RESTART_POSTPONEMENTS: i32 = 3;
const RESTART_WAIT: i32 = 7 * 86_400;
const LISTED: i64 = 20;

/// Collects the parts of one search result.
#[derive(Default)]
pub(crate) struct Inbox {
    search: u64,
    missing: Vec<Missing>,
}

impl Inbox {
    /// The complete list once its last part arrived.
    pub fn add(&mut self, report: Report) -> Option<Search> {
        if report.search != self.search {
            self.search = report.search;
            self.missing.clear();
        }
        self.missing.extend(report.missing);
        if self.missing.len() > MAX_MISSING {
            self.missing.truncate(MAX_MISSING);
        }
        report.last.then(|| Search {
            number: report.search.cast_signed(),
            age: report.age_seconds,
            sources: report.sources,
            partial: report.partial,
            after: Uuid::from_slice(&report.after).ok(),
            missing: std::mem::take(&mut self.missing),
        })
    }
}

pub(crate) struct Search {
    number: i64,
    age: u64,
    sources: Vec<Source>,
    partial: bool,
    after: Option<Uuid>,
    missing: Vec<Missing>,
}

fn identity(item: Option<&Item>) -> Option<(Uuid, i32)> {
    let item = item?;
    let id = Uuid::from_slice(&item.id).ok().filter(|id| !id.is_nil())?;
    Some((id, item.revision))
}

const fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Windows => "windows",
        Kind::Machine => "machine",
        Kind::User => "user",
        Kind::Linux => "linux",
        Kind::Package => "package",
    }
}

const fn access_name(access: Access) -> &'static str {
    match access {
        Access::Available => "available",
        Access::Failed => "failed",
        Access::NoPowershell7 => "no_powershell7",
        Access::NoModule => "no_module",
        Access::NoWinget => "no_winget",
        Access::UnsupportedWindows => "unsupported_windows",
        Access::Policy => "policy",
        Access::NoUser => "no_user",
        Access::NoHelper => "no_helper",
    }
}

/// An application's id has to be the one its kind, package and version give; otherwise an
/// approval would not stand for what the operator saw.
fn application_valid(missing: &Missing) -> bool {
    let short =
        |text: &str, longest: usize| text.len() <= longest && !text.chars().any(char::is_control);
    let whose = match missing.kind() {
        Kind::Windows => return missing.package.is_empty(),
        Kind::Machine => Whose::Machine,
        Kind::User => Whose::User,
        Kind::Linux => Whose::System,
        // Only ids the library made are ever approved.
        Kind::Package => {
            return !missing.package.is_empty() && short(&missing.version, MAX_VERSION);
        }
    };
    !missing.package.is_empty()
        && short(&missing.package, MAX_PACKAGE)
        && short(&missing.installed, MAX_VERSION)
        && short(&missing.version, MAX_VERSION)
        && identity(missing.item.as_ref())
            == Some((application_id(whose, &missing.package, &missing.version), 0))
}

fn valid(missing: &Missing) -> bool {
    application_valid(missing)
        && missing.title.chars().count() <= MAX_TITLE
        && !missing.title.chars().any(char::is_control)
        && missing.articles.len() <= MAX_ARTICLES
        && missing.articles.iter().all(|number| {
            (1..=10).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
        })
        && missing.severity.len() <= 16
        && missing.severity.bytes().all(|b| b.is_ascii_lowercase())
}

fn restart_name(missing: &Missing) -> &'static str {
    match missing.restart() {
        Restart::Unknown => "unknown",
        Restart::Never => "never",
        Restart::Possible => "possible",
        Restart::Always => "always",
    }
}

/// An update as a run keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: Uuid,
    pub revision: i32,
    pub title: String,
    /// `windows`, `machine`, `user`, `linux` or `package`.
    #[serde(default = "windows")]
    pub kind: String,
}

fn windows() -> String {
    kind_name(Kind::Windows).into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub id: Uuid,
    pub revision: i32,
    /// `installed`, `failed`, `not_offered`, `terms`, `interactive`, `restart_first` or
    /// `no_user` or `needs_more`.
    pub outcome: String,
    pub code: i32,
}

fn results(progress: &Progress) -> Vec<Installed> {
    progress
        .results
        .iter()
        .filter_map(|result| {
            let (id, revision) = identity(result.item.as_ref())?;
            let outcome = match result.outcome() {
                Installation::Installed => "installed",
                Installation::Failed | Installation::Unspecified => "failed",
                Installation::NotOffered => "not_offered",
                Installation::Terms => "terms",
                Installation::Interactive => "interactive",
                Installation::RestartFirst => "restart_first",
                Installation::NoUser => "no_user",
                Installation::NeedsMore => "needs_more",
                Installation::NoFile => "no_file",
                Installation::Signature => "signature",
                Installation::Busy => "busy",
            };
            Some(Installed {
                id,
                revision,
                outcome: outcome.into(),
                code: result.code,
            })
        })
        .take(MAX_ITEMS)
        .collect()
}

/// What a search after the installation says: nothing it named may still be missing.
fn verdict(
    items: &[Named],
    results: &[Installed],
    missing: &HashSet<(Uuid, i32)>,
) -> std::result::Result<(), &'static str> {
    if items
        .iter()
        .all(|item| !missing.contains(&(item.id, item.revision)))
    {
        return Ok(());
    }
    // Nothing else is left than what waits for its user.
    let absent = |item: &&Named| {
        results.iter().any(|result| {
            (result.id, result.revision) == (item.id, item.revision) && result.outcome == "no_user"
        })
    };
    let mut left = items
        .iter()
        .filter(|item| missing.contains(&(item.id, item.revision)));
    if left.all(|item| absent(&item)) {
        return Err("no_user");
    }
    let claimed = results.iter().any(|result| {
        result.outcome == "installed" && missing.contains(&(result.id, result.revision))
    });
    Err(if results.is_empty() {
        "interrupted"
    } else if claimed {
        "still_missing"
    } else {
        "some_failed"
    })
}

#[derive(Debug, Serialize)]
pub struct MissingView {
    pub update_id: Uuid,
    pub revision: i32,
    pub title: String,
    pub articles: Vec<String>,
    pub severity: String,
    pub bytes: i64,
    pub restart: String,
    pub terms: bool,
    pub interactive: bool,
    /// Devices that miss it; for one device, 1.
    pub devices: i64,
    pub approved: bool,
    pub kind: String,
    /// For an application; on one device also the version installed there.
    pub package: String,
    pub installed: String,
    pub version: String,
}
crate::database::postgres_row!(MissingView {
    update_id,
    revision,
    title,
    articles,
    severity,
    bytes,
    restart,
    terms,
    interactive,
    devices,
    approved,
    kind,
    package,
    installed,
    version
});

#[derive(Debug, Serialize)]
pub struct Approval {
    pub update_id: Uuid,
    pub revision: i32,
    pub title: String,
    pub level: String,
    pub scope_id: Uuid,
    pub scope: Option<String>,
    pub restart: bool,
    pub operator: String,
    pub approved_at: i64,
}
crate::database::postgres_row!(Approval {
    update_id,
    revision,
    title,
    level,
    scope_id,
    scope,
    restart,
    operator,
    approved_at
});

#[derive(Debug, Serialize)]
pub struct Overview {
    pub missing: Vec<MissingView>,
    pub approvals: Vec<Approval>,
    pub groups: Vec<Group>,
    /// Devices whose agent handles updates.
    pub devices: i64,
    /// Kinds that some devices cannot search for, and why.
    pub unavailable: Vec<Unavailable>,
}

#[derive(Debug, Serialize)]
pub struct Unavailable {
    pub kind: String,
    pub access: String,
    pub devices: i64,
}
crate::database::postgres_row!(Unavailable {
    kind,
    access,
    devices
});

#[derive(Debug, Serialize)]
pub struct SourceView {
    pub kind: String,
    pub access: String,
    pub code: i32,
    pub searched_at: Option<i64>,
}
crate::database::postgres_row!(SourceView {
    kind,
    access,
    code,
    searched_at
});

#[derive(Debug, Serialize)]
pub struct Group {
    pub id: Uuid,
    pub name: String,
}
crate::database::postgres_row!(Group { id, name });

#[derive(Debug, Serialize)]
pub struct RunView {
    pub id: Uuid,
    pub status: String,
    pub reason: Option<String>,
    pub items: Vec<Named>,
    pub results: Vec<Installed>,
    pub error: Option<i32>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

struct RunRow {
    id: Uuid,
    device: Uuid,
    status: String,
    reason: Option<String>,
    items: String,
    results: String,
    error: Option<i32>,
    created_at: i64,
    finished_at: Option<i64>,
}
crate::database::postgres_row!(RunRow {
    id,
    device,
    status,
    reason,
    items,
    results,
    error,
    created_at,
    finished_at
});

macro_rules! run_columns {
    ($before:literal, $after:literal) => {
        concat!(
            $before,
            " id, device_id AS device, status, reason, items::text AS items, results::text AS results, error, extract(epoch FROM created_at)::bigint AS created_at, extract(epoch FROM finished_at)::bigint AS finished_at ",
            $after
        )
    };
}

impl RunRow {
    fn items(&self) -> Result<Vec<Named>> {
        serde_json::from_str(&self.items).map_err(|_| AccessError::Unavailable)
    }
    fn results(&self) -> Result<Vec<Installed>> {
        serde_json::from_str(&self.results).map_err(|_| AccessError::Unavailable)
    }
}

#[derive(Debug, Serialize)]
pub struct DevicePatches {
    pub sources: Vec<SourceView>,
    pub missing: Vec<MissingView>,
    pub runs: Vec<RunView>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalSpec {
    pub restart: bool,
}

/// An approved update that a device misses and may install now.
struct Approved {
    update_id: Uuid,
    revision: i32,
    title: String,
    kind: String,
    operator: Uuid,
    restart: bool,
}
crate::database::postgres_row!(Approved {
    update_id,
    revision,
    title,
    kind,
    operator,
    restart
});

/// The group's or customer's approval that covers a missing update `p` on its device.
macro_rules! covering {
    () => {
        "FROM midas.patch_approvals a WHERE a.tenant_id = p.tenant_id AND a.update_id = p.update_id AND a.revision = p.revision AND (a.level = 'tenant' OR EXISTS (SELECT 1 FROM midas.device_group_members g WHERE g.tenant_id = p.tenant_id AND g.device_id = p.device_id AND g.group_id = a.scope_id))"
    };
}

/// Installable without anybody at the device, and not tried in vain within the last day,
/// or the last hour when the user or the file was missing or another installation ran. What needed more than was approved is tried again
/// after the next approval.
macro_rules! installable {
    () => {
        "NOT p.terms AND NOT p.interactive AND NOT EXISTS (SELECT 1 FROM midas.patch_runs f WHERE f.tenant_id = p.tenant_id AND f.device_id = p.device_id AND f.status IN ('failed', 'refused') AND f.finished_at > clock_timestamp() - CASE WHEN f.reason = 'no_user' OR f.results @> '[{\"outcome\":\"busy\"}]' OR f.results @> '[{\"outcome\":\"no_file\"}]' THEN interval '1 hour' ELSE interval '1 day' END AND NOT (f.results @> '[{\"outcome\":\"needs_more\"}]' AND f.finished_at < (SELECT max(n.approved_at) FROM midas.patch_approvals n WHERE n.tenant_id = p.tenant_id)) AND f.items @> jsonb_build_array(jsonb_build_object('id', p.update_id, 'revision', p.revision)))"
    };
}

async fn record(
    tx: &mut Tx<'_>,
    tenant: Uuid,
    run: &RunRow,
    (action, outcome, operator): (Action, Outcome, Option<Uuid>),
    result: &str,
) -> Result<()> {
    let updates: Vec<String> = run
        .items()?
        .iter()
        .map(|item| format!("{}.{}", item.id, item.revision))
        .collect();
    let actor = Actor {
        operator,
        session: None,
    };
    let mut event = Event::new(action, outcome, actor)
        .detail("run_id", run.id.to_string())
        .detail("updates", updates)
        .detail("result", result);
    if let Some(reason) = &run.reason {
        event = event.detail("reason", reason.as_str());
    }
    if let Some(error) = run.error {
        event = event.detail("error", error);
    }
    event.tenant = Some(tenant);
    event.device = Some(run.device);
    audit::append_tenant(tx, &event).await?;
    Ok(())
}

impl Enrollment {
    /// Stores a complete search and settles installations that waited for one.
    pub(crate) async fn apply_patches(
        &self,
        identity: AgentIdentity,
        search: Search,
    ) -> Result<()> {
        let age = i64::try_from(search.age).unwrap_or(i64::MAX).min(1 << 32);
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let locked: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM midas.devices WHERE id = $1 FOR UPDATE")
                .bind(identity.device)
                .fetch_optional(&mut *tx)
                .await?;
        locked.ok_or(AccessError::Denied)?;
        let mut handled = Vec::new();
        for source in &search.sources {
            let (kind, access) = (source.kind(), source.access());
            let name = kind_name(kind);
            if handled.contains(&name) {
                continue;
            }
            handled.push(name);
            // The same search arrives again on every connection and changes nothing.
            let newer = sqlx::query("INSERT INTO midas.device_patch_sources (tenant_id, device_id, kind, access, code, checked_at, searched_at, after_run, search) VALUES ($1, $2, $3, $4, $5, clock_timestamp() - make_interval(secs => $6::bigint), CASE WHEN $4 = 'available' THEN clock_timestamp() - make_interval(secs => $6::bigint) END, CASE WHEN $4 = 'available' THEN $7::uuid END, $8) ON CONFLICT (tenant_id, device_id, kind) DO UPDATE SET access = EXCLUDED.access, code = EXCLUDED.code, checked_at = EXCLUDED.checked_at, searched_at = coalesce(EXCLUDED.searched_at, midas.device_patch_sources.searched_at), after_run = coalesce(EXCLUDED.after_run, midas.device_patch_sources.after_run), search = EXCLUDED.search WHERE midas.device_patch_sources.search IS DISTINCT FROM EXCLUDED.search")
                .bind(identity.tenant).bind(identity.device).bind(name).bind(access_name(access))
                .bind(source.code).bind(age).bind(search.after).bind(search.number).execute(&mut *tx).await?.rows_affected() > 0;
            if newer && access == Access::Available {
                let missing = search
                    .missing
                    .iter()
                    .filter(|missing| missing.kind() == kind);
                store(&mut tx, identity, name, missing).await?;
            }
        }
        // A kind that was turned off on the device leaves nothing behind; packages have reports of
        // their own.
        handled.push(kind_name(Kind::Package));
        for sql in [
            "DELETE FROM midas.device_patches WHERE device_id = $1 AND NOT (kind = ANY($2))",
            "DELETE FROM midas.device_patch_sources WHERE device_id = $1 AND NOT (kind = ANY($2))",
        ]
        .into_iter()
        .filter(|_| !search.partial)
        {
            sqlx::query(sql)
                .bind(identity.device)
                .bind(&handled)
                .execute(&mut *tx)
                .await?;
        }
        confirm(&mut tx, identity).await?;
        tx.commit().await?;
        self.changed(identity.tenant);
        Ok(())
    }

    pub async fn device_patches(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<DevicePatches> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::UpdatesManage)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let sources = sqlx::query_as("SELECT kind, access, code, extract(epoch FROM searched_at)::bigint AS searched_at FROM midas.device_patch_sources WHERE device_id = $1 ORDER BY kind = 'windows' DESC, kind")
            .bind(device).fetch_all(&mut *tx).await?;
        let missing = sqlx::query_as(concat!("SELECT p.update_id, p.revision, p.title, p.articles, p.severity, p.bytes, p.restart, p.terms, p.interactive, 1::bigint AS devices, EXISTS (SELECT 1 ", covering!(), ") AS approved, p.kind, p.package, p.installed, p.version FROM midas.device_patches p WHERE p.device_id = $1 ORDER BY p.kind = 'windows' DESC, p.title, p.update_id, p.revision"))
            .bind(device).fetch_all(&mut *tx).await?;
        let rows: Vec<RunRow> = sqlx::query_as(run_columns!("SELECT", "FROM midas.patch_runs WHERE device_id = $1 AND (status <> 'cancelled') ORDER BY patch_runs.created_at DESC, id LIMIT $2"))
            .bind(device).bind(LISTED).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        let runs = rows
            .into_iter()
            .map(|row| {
                Ok(RunView {
                    items: row.items()?,
                    results: row.results()?,
                    id: row.id,
                    status: row.status,
                    reason: row.reason,
                    error: row.error,
                    created_at: row.created_at,
                    finished_at: row.finished_at,
                })
            })
            .collect::<Result<_>>()?;
        Ok(DevicePatches {
            sources,
            missing,
            runs,
        })
    }

    pub async fn patches(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Overview> {
        self.policy_operator(sessions, token, tenant, Permission::UpdatesManage, false)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let missing = sqlx::query_as("SELECT p.update_id, p.revision, min(p.title) AS title, (array_agg(p.articles::text))[1]::text[] AS articles, min(p.severity) AS severity, max(p.bytes) AS bytes, min(p.restart) AS restart, bool_or(p.terms) AS terms, bool_or(p.interactive) AS interactive, count(*) AS devices, EXISTS (SELECT 1 FROM midas.patch_approvals a WHERE a.update_id = p.update_id AND a.revision = p.revision) AS approved, min(p.kind) AS kind, min(p.package) AS package, '' AS installed, min(p.version) AS version FROM midas.device_patches p JOIN midas.devices d ON d.tenant_id = p.tenant_id AND d.id = p.device_id AND d.enrollment = 'active' GROUP BY p.update_id, p.revision ORDER BY min(p.kind) = 'windows' DESC, count(*) DESC, min(p.title), p.update_id, p.revision")
            .fetch_all(&mut *tx).await?;
        let approvals = sqlx::query_as("SELECT a.update_id, a.revision, a.title, a.level, a.scope_id, g.name AS scope, a.restart, o.display_name AS operator, extract(epoch FROM a.approved_at)::bigint AS approved_at FROM midas.patch_approvals a JOIN midas.operators o ON o.id = a.approved_by LEFT JOIN midas.device_groups g ON a.level = 'group' AND g.tenant_id = a.tenant_id AND g.id = a.scope_id ORDER BY a.approved_at DESC, a.update_id, a.scope_id")
            .fetch_all(&mut *tx).await?;
        let groups =
            sqlx::query_as("SELECT id, name FROM midas.device_groups ORDER BY lower(name), id")
                .fetch_all(&mut *tx)
                .await?;
        let devices: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.devices WHERE enrollment = 'active' AND $1 = ANY(capabilities)")
            .bind(midas_protocol::patches::CAPABILITY).fetch_one(&mut *tx).await?;
        let unavailable = sqlx::query_as("SELECT s.kind, s.access, count(*) AS devices FROM midas.device_patch_sources s JOIN midas.devices d ON d.tenant_id = s.tenant_id AND d.id = s.device_id AND d.enrollment = 'active' WHERE s.access NOT IN ('available', 'no_user') GROUP BY s.kind, s.access ORDER BY s.kind, count(*) DESC, s.access")
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(Overview {
            missing,
            approvals,
            groups,
            devices,
            unavailable,
        })
    }

    /// Approves one exact revision; `false` when no device of the customer misses it.
    pub async fn approve_patch(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        (update, revision): (Uuid, i32),
        (level, scope): (Level, Uuid),
        spec: &ApprovalSpec,
    ) -> Result<bool> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::UpdatesManage, true)
            .await?;
        self.halt.check(tenant)?;
        if matches!(level, Level::Site) {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        Self::scope_exists(&mut tx, tenant, level, scope).await?;
        let title: Option<String> = sqlx::query_scalar(
            "SELECT min(title) FROM midas.device_patches WHERE update_id = $1 AND revision = $2",
        )
        .bind(update)
        .bind(revision)
        .fetch_one(&mut *tx)
        .await?;
        let title = match title {
            Some(title) => title,
            // A package of the library can be approved before any device reports it missing.
            None => {
                let library: Option<String> = sqlx::query_scalar("SELECT name || ' ' || version FROM midas.packages WHERE update_id = $1 AND status = 'ready' AND $2 = 0")
                    .bind(update).bind(revision).fetch_optional(&mut *tx).await?;
                match library {
                    Some(title) => title,
                    None => return Ok(false),
                }
            }
        };
        sqlx::query("INSERT INTO midas.patch_approvals (tenant_id, update_id, revision, level, scope_id, title, restart, approved_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (tenant_id, update_id, revision, level, scope_id) DO UPDATE SET restart = EXCLUDED.restart, approved_by = EXCLUDED.approved_by, approved_at = clock_timestamp()")
            .bind(tenant).bind(update).bind(revision).bind(level.as_str()).bind(scope)
            .bind(&title).bind(spec.restart).bind(identity.operator_id).execute(&mut *tx).await?;
        let mut event = Event::new(
            Action::PatchApprove,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("update_id", update.to_string())
        .detail("revision", revision)
        .detail("title", title)
        .detail("level", level.as_str())
        .detail("scope_id", scope.to_string())
        .detail("restart", spec.restart);
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        self.assign_packages(tenant).await;
        Ok(true)
    }

    /// Withdraws an approval; what is already being installed is not stopped.
    pub async fn withdraw_patch(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        (update, revision): (Uuid, i32),
        (level, scope): (Level, Uuid),
    ) -> Result<bool> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::UpdatesManage, true)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let removed = sqlx::query("DELETE FROM midas.patch_approvals WHERE update_id = $1 AND revision = $2 AND level = $3 AND scope_id = $4")
            .bind(update).bind(revision).bind(level.as_str()).bind(scope)
            .execute(&mut *tx).await?.rows_affected() > 0;
        if removed {
            let mut event = Event::new(
                Action::PatchWithdraw,
                Outcome::Success,
                Actor::session(&identity),
            )
            .detail("update_id", update.to_string())
            .detail("revision", revision)
            .detail("level", level.as_str())
            .detail("scope_id", scope.to_string());
            event.tenant = Some(tenant);
            audit::append_tenant(&mut tx, &event).await?;
        }
        tx.commit().await?;
        if removed {
            self.assign_packages(tenant).await;
        }
        Ok(removed)
    }

    /// The update part of one scheduler round.
    pub(crate) async fn patch_round(self: &Arc<Self>, tenant: Uuid) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query(concat!("INSERT INTO midas.patch_runs (tenant_id, id, device_id) SELECT d.tenant_id, gen_random_uuid(), d.id FROM midas.devices d WHERE d.enrollment = 'active' AND $1 = ANY(d.capabilities) AND NOT EXISTS (SELECT 1 FROM midas.patch_runs o WHERE o.tenant_id = d.tenant_id AND o.device_id = d.id AND o.status IN ('waiting', 'pending', 'installing', 'restart', 'verifying')) AND EXISTS (SELECT 1 FROM midas.device_patches p WHERE p.tenant_id = d.tenant_id AND p.device_id = d.id AND ", installable!(), " AND EXISTS (SELECT 1 ", covering!(), ")) ON CONFLICT DO NOTHING"))
            .bind(midas_protocol::patches::CAPABILITY).execute(&mut *tx).await?;
        // Without a search, as when its user stays away, the result is never confirmed.
        let unconfirmed: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.patch_runs WHERE status = 'verifying' AND installed_at < clock_timestamp() - interval '1 day'")
            .fetch_all(&mut *tx).await?;
        for run in unconfirmed {
            finish(&mut tx, tenant, run, "failed", Some("unconfirmed")).await?;
        }
        let open: Vec<RunRow> = sqlx::query_as(run_columns!("SELECT", "FROM midas.patch_runs WHERE status IN ('waiting', 'pending', 'installing') ORDER BY patch_runs.created_at, id"))
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        for run in open {
            let identity = AgentIdentity {
                tenant,
                device: run.device,
            };
            if run.status != "waiting" {
                // Handed over, but nobody follows it any more: the agent knows how it went.
                if !self.script_live.contains(run.id)
                    && let Ok(reserved) = self.script_agents.reserve(identity)
                    && reserved.offers.patches
                {
                    let enrollment = self.clone();
                    tokio::spawn(async move {
                        if let Err(error) = enrollment.ask_patches(tenant, &run, &reserved).await {
                            tracing::error!(run = %run.id, ?error, "updates not settled");
                        }
                    });
                }
                continue;
            }
            match self.may_patch(identity).await? {
                Ok(reserved) => self.launch_patches(tenant, run, reserved).await?,
                Err(reason) => {
                    let mut tx = self.tenant_tx(tenant).await?;
                    sqlx::query("UPDATE midas.patch_runs SET reason = $2 WHERE id = $1 AND status = 'waiting' AND reason IS DISTINCT FROM $2")
                        .bind(run.id).bind(reason).execute(&mut *tx).await?;
                    tx.commit().await?;
                }
            }
        }
        Ok(())
    }

    async fn may_patch(
        &self,
        identity: AgentIdentity,
    ) -> Result<std::result::Result<Reserved, &'static str>> {
        if self.halt.covers(identity.tenant) {
            return Ok(Err("halted"));
        }
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let blocked = maintenance::blocked(&mut tx, identity.device, ROOM_SECONDS).await?;
        tx.commit().await?;
        if let Some(reason) = blocked {
            return Ok(Err(reason));
        }
        if self.remote_grants.busy(identity) {
            return Ok(Err("support"));
        }
        Ok(match self.script_agents.reserve(identity) {
            Ok(reserved) if reserved.offers.patches => Ok(reserved),
            Err(AccessError::Conflict) => Err("busy"),
            _ => Err("offline"),
        })
    }

    async fn launch_patches(
        self: &Arc<Self>,
        tenant: Uuid,
        mut run: RunRow,
        reserved: Reserved,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let approved: Vec<Approved> = sqlx::query_as(concat!("SELECT p.update_id, p.revision, p.title, p.kind, c.approved_by AS operator, c.restart FROM midas.device_patches p JOIN LATERAL (SELECT a.approved_by, a.restart ", covering!(), " ORDER BY a.level, a.approved_at DESC LIMIT 1) c ON true WHERE p.device_id = $1 AND ", installable!(), " ORDER BY p.first_seen_at, p.update_id, p.revision LIMIT $2"))
            .bind(run.device).bind(MAX_ITEMS as i64).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        // An approval counts only while its operator still holds the right for this device.
        let target = Target {
            tenant,
            device: Some(run.device),
        };
        let mut entitled = HashSet::new();
        let mut asked = HashSet::new();
        for approval in &approved {
            if asked.insert(approval.operator) {
                match self
                    .authorizer
                    .authorize_operator(approval.operator, target, Permission::UpdatesManage)
                    .await
                {
                    Ok(()) => {
                        entitled.insert(approval.operator);
                    }
                    Err(AccessError::Denied) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let chosen: Vec<&Approved> = approved
            .iter()
            .filter(|approval| entitled.contains(&approval.operator))
            .collect();
        let mut tx = self.tenant_tx(tenant).await?;
        let Some(first) = chosen.first() else {
            // Withdrawn, or nobody with the right stands behind it any more.
            let (status, reason) = if approved.is_empty() {
                ("cancelled", None)
            } else {
                ("waiting", Some("denied"))
            };
            sqlx::query("UPDATE midas.patch_runs SET status = $2, reason = $3, finished_at = CASE WHEN $2 = 'cancelled' THEN clock_timestamp() END WHERE id = $1 AND status = 'waiting'")
                .bind(run.id).bind(status).bind(reason).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(());
        };
        let items: Vec<Named> = chosen
            .iter()
            .map(|approval| Named {
                id: approval.update_id,
                revision: approval.revision,
                title: approval.title.clone(),
                kind: approval.kind.clone(),
            })
            .collect();
        run.items = serde_json::to_string(&items).map_err(|_| AccessError::Unavailable)?;
        run.reason = None;
        let operator = first.operator;
        let restart = chosen.iter().all(|approval| approval.restart);
        let claimed = sqlx::query("UPDATE midas.patch_runs SET status = 'pending', reason = NULL, items = $2::jsonb, operator_id = $3, may_restart = $4 WHERE id = $1 AND status = 'waiting'")
            .bind(run.id).bind(&run.items).bind(operator).bind(restart)
            .execute(&mut *tx).await?.rows_affected();
        if claimed == 0 {
            return Ok(());
        }
        let _ = self.script_live.add(run.id);
        if let Err(error) = tx.commit().await {
            self.script_live.remove(run.id);
            return Err(error.into());
        }
        let enrollment = self.clone();
        tokio::spawn(async move {
            let followed = enrollment
                .follow_patches(tenant, &run, &items, operator, &reserved)
                .await;
            if let Err(error) = followed {
                tracing::error!(run = %run.id, ?error, "updates not followed");
            }
            enrollment.script_live.remove(run.id);
        });
        Ok(())
    }

    async fn follow_patches(
        &self,
        tenant: Uuid,
        run: &RunRow,
        items: &[Named],
        operator: Uuid,
        reserved: &Reserved,
    ) -> Result<()> {
        let id = run.id.as_bytes().to_vec();
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let open = Order::Open {
            run: run.id,
            inbound,
            message: Box::new(Body::PatchPrepare(Prepare { run: id.clone() })),
        };
        if reserved.orders.send(open).await.is_err() {
            return Ok(());
        }
        let challenge = match tokio::time::timeout(ANSWER, messages.recv()).await {
            Ok(Some(Body::PatchChallenge(answer))) => match Uuid::from_slice(&answer.challenge) {
                Ok(challenge) => challenge,
                Err(_) => return self.wait_again(tenant, run.id, "busy").await,
            },
            // It knows this run already.
            Ok(Some(Body::PatchProgress(progress))) => {
                return self.patch_progress(tenant, run.id, &progress).await;
            }
            // The next round asks what the agent made of it.
            _ => return Ok(()),
        };
        let wanted: Vec<(Uuid, i32)> = items.iter().map(|item| (item.id, item.revision)).collect();
        let mut tx = self.tenant_tx(tenant).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge,
            run: run.id,
            operator,
            connection: Connection {
                tenant,
                device: run.device,
                id: reserved.connection,
            },
            items: items_digest(&wanted),
            issued_at: now,
            expires_at: now + MAX_LIFETIME_SECONDS,
        };
        let grant = reserved.authority.sign_patches(&claims)?;
        let who = (Action::PatchInstall, Outcome::Success, Some(operator));
        record(&mut tx, tenant, run, who, "issued").await?;
        tx.commit().await?;
        let deliver = Body::PatchDeliver(Deliver {
            run: id,
            grant: grant.encode_to_vec(),
            items: wanted
                .iter()
                .map(|(id, revision)| Item {
                    id: id.as_bytes().to_vec(),
                    revision: *revision,
                })
                .collect(),
        });
        if reserved
            .orders
            .send(Order::Send(Box::new(deliver)))
            .await
            .is_err()
        {
            return Ok(());
        }
        let end = tokio::time::Instant::now() + FOLLOWED;
        while let Ok(Some(message)) = tokio::time::timeout_at(end, messages.recv()).await {
            if let Body::PatchProgress(progress) = message {
                self.patch_progress(tenant, run.id, &progress).await?;
                if progress.phase() != Phase::Installing {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Asks for an installation that was handed over earlier.
    async fn ask_patches(&self, tenant: Uuid, run: &RunRow, reserved: &Reserved) -> Result<()> {
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let open = Order::Open {
            run: run.id,
            inbound,
            message: Box::new(Body::PatchQuery(Query {
                run: run.id.as_bytes().to_vec(),
            })),
        };
        if reserved.orders.send(open).await.is_err() {
            return Ok(());
        }
        if let Ok(Some(Body::PatchProgress(progress))) =
            tokio::time::timeout(ANSWER, messages.recv()).await
        {
            self.patch_progress(tenant, run.id, &progress).await?;
            // Nobody knows when it stopped, so only a new search tells what it achieved.
            if progress.phase() == Phase::Interrupted {
                self.signal(run.device, |signal| signal.checks += 1);
            }
        }
        Ok(())
    }

    async fn wait_again(&self, tenant: Uuid, run: Uuid, reason: &str) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("UPDATE midas.patch_runs SET status = 'waiting', reason = $2 WHERE id = $1 AND status = 'pending'")
            .bind(run).bind(reason).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn patch_progress(&self, tenant: Uuid, run: Uuid, progress: &Progress) -> Result<()> {
        match progress.phase() {
            // Never started, so it may be handed over again.
            Phase::Unknown => return self.wait_again(tenant, run, "offline").await,
            Phase::Installing => {
                let mut tx = self.tenant_tx(tenant).await?;
                sqlx::query("UPDATE midas.patch_runs SET status = 'installing' WHERE id = $1 AND status = 'pending'")
                    .bind(run).execute(&mut *tx).await?;
                tx.commit().await?;
                return Ok(());
            }
            Phase::Refused => {
                let mut tx = self.tenant_tx(tenant).await?;
                finish(&mut tx, tenant, run, "refused", Some("grant")).await?;
                tx.commit().await?;
                return Ok(());
            }
            Phase::Finished | Phase::Interrupted => {}
        }
        let ended = results(progress);
        // Nothing was touched, so there is nothing a search could confirm.
        let away = !ended.is_empty() && ended.iter().all(|result| result.outcome == "no_user");
        let kept = serde_json::to_string(&ended).map_err(|_| AccessError::Unavailable)?;
        let status = if progress.restart {
            "restart"
        } else {
            "verifying"
        };
        let mut tx = self.tenant_tx(tenant).await?;
        type Row = (Uuid, Option<Uuid>, bool, bool);
        let row: Option<Row> = sqlx::query_as("UPDATE midas.patch_runs r SET status = $2, results = $3::jsonb, error = $4, installed_at = clock_timestamp() - make_interval(secs => $5::bigint) FROM midas.devices d WHERE d.tenant_id = r.tenant_id AND d.id = r.device_id AND r.id = $1 AND r.status IN ('pending', 'installing') RETURNING r.device_id, r.operator_id, r.may_restart, d.kind = 'server'")
            .bind(run).bind(status).bind(kept).bind(progress.error)
            .bind(i64::try_from(progress.age_seconds).unwrap_or(i64::MAX).min(1 << 32))
            .fetch_optional(&mut *tx).await?;
        let Some((device, operator, may_restart, server)) = row else {
            return Ok(());
        };
        if progress.error.is_some() {
            finish(&mut tx, tenant, run, "failed", Some("system")).await?;
        } else if away {
            finish(&mut tx, tenant, run, "failed", Some("no_user")).await?;
        } else if progress.restart
            && may_restart
            && !server
            && let Some(operator) = operator
        {
            // The approval confirmed it for workstations; a server is restarted by request only.
            sqlx::query("INSERT INTO midas.device_restarts (tenant_id, id, device_id, operator_id, warning_seconds, postponements, outside_window, expires_at) VALUES ($1, gen_random_uuid(), $2, $3, $4, $5, false, clock_timestamp() + make_interval(secs => $6)) ON CONFLICT DO NOTHING")
                .bind(tenant).bind(device).bind(operator).bind(RESTART_WARNING)
                .bind(RESTART_POSTPONEMENTS).bind(RESTART_WAIT).execute(&mut *tx).await?;
        }
        // The search that followed it may have arrived before this result.
        confirm(&mut tx, AgentIdentity { tenant, device }).await?;
        tx.commit().await?;
        self.changed(tenant);
        Ok(())
    }

    /// The device started anew: installations that needed it now wait for a search.
    pub(crate) async fn patches_restarted(
        &self,
        identity: AgentIdentity,
        uptime: u64,
    ) -> Result<()> {
        let uptime = i64::try_from(uptime).unwrap_or(i64::MAX).min(1 << 40);
        let mut tx = self.tenant_tx(identity.tenant).await?;
        sqlx::query("UPDATE midas.patch_runs SET status = 'verifying', installed_at = clock_timestamp() - make_interval(secs => least($2::bigint, 4294967296)) WHERE device_id = $1 AND status = 'restart' AND extract(epoch FROM clock_timestamp() - installed_at) > $2::bigint")
            .bind(identity.device).bind(uptime).execute(&mut *tx).await?;
        // A search from before the restart says nothing about what the restart finished.
        sqlx::query("UPDATE midas.device_patch_sources SET after_run = NULL WHERE device_id = $1 AND after_run IN (SELECT id FROM midas.patch_runs WHERE device_id = $1 AND status = 'verifying')")
            .bind(identity.device).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Replaces what the device misses of one kind.
async fn store(
    tx: &mut Tx<'_>,
    identity: AgentIdentity,
    kind: &str,
    missing: impl Iterator<Item = &Missing>,
) -> Result<()> {
    let mut found = HashSet::new();
    for missing in missing.filter(|missing| valid(missing)) {
        let Some((id, revision)) = self::identity(missing.item.as_ref()) else {
            continue;
        };
        if !found.insert((id, revision)) {
            continue;
        }
        sqlx::query("INSERT INTO midas.device_patches (tenant_id, device_id, update_id, revision, title, articles, severity, bytes, restart, terms, interactive, kind, package, installed, version) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) ON CONFLICT (tenant_id, device_id, update_id, revision) DO UPDATE SET title = EXCLUDED.title, articles = EXCLUDED.articles, severity = EXCLUDED.severity, bytes = EXCLUDED.bytes, restart = EXCLUDED.restart, terms = EXCLUDED.terms, interactive = EXCLUDED.interactive, installed = EXCLUDED.installed")
            .bind(identity.tenant).bind(identity.device).bind(id).bind(revision)
            .bind(&missing.title).bind(&missing.articles).bind(&missing.severity)
            .bind(i64::try_from(missing.bytes).unwrap_or(i64::MAX)).bind(restart_name(missing))
            .bind(missing.terms).bind(missing.interactive).bind(kind).bind(&missing.package)
            .bind(&missing.installed).bind(&missing.version).execute(&mut **tx).await?;
    }
    let keys: Vec<String> = found
        .iter()
        .map(|(id, revision)| format!("{id}.{revision}"))
        .collect();
    sqlx::query("DELETE FROM midas.device_patches WHERE device_id = $1 AND kind = $2 AND NOT (update_id::text || '.' || revision::text = ANY($3))")
        .bind(identity.device).bind(kind).bind(&keys).execute(&mut **tx).await?;
    Ok(())
}

/// Settles installations that ended before the latest search of every kind they touched.
async fn confirm(tx: &mut Tx<'_>, identity: AgentIdentity) -> Result<()> {
    // The result and the search after it arrive apart. Without taking turns neither transaction
    // might see what the other has just written, and nobody would settle the installation.
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('midas.patches.' || $1::uuid::text, 0))",
    )
    .bind(identity.device)
    .execute(&mut **tx)
    .await?;
    // Either the agent says which installation its search followed, or the times, which are whole
    // seconds away from the agent's, are clearly apart.
    let verifying: Vec<RunRow> = sqlx::query_as(run_columns!("SELECT", "FROM midas.patch_runs WHERE device_id = $1 AND status = 'verifying' AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(items) i LEFT JOIN midas.device_patch_sources s ON s.device_id = $1 AND s.kind = coalesce(i->>'kind', 'windows') WHERE s.searched_at IS NULL OR (s.after_run IS DISTINCT FROM patch_runs.id AND s.searched_at <= installed_at + interval '2 seconds')) FOR UPDATE"))
        .bind(identity.device).fetch_all(&mut **tx).await?;
    if verifying.is_empty() {
        return Ok(());
    }
    let missing: Vec<(Uuid, i32)> =
        sqlx::query_as("SELECT update_id, revision FROM midas.device_patches WHERE device_id = $1")
            .bind(identity.device)
            .fetch_all(&mut **tx)
            .await?;
    let missing: HashSet<_> = missing.into_iter().collect();
    for run in verifying {
        let (status, reason) = match verdict(&run.items()?, &run.results()?, &missing) {
            Ok(()) => ("done", None),
            Err(reason) => ("failed", Some(reason)),
        };
        finish(tx, identity.tenant, run.id, status, reason).await?;
    }
    Ok(())
}

async fn finish(
    tx: &mut Tx<'_>,
    tenant: Uuid,
    run: Uuid,
    status: &str,
    reason: Option<&str>,
) -> Result<()> {
    let ended: Option<RunRow> = sqlx::query_as(run_columns!("UPDATE midas.patch_runs SET status = $2, reason = $3, finished_at = clock_timestamp() WHERE id = $1 AND finished_at IS NULL RETURNING", ""))
        .bind(run).bind(status).bind(reason).fetch_optional(&mut **tx).await?;
    if let Some(ended) = &ended {
        let outcome = match status {
            "done" => Outcome::Success,
            "refused" => Outcome::Denied,
            _ => Outcome::Failure,
        };
        record(tx, tenant, ended, (Action::PatchEnd, outcome, None), status).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(search: u64, last: bool, count: usize) -> Report {
        Report {
            search,
            last,
            age_seconds: 1,
            sources: Vec::new(),
            missing: vec![Missing::default(); count],
            partial: false,
            after: Vec::new(),
        }
    }

    #[test]
    fn parts_join_and_a_newer_search_replaces_an_unfinished_one() {
        let mut inbox = Inbox::default();
        assert!(inbox.add(part(1, false, 2)).is_none());
        assert_eq!(inbox.add(part(1, true, 1)).unwrap().missing.len(), 3);
        assert!(inbox.add(part(2, false, 5)).is_none());
        assert_eq!(inbox.add(part(3, true, 1)).unwrap().missing.len(), 1);
    }

    #[test]
    fn an_application_must_carry_the_id_of_its_content() {
        let mut missing = Missing {
            item: Some(Item {
                id: application_id(Whose::User, "My.Tool", "2.0")
                    .as_bytes()
                    .to_vec(),
                revision: 0,
            }),
            title: "Eszköz 2.0".into(),
            kind: Kind::User as i32,
            package: "My.Tool".into(),
            installed: "1.0".into(),
            version: "2.0".into(),
            ..Missing::default()
        };
        assert!(valid(&missing));
        missing.version = "3.0".into();
        assert!(!valid(&missing), "another version under an approved id");
        missing.version = "2.0".into();
        missing.kind = Kind::Machine as i32;
        assert!(!valid(&missing));
        missing.kind = Kind::Windows as i32;
        assert!(!valid(&missing));
    }

    #[test]
    fn only_a_search_without_the_updates_confirms_them() {
        let named = |id| Named {
            id,
            revision: 1,
            title: String::new(),
            kind: windows(),
        };
        let result = |id, outcome: &str| Installed {
            id,
            revision: 1,
            outcome: outcome.into(),
            code: 0,
        };
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let items = [named(a), named(b)];
        let installed = [result(a, "installed"), result(b, "failed")];
        let missing = |ids: &[Uuid]| ids.iter().map(|id| (*id, 1)).collect::<HashSet<_>>();
        assert_eq!(verdict(&items, &installed, &missing(&[])), Ok(()));
        assert_eq!(
            verdict(&items, &installed, &missing(&[a])),
            Err("still_missing")
        );
        assert_eq!(
            verdict(&items, &installed, &missing(&[b])),
            Err("some_failed")
        );
        assert_eq!(verdict(&items, &[], &missing(&[a])), Err("interrupted"));
        let away = [result(a, "installed"), result(b, "no_user")];
        assert_eq!(verdict(&items, &away, &missing(&[b])), Err("no_user"));
    }
}
