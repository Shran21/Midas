//! Every route of the panel's interface against everybody who must not get through: strangers,
//! other customers, forged requests, operators without exactly the right it asks for, and those
//! whose passkey sign-in is too long ago. A route that is not listed here fails the test.

use std::{collections::BTreeSet, sync::Arc};

use axum::{Router, http::StatusCode};
use midas_server::{
    audit::Actor,
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::{Authorizer, BuiltinRole, Effect, Permission, Rule, Scope},
    channels::Webhooks,
    database::{Database, driver as sqlx},
    enrollment::{Authority, Enrollment},
    packages::Store,
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use sqlx_core::sql_str::AssertSqlSafe;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    administration::{Client, ORIGIN, call, enroll as operator, passkey},
    enrollment::{admin_of, authority, roots},
};
use Permission::*;

/// What gets an operator through.
#[derive(Clone, Copy)]
enum Needs {
    /// Being signed in, for what belongs to the operator alone.
    SignIn,
    /// Any membership of the customer.
    Member,
    /// All of these rights.
    All(&'static [Permission]),
    /// One of these is enough.
    Any(&'static [Permission]),
    PlatformAdmin,
}

/// Stands for `{device}`.
#[derive(Clone, Copy)]
enum Which {
    Workstation,
    Server,
    /// Two that wait for a decision, one for each.
    Waiting(usize),
}

struct Row {
    method: &'static str,
    path: &'static str,
    needs: Needs,
    /// Asks for a recent passkey sign-in.
    fresh: bool,
    body: Option<Value>,
    device: Which,
    /// What it names is not there, so even the right operator hears "not found".
    absent: bool,
}

fn row(method: &'static str, path: &'static str, needs: Needs, body: Option<Value>) -> Row {
    let fresh = method != "GET"
        && match needs {
            Needs::All(rights) | Needs::Any(rights) => {
                rights.iter().any(|right| right.requires_fresh_passkey())
            }
            Needs::PlatformAdmin => true,
            Needs::SignIn | Needs::Member => false,
        };
    Row {
        method,
        path,
        needs,
        fresh,
        body,
        device: Which::Workstation,
        absent: false,
    }
}

impl Row {
    /// Changes nothing that would need a recent sign-in, such as stopping something.
    fn any_time(mut self) -> Self {
        self.fresh = false;
        self
    }
    fn on(mut self, device: Which) -> Self {
        self.device = device;
        self
    }
    fn absent(mut self) -> Self {
        self.absent = true;
        self
    }
}

const T: &str = "/api/tenants/{id}";

/// In the order they are tried: the last ones end what the others need.
fn rows(own: Uuid, member: Uuid) -> Vec<Row> {
    use Needs::{All, Any, Member, PlatformAdmin, SignIn};
    let version = json!({"language": "cmd", "body": "ver", "timeout_seconds": 60});
    let selection = json!({"connection_id": own, "os_session_id": "console:1", "generation": own});
    let unattended =
        json!({"mode": "normal", "uac": false, "reason": "Trial", "session": selection});
    let window = json!({"days": 127, "start_minute": 0, "duration_minutes": 60, "zone": "UTC"});
    macro_rules! t {
        ($path:literal) => {
            concat!("/api/tenants/{id}", $path)
        };
    }
    macro_rules! d {
        ($path:literal) => {
            concat!("/api/tenants/{id}/devices/{device}", $path)
        };
    }
    vec![
        row("GET", "/api/session", SignIn, None),
        row("GET", "/api/sessions", SignIn, None),
        row("GET", "/api/tenants", SignIn, None),
        row("GET", "/api/roles", SignIn, None),
        row("GET", T, Member, None),
        row("GET", t!("/devices"), Member, None),
        row("GET", t!("/emergency-stop"), Member, None),
        row("GET", t!("/members"), All(&[AccessManage]), None),
        row("GET", t!("/sites"), All(&[AccessManage]), None),
        row("GET", t!("/groups"), All(&[AccessManage]), None),
        row("GET", t!("/unattended-policy"), All(&[AccessManage]), None),
        row("GET", t!("/devices/pending"), All(&[DeviceEnroll]), None),
        row("GET", t!("/devices/decisions"), All(&[DeviceEnroll]), None),
        row(
            "GET",
            t!("/packages"),
            Any(&[PackageManage, UpdatesManage]),
            None,
        ),
        row("GET", t!("/patches"), All(&[UpdatesManage]), None),
        row(
            "GET",
            t!("/maintenance-windows"),
            All(&[PolicyManage]),
            None,
        ),
        row("GET", t!("/policies"), All(&[PolicyManage]), None),
        row("GET", t!("/alerts"), All(&[MonitorRead]), None),
        row("GET", t!("/alerts/open"), All(&[MonitorRead]), None),
        row("GET", t!("/alert-channels"), All(&[PolicyManage]), None),
        row("GET", t!("/alert-recipients"), All(&[PolicyManage]), None),
        row("GET", t!("/remediations"), All(&[ScriptExecute]), None),
        row(
            "GET",
            t!("/script-jobs"),
            Any(&[ScriptManage, ScriptExecute]),
            None,
        ),
        row(
            "GET",
            t!("/scripts"),
            Any(&[ScriptManage, ScriptExecute]),
            None,
        ),
        row(
            "GET",
            t!("/scripts/{script}"),
            Any(&[ScriptManage, ScriptExecute]),
            None,
        ),
        row(
            "GET",
            t!("/scripts/{script}/versions/{version}"),
            Any(&[ScriptManage, ScriptExecute]),
            None,
        ),
        row(
            "GET",
            t!("/directory-connector"),
            All(&[DirectoryDiscover]),
            None,
        ),
        row(
            "GET",
            t!("/directory/computers"),
            All(&[DirectoryDiscover]),
            None,
        ),
        row(
            "POST",
            t!("/audit/search"),
            All(&[AuditRead]),
            Some(json!({})),
        ),
        row("POST", t!("/audit/verify"), All(&[AuditRead]), None),
        row("GET", d!(""), All(&[DeviceRead]), None),
        row("GET", d!("/inventory"), All(&[DeviceRead]), None),
        row("GET", d!("/health"), All(&[DeviceRead]), None),
        row("GET", d!("/policy"), All(&[DeviceRead]), None),
        row("GET", d!("/maintenance"), All(&[DeviceRead]), None),
        row("GET", d!("/unattended-policy"), All(&[DeviceRead]), None).on(Which::Server),
        row("GET", d!("/metrics"), All(&[MonitorRead]), None),
        row("GET", d!("/alerts"), All(&[MonitorRead]), None),
        row("GET", d!("/patches"), All(&[UpdatesManage]), None),
        row("GET", d!("/restarts"), All(&[UpdatesManage]), None),
        row("GET", d!("/scripts"), All(&[ScriptExecute]), None),
        row("GET", d!("/script-runs"), All(&[ScriptExecute]), None),
        row("GET", d!("/script-runs/{run}"), All(&[ScriptExecute]), None),
        row("GET", d!("/terminals"), All(&[TerminalExecute]), None),
        row("GET", d!("/domain-join"), All(&[DomainJoin]), None),
        row(
            "POST",
            d!("/remote-sessions"),
            All(&[DeviceRead, RemoteView]),
            None,
        ),
        row(
            "POST",
            d!("/remote-requests"),
            All(&[DeviceRead, RemoteView, RemoteControl]),
            Some(json!({"mode": "normal", "uac": false, "session": selection})),
        ),
        row(
            "GET",
            d!("/remote-requests/{request}"),
            All(&[RemoteView]),
            None,
        )
        .absent(),
        row("DELETE", d!("/remote-requests/{request}"), SignIn, None).absent(),
        row(
            "POST",
            d!("/remote-requests/{request}/media"),
            All(&[RemoteControl]),
            Some(json!({"sdp": "v=0"})),
        )
        .absent(),
        row(
            "GET",
            d!("/remote-requests/{request}/ice"),
            All(&[RemoteControl]),
            None,
        )
        .absent(),
        row(
            "POST",
            d!("/remote-requests/{request}/chat"),
            All(&[RemoteControl]),
            Some(json!({"text": "Trial"})),
        )
        .absent(),
        row(
            "GET",
            d!("/remote-requests/{request}/chat/{after}"),
            All(&[RemoteControl]),
            None,
        )
        .absent(),
        row(
            "PUT",
            t!("/unattended-policy"),
            All(&[AccessManage]),
            Some(json!({"enabled": true})),
        ),
        row(
            "PUT",
            d!("/unattended-policy"),
            All(&[AccessManage]),
            Some(json!({"enabled": true, "maintenance_window": null})),
        )
        .on(Which::Server),
        row(
            "POST",
            d!("/unattended-check"),
            All(&[DeviceRead, RemoteView, RemoteControl, RemoteUnattended]),
            Some(unattended.clone()),
        )
        .on(Which::Server),
        row(
            "POST",
            d!("/unattended-requests"),
            All(&[DeviceRead, RemoteView, RemoteControl, RemoteUnattended]),
            Some(unattended),
        )
        .on(Which::Server),
        row(
            "POST",
            t!("/sites"),
            All(&[AccessManage]),
            Some(json!({"name": "New"})),
        ),
        row(
            "POST",
            t!("/groups"),
            All(&[AccessManage]),
            Some(json!({"name": "New", "priority": 1})),
        ),
        row(
            "PUT",
            t!("/groups/{group}/devices/{device}"),
            All(&[AccessManage]),
            None,
        ),
        row(
            "DELETE",
            t!("/groups/{group}/devices/{device}"),
            All(&[AccessManage]),
            None,
        ),
        row(
            "POST",
            t!("/members"),
            All(&[AccessManage]),
            Some(json!({"login": format!("member-{member}")})),
        ),
        row(
            "PUT",
            t!("/members/{operator}"),
            All(&[AccessManage]),
            Some(json!({"enabled": true})),
        ),
        row(
            "POST",
            t!("/assignments"),
            All(&[AccessManage]),
            Some(
                json!({"operator": member, "role": BuiltinRole::Observer.id(), "scope": {"kind": "tenant"}}),
            ),
        ),
        row(
            "DELETE",
            t!("/assignments/{assignment}"),
            All(&[AccessManage]),
            None,
        ),
        row(
            "POST",
            t!("/overrides"),
            All(&[AccessManage]),
            Some(
                json!({"operator": member, "permission": "access.manage", "effect": "deny", "scope": {"kind": "tenant"}}),
            ),
        ),
        row(
            "DELETE",
            t!("/overrides/{rule}"),
            All(&[AccessManage]),
            None,
        ),
        row(
            "POST",
            t!("/quick"),
            All(&[RemoteView, RemoteControl]),
            Some(json!({"code": "000 000 000"})),
        )
        .absent(),
        row("GET", t!("/directory-groups"), All(&[AccessManage]), None),
        row(
            "POST",
            t!("/directory-groups"),
            All(&[AccessManage]),
            Some(json!({
                "directory": own, "group": "helpers", "role": own, "scope": {"kind": "tenant"},
            })),
        ),
        row(
            "DELETE",
            t!("/directory-groups/{mapping}"),
            All(&[AccessManage]),
            None,
        )
        .absent(),
        row(
            "POST",
            t!("/reports"),
            All(&[ReportRead]),
            Some(json!({
                "from": "2026-11-01", "days": 7, "zone": "UTC", "language": "hu", "format": "csv",
            })),
        ),
        row("GET", t!("/report-schedules"), All(&[ReportManage]), None),
        row(
            "POST",
            t!("/report-schedules"),
            All(&[ReportManage]),
            Some(json!({
                "every": "week", "zone": "UTC", "language": "hu", "recipients": ["a@b.example"],
            })),
        ),
        row(
            "DELETE",
            t!("/report-schedules/{schedule}"),
            All(&[ReportManage]),
            None,
        )
        .absent(),
        row("GET", t!("/recordings"), All(&[RecordingRead]), None),
        row(
            "POST",
            t!("/recordings/{recording}/parts/{part}"),
            All(&[RecordingRead]),
            None,
        )
        .absent(),
        row(
            "DELETE",
            t!("/recordings/{recording}"),
            All(&[RecordingManage]),
            None,
        )
        .absent(),
        row(
            "POST",
            t!("/enrollment-tokens"),
            All(&[DeviceEnroll]),
            Some(
                json!({"site_id": null, "platform": "windows", "kind": "workstation", "preapproved": false, "lifetime_hours": 1}),
            ),
        ),
        row(
            "POST",
            t!("/packages"),
            All(&[PackageManage]),
            Some(
                json!({"name": "New", "version": "1", "format": "msi", "signer": "Trial", "size": 10}),
            ),
        ),
        row(
            "PUT",
            t!("/packages/{package}/parts/{part}"),
            All(&[PackageManage]),
            None,
        )
        .any_time(),
        row(
            "POST",
            t!("/packages/{package}"),
            All(&[PackageManage]),
            None,
        ),
        row(
            "DELETE",
            t!("/packages/{package}"),
            All(&[PackageManage]),
            None,
        ),
        row(
            "PUT",
            t!("/patches/{update}/{revision}/{level}/{scope}"),
            All(&[UpdatesManage]),
            Some(json!({"restart": false})),
        ),
        row(
            "DELETE",
            t!("/patches/{update}/{revision}/{level}/{scope}"),
            All(&[UpdatesManage]),
            None,
        ),
        row(
            "PUT",
            t!("/maintenance-windows/{level}/{scope}"),
            All(&[PolicyManage]),
            Some(window),
        ),
        row(
            "DELETE",
            t!("/maintenance-windows/{level}/{scope}"),
            All(&[PolicyManage]),
            None,
        ),
        row(
            "PUT",
            t!("/policies/{level}/{scope}/{key}"),
            All(&[PolicyManage]),
            Some(json!({"value": 9})),
        ),
        row(
            "DELETE",
            t!("/policies/{level}/{scope}/{key}"),
            All(&[PolicyManage]),
            None,
        ),
        row(
            "PUT",
            t!("/alert-recipients"),
            All(&[PolicyManage]),
            Some(json!({"emails": []})),
        ),
        row(
            "POST",
            t!("/alert-channels"),
            All(&[PolicyManage]),
            Some(json!({"kind": "slack", "label": "New", "url": "https://localhost:1/hook"})),
        ),
        row(
            "POST",
            t!("/alert-channels/{channel}/test"),
            All(&[PolicyManage]),
            None,
        ),
        row(
            "DELETE",
            t!("/alert-channels/{channel}"),
            All(&[PolicyManage]),
            None,
        ),
        row(
            "POST",
            t!("/alerts/{alert}/acknowledge"),
            All(&[AlertAcknowledge]),
            None,
        ),
        row(
            "PUT",
            t!("/directory-connector"),
            All(&[DirectoryDiscover]),
            Some(
                json!({"device_id": own, "domain": "example.com", "url": "ldaps://dc.example.com", "ca_pem": "x", "base_dns": ["DC=example,DC=com"]}),
            ),
        ),
        row(
            "POST",
            t!("/scripts"),
            All(&[ScriptManage]),
            Some(json!({"name": "New", "version": version})),
        ),
        row(
            "POST",
            t!("/scripts/{script}/versions"),
            All(&[ScriptManage]),
            Some(json!({"base": 1, "version": version})),
        ),
        row(
            "POST",
            d!("/script-runs"),
            All(&[ScriptExecute]),
            Some(json!({"script": own, "version": 1})),
        ),
        row(
            "DELETE",
            d!("/script-runs/{run}"),
            All(&[ScriptExecute]),
            None,
        )
        .any_time(),
        row(
            "POST",
            t!("/script-jobs"),
            All(&[ScriptExecute]),
            Some(
                json!({"script": own, "version": 1, "devices": [own], "every": "once", "zone": "UTC", "window_seconds": 600}),
            ),
        ),
        row(
            "DELETE",
            t!("/script-jobs/{job}"),
            All(&[ScriptExecute]),
            None,
        )
        .any_time(),
        row(
            "POST",
            t!("/remediations"),
            All(&[ScriptExecute]),
            Some(
                json!({"alert_kind": "health.services", "severity": "critical", "level": "tenant", "scope": own, "script": own, "version": 1, "delay_seconds": 0, "max_runs": 1, "pause_seconds": 600, "hourly": 1, "outside_window": false}),
            ),
        ),
        row(
            "PUT",
            t!("/remediations/{rule}"),
            All(&[ScriptExecute]),
            Some(json!({"enabled": true})),
        ),
        row(
            "DELETE",
            t!("/remediations/{rule}"),
            All(&[ScriptExecute]),
            None,
        )
        .any_time(),
        row(
            "PUT",
            t!("/scripts/{script}"),
            All(&[ScriptManage]),
            Some(json!({"name": "Renamed", "archived": true})),
        ),
        row(
            "POST",
            d!("/restarts"),
            All(&[UpdatesManage]),
            Some(
                json!({"confirm": "PC", "warning_seconds": 60, "postponements": 0, "outside_window": true, "wait_seconds": 600}),
            ),
        ),
        row(
            "DELETE",
            d!("/restarts/{restart}"),
            All(&[UpdatesManage]),
            None,
        )
        .any_time(),
        row(
            "DELETE",
            d!("/terminals/{terminal}"),
            All(&[TerminalExecute]),
            None,
        )
        .any_time(),
        row("POST", d!("/domain-join/units"), All(&[DomainJoin]), None),
        row(
            "POST",
            d!("/domain-join"),
            All(&[DomainJoin]),
            Some(json!({"unit": "OU=PC,DC=example,DC=com", "name": "PC"})),
        ),
        row(
            "POST",
            d!("/domain-join/start"),
            All(&[DomainJoin]),
            Some(json!({"check": own, "reuse": false})),
        ),
        row(
            "DELETE",
            d!("/domain-join/{join}"),
            All(&[DomainJoin]),
            None,
        )
        .any_time(),
        row("POST", d!("/refresh"), All(&[MonitorRead]), None),
        row("POST", d!("/approve"), All(&[DeviceEnroll]), None).on(Which::Waiting(0)),
        row("POST", d!("/reject"), All(&[DeviceEnroll]), None).on(Which::Waiting(1)),
        row("POST", d!("/revoke"), All(&[DeviceEnroll]), None),
        row(
            "POST",
            t!("/emergency-stop"),
            All(&[EmergencyStop]),
            Some(json!({"reason": "Trial"})),
        )
        .any_time(),
        row("DELETE", t!("/emergency-stop"), All(&[EmergencyStop]), None),
        row("GET", "/api/platform/emergency-stop", PlatformAdmin, None),
        row("GET", "/api/platform/backup", PlatformAdmin, None),
        row("GET", "/api/platform/operators", PlatformAdmin, None),
        row("GET", "/api/platform/providers", PlatformAdmin, None),
        row(
            "POST",
            "/api/platform/providers",
            PlatformAdmin,
            Some(json!({
                "tenant": own, "kind": "entra", "domain": "trial.example",
                "issuer": "https://localhost:1/x", "client_id": "x", "client_secret": "x",
            })),
        ),
        row(
            "PUT",
            "/api/platform/providers/{provider}/secret",
            PlatformAdmin,
            Some(json!({"client_secret": "x"})),
        )
        .absent(),
        row(
            "DELETE",
            "/api/platform/providers/{provider}",
            PlatformAdmin,
            None,
        )
        .absent(),
        row(
            "PUT",
            "/api/platform/operators/{operator}",
            PlatformAdmin,
            Some(json!({"enabled": false, "platform_admin": false})),
        ),
        row(
            "POST",
            "/api/platform/operators/{operator}/recovery",
            PlatformAdmin,
            Some(json!({"forget_passkeys": true})),
        )
        // The one before has just ended this account.
        .absent(),
        row("GET", "/api/platform/agent-releases", PlatformAdmin, None),
        row(
            "POST",
            "/api/platform/audit/search",
            PlatformAdmin,
            Some(json!({})),
        )
        .any_time(),
        row("POST", "/api/platform/audit/verify", PlatformAdmin, None).any_time(),
        row(
            "POST",
            "/api/platform/agent-releases",
            PlatformAdmin,
            Some(json!({"release": "{}", "signature": ""})),
        ),
        row(
            "PUT",
            "/api/platform/agent-releases/{version}/{platform}/parts/{part}",
            PlatformAdmin,
            None,
        )
        .any_time(),
        row(
            "POST",
            "/api/platform/agent-releases/{version}/stage",
            PlatformAdmin,
            Some(json!({"stage": "test"})),
        ),
        row(
            "POST",
            "/api/admin/tenants",
            PlatformAdmin,
            Some(json!({"name": "New customer"})),
        ),
        row(
            "POST",
            "/api/admin/operators",
            PlatformAdmin,
            Some(json!({"login": "newcomer", "display_name": "New"})),
        ),
        row(
            "POST",
            "/api/platform/emergency-stop",
            PlatformAdmin,
            Some(json!({"reason": "Trial"})),
        )
        .any_time(),
        row(
            "DELETE",
            "/api/platform/emergency-stop",
            PlatformAdmin,
            None,
        ),
        row("DELETE", "/api/sessions/{id}", SignIn, None).absent(),
        row("GET", "/api/account/push", SignIn, None),
        row(
            "POST",
            "/api/account/push",
            SignIn,
            Some(json!({
                "endpoint": "x", "p256dh": "x", "auth": "x", "label": "x",
                "language": "hu", "severity": "critical", "details": false,
            })),
        ),
        row(
            "POST",
            "/api/account/push/{subscription}/test",
            SignIn,
            None,
        )
        .absent(),
        row("DELETE", "/api/account/push/{subscription}", SignIn, None).absent(),
        row("POST", "/api/account/passkeys/start", SignIn, None),
        row("POST", "/api/account/passkeys/finish", SignIn, None),
        row("POST", "/api/session/logout", SignIn, None),
    ]
}

/// Open to strangers, because it is how they sign in, or a socket with a check of its own that
/// the trials of live updates, terminals and background tools cover.
const ELSEWHERE: [&str; 13] = [
    "POST /api/auth/passkey/start",
    "POST /api/auth/passkey/finish",
    "POST /api/auth/password",
    "POST /api/auth/recovery",
    "POST /api/auth/directory",
    "POST /api/auth/oidc/start",
    "POST /api/auth/oidc/finish",
    "POST /oidc/callback",
    "POST /api/setup/start",
    "POST /api/setup/finish",
    "GET /api/session/socket",
    "GET /api/tenants/{id}/devices/{device}/terminal",
    "GET /api/tenants/{id}/devices/{device}/tools",
];

/// Each method and path in the source of the router.
fn routes(source: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for part in source.split(".route(").skip(1) {
        let mut depth = 1;
        let end = part
            .find(|c| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                depth == 0
            })
            .unwrap();
        let route = &part[..end];
        let Some(path) = route.split('"').nth(1) else {
            continue;
        };
        for method in ["get", "post", "put", "delete", "patch"] {
            let called = route
                .match_indices(&format!("{method}("))
                .any(|(at, _)| !route[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
            if called {
                found.insert(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    found
}

/// The route a row stands for, although it may name one of several decisions.
fn matches(route: &str, row: &Row) -> bool {
    let (method, path) = route.split_once(' ').unwrap();
    let (ours, theirs): (Vec<_>, Vec<_>) =
        (row.path.split('/').collect(), path.split('/').collect());
    method == row.method
        && ours.len() == theirs.len()
        && ours
            .iter()
            .zip(&theirs)
            .all(|(our, their)| our == their || (*their == "{decision}" && !our.starts_with('{')))
}

fn complete(rows: &[Row]) {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut listed = BTreeSet::new();
    let mut folders = vec![std::path::PathBuf::from(source)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                listed.extend(routes(&text).into_iter().filter(|r| r.contains(" /api/")));
            }
        }
    }
    assert!(listed.len() > 100, "{listed:?}");
    let forgotten: Vec<_> = listed
        .iter()
        .filter(|route| !ELSEWHERE.contains(&route.as_str()))
        .filter(|route| !rows.iter().any(|row| matches(route, row)))
        .collect();
    assert!(
        forgotten.is_empty(),
        "without a boundary here: {forgotten:?}"
    );
    for row in rows {
        assert!(
            listed.iter().any(|route| matches(route, row)),
            "no longer there: {} {}",
            row.method,
            row.path
        );
    }
}

/// Everything the routes name, under one number wherever that is possible.
async fn fixture(
    admin: &mut PgConnection,
    tenant: Uuid,
    server: Uuid,
    waiting: [Uuid; 2],
    member: Uuid,
) {
    let sql = format!("
INSERT INTO midas.tenants (id, name, unattended_enabled) VALUES ('{tenant}', 'Boundaries', true);
INSERT INTO midas.operators (id, login, display_name) VALUES ('{member}', 'member-{member}', 'Member');
INSERT INTO midas.tenant_memberships (tenant_id, operator_id, enabled) VALUES ('{tenant}', '{member}', true);
INSERT INTO midas.role_assignments (tenant_id, id, operator_id, role_id) VALUES ('{tenant}', '{tenant}', '{member}', '{observer}');
INSERT INTO midas.permission_overrides (tenant_id, id, operator_id, permission, effect) VALUES ('{tenant}', '{tenant}', '{member}', 'audit.read', 'deny');
INSERT INTO midas.device_groups (tenant_id, id, name) VALUES ('{tenant}', '{tenant}', 'Group');
INSERT INTO midas.devices (tenant_id, id, name, kind, platform) VALUES ('{tenant}', '{tenant}', 'PC', 'workstation', 'windows'), ('{tenant}', '{server}', 'SRV', 'server', 'windows');
UPDATE midas.devices SET unattended_enabled = true WHERE id = '{server}';
INSERT INTO midas.devices (tenant_id, id, name, kind, platform, enrollment) VALUES ('{tenant}', '{first}', 'NEW1', 'workstation', 'windows', 'pending'), ('{tenant}', '{second}', 'NEW2', 'workstation', 'windows', 'pending');
INSERT INTO midas.enrollment_requests (id, digest, tenant_id, device_id, csr, expires_at) SELECT id, sha256('x'), tenant_id, id, sha256('a') || sha256('b'), clock_timestamp() + interval '1 day' FROM midas.devices WHERE id IN ('{first}', '{second}');
INSERT INTO midas.directory_connectors (tenant_id, device_id, domain, url, ca_pem, base_dns) VALUES ('{tenant}', '{server}', 'example.com', 'ldaps://dc.example.com', repeat('x', 64), ARRAY['DC=example,DC=com']);
INSERT INTO midas.agent_releases (version, rank, release, signature, created_by) VALUES ('0.9.0', '{{0,9,0}}', '{{}}', '', '{member}');
INSERT INTO midas.agent_release_files (version, platform, name, size, sha256) VALUES ('0.9.0', 'windows-x64-msi', 'agent.msi', 10, sha256('x'));
INSERT INTO midas.scripts (tenant_id, id, name) VALUES ('{tenant}', '{tenant}', 'Script');
INSERT INTO midas.script_versions (tenant_id, script_id, version, language, body, parameters, timeout_seconds, sha256) VALUES ('{tenant}', '{tenant}', 1, 'cmd', 'ver', '[]', 60, sha256('ver'));
INSERT INTO midas.script_jobs (tenant_id, id, script_id, version, parameters, operator_id, starts_at, every, zone, window_seconds, next_at) VALUES ('{tenant}', '{tenant}', '{tenant}', 1, '[]', '{member}', clock_timestamp() + interval '1 day', 'once', 'UTC', 600, clock_timestamp() + interval '1 day');
INSERT INTO midas.script_job_devices (tenant_id, job_id, device_id) VALUES ('{tenant}', '{tenant}', '{tenant}');
INSERT INTO midas.script_runs (tenant_id, id, device_id, script_id, version, operator_id, parameters, status) VALUES ('{tenant}', '{tenant}', '{tenant}', '{tenant}', 1, '{member}', '[]', 'pending');
INSERT INTO midas.remediations (tenant_id, id, alert_kind, severity, level, scope_id, script_id, version, parameters, operator_id, delay_seconds, max_runs, pause_seconds, hourly, outside_window, enabled) VALUES ('{tenant}', '{tenant}', 'health.updates', 'critical', 'tenant', '{tenant}', '{tenant}', 1, '[]', '{member}', 0, 1, 600, 1, false, false);
INSERT INTO midas.alerts (tenant_id, id, device_id, kind, severity, summary) VALUES ('{tenant}', '{tenant}', '{tenant}', 'health.updates', 'warning', 'Old');
INSERT INTO midas.alert_channels (tenant_id, id, kind, label, host, sealed) VALUES ('{tenant}', '{tenant}', 'teams', 'Team', 'example.com', sha256('a') || sha256('b'));
INSERT INTO midas.packages (tenant_id, id, name, version, format, signer, arguments, success_codes, size, created_by) VALUES ('{tenant}', '{tenant}', 'Package', '1', 'msi', 'Trial', '[]', '{{0}}', 10, '{member}');
INSERT INTO midas.device_patches (tenant_id, device_id, update_id, revision, title, articles, severity, bytes, restart, terms, interactive) VALUES ('{tenant}', '{tenant}', '{tenant}', 1, 'Update', '{{}}', 'critical', 1, 'never', false, false);
INSERT INTO midas.device_restarts (tenant_id, id, device_id, operator_id, warning_seconds, postponements, outside_window, expires_at) VALUES ('{tenant}', '{tenant}', '{tenant}', '{member}', 60, 0, true, clock_timestamp() + interval '1 day');
INSERT INTO midas.terminals (tenant_id, id, device_id, operator_id, shell, run_as, identity) VALUES ('{tenant}', '{tenant}', '{tenant}', '{member}', 'cmd', 'service', 'SYSTEM');
INSERT INTO midas.domain_checks (tenant_id, id, device_id, connector_revision, domain, unit, name, current_name, ready, items) VALUES ('{tenant}', '{tenant}', '{tenant}', 1, 'example.com', 'OU=PC,DC=example,DC=com', 'PC', 'PC', true, '[]');
INSERT INTO midas.domain_joins (tenant_id, id, device_id, connector_id, check_id, operator_id, domain, unit, name, reuse) VALUES ('{tenant}', '{tenant}', '{tenant}', '{server}', '{tenant}', '{member}', 'example.com', 'OU=PC,DC=example,DC=com', 'PC', false);
", observer = BuiltinRole::Observer.id(), first = waiting[0], second = waiting[1]);
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(admin)
        .await
        .unwrap();
}

struct Trial {
    app: Router,
    tenant: Uuid,
    server: Uuid,
    waiting: [Uuid; 2],
    member: Uuid,
}

impl Trial {
    fn path(&self, row: &Row) -> String {
        let device = match row.device {
            Which::Workstation => self.tenant,
            Which::Server => self.server,
            Which::Waiting(index) => self.waiting[index],
        };
        let mut path = row
            .path
            .replace("{device}", &device.to_string())
            .replace("{operator}", &self.member.to_string())
            .replace("{revision}", "1")
            .replace("{part}", "0")
            .replace("{after}", "0")
            .replace("{level}", "tenant")
            .replace("{key}", "alerts.offline_minutes")
            .replace("{platform}", "windows-x64-msi")
            .replace(
                "{version}",
                if row.path.contains("agent-releases") {
                    "0.9.0"
                } else {
                    "1"
                },
            );
        while let (Some(from), Some(to)) = (path.find('{'), path.find('}')) {
            path.replace_range(from..=to, &self.tenant.to_string());
        }
        path
    }

    async fn ask(&self, row: &Row, client: Option<&Client>) -> (StatusCode, String) {
        let path = self.path(row);
        let (status, body, _) =
            call(&self.app, row.method, &path, client, row.body.clone(), &[]).await;
        (
            status,
            body["error"].as_str().unwrap_or_default().to_owned(),
        )
    }
}

fn turned_away((status, error): &(StatusCode, String)) -> bool {
    [StatusCode::UNAUTHORIZED, StatusCode::NOT_FOUND].contains(status)
        || error == "fresh_passkey_required"
        || error == "forbidden"
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let (tenant, other, server) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (member, waiting) = (Uuid::new_v4(), [Uuid::new_v4(), Uuid::new_v4()]);
    let rows = rows(tenant, member);
    complete(&rows);
    fixture(admin, tenant, server, waiting, member).await;
    sqlx::query("INSERT INTO midas.tenants (id, name) VALUES ($1, 'Another')")
        .bind(other)
        .execute(&mut *admin)
        .await
        .unwrap();

    let (ca, _, key) = authority("Boundaries agent CA");
    let enrollment = Arc::new(Enrollment::new(
        database,
        Authority::from_pem(&ca.pem(), &key).unwrap(),
    ));
    let folder = std::env::temp_dir().join(format!("midas-boundaries-{}", Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    enrollment.set_packages(Store::open(folder.clone(), 1 << 20, 1 << 20).unwrap());
    enrollment.set_releases(Vec::new(), &folder).unwrap();
    enrollment.set_recordings(
        midas_server::recordings::Store::open(folder.clone(), &[4; 32], 1 << 20).unwrap(),
    );
    // Nothing here leaves this machine.
    let webhooks = Webhooks::for_tests(&[3; 32], roots(&ca), "localhost");
    enrollment.set_push(midas_server::push::Pusher::for_tests(
        &[3; 32],
        &Url::parse(ORIGIN).unwrap(),
        roots(&ca),
        "localhost",
    ));
    enrollment.set_webhooks(Arc::new(webhooks));
    let mut config = AuthConfig::new(Url::parse(ORIGIN).unwrap(), Zeroizing::new([5; 32]));
    config.account_attempts = 300;
    config.source_attempts = 1000;
    let web = Arc::new(
        WebAuth::new(database, config, SessionConfig::default(), 4)
            .await
            .unwrap()
            .with_enrollment(enrollment),
    );
    let policy = Authorizer::new(database);
    let app = router(web.clone());
    let stranger = admin_of(&web, &policy, other, &format!("stranger-{other}")).await;

    // Has every right but one, has only that one, and runs the platform.
    let mut people = Vec::new();
    for name in ["lacking", "holding", "platform"] {
        let login = format!("{name}-{tenant}");
        let (id, mut key) = operator(&web, &login, name).await;
        policy
            .set_membership(tenant, id, true, Actor::SYSTEM)
            .await
            .unwrap();
        let stale = passkey(&app, &login, &mut key).await;
        sqlx::query("UPDATE midas.browser_sessions SET authenticated_at = authenticated_at - interval '2 hours' WHERE operator_id = $1")
            .bind(id).execute(&mut *admin).await.unwrap();
        let recent = passkey(&app, &login, &mut key).await;
        people.push((id, stale, recent));
    }
    let [lacking, holding, platform] = &people[..] else {
        unreachable!()
    };
    policy
        .assign_role(
            tenant,
            lacking.0,
            BuiltinRole::Administrator.id(),
            Scope::Tenant,
            Actor::SYSTEM,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE midas.operators SET platform_admin = true WHERE id = $1")
        .bind(platform.0)
        .execute(&mut *admin)
        .await
        .unwrap();

    let trial = Trial {
        app,
        tenant,
        server,
        waiting,
        member,
    };
    let rule = |permission, effect| Rule { permission, effect };
    let mut wrong = Vec::new();
    for row in &rows {
        let name = format!("{} {}", row.method, row.path);
        let mut check = |who: &str, right: bool, answer: &(StatusCode, String)| {
            if !right {
                wrong.push(format!("{name}: {who} got {answer:?}"));
            }
        };
        let answer = trial.ask(row, None).await;
        check(
            "somebody without a session",
            answer.0 == StatusCode::UNAUTHORIZED,
            &answer,
        );
        if row.method != "GET" {
            let path = trial.path(row);
            for (what, header) in [
                (
                    "a request from another page",
                    ("origin", "https://evil.example"),
                ),
                (
                    "a request without the page's token",
                    ("x-csrf-token", "forged"),
                ),
            ] {
                let cookie = platform.2.cookie();
                let origin = if header.0 == "origin" {
                    header.1
                } else {
                    ORIGIN
                };
                let token = if header.0 == "origin" {
                    platform.2.csrf()
                } else {
                    header.1
                };
                let status = forged(&trial.app, row, &path, cookie, origin, token).await;
                check(
                    what,
                    status == StatusCode::FORBIDDEN,
                    &(status, String::new()),
                );
            }
        }
        let (rights, one_is_enough): (&[Permission], bool) = match row.needs {
            Needs::All(rights) => (rights, false),
            Needs::Any(rights) => (rights, true),
            _ => (&[], false),
        };
        if !matches!(row.needs, Needs::SignIn) {
            let answer = trial.ask(row, Some(&stranger)).await;
            check(
                "another customer's administrator",
                turned_away(&answer),
                &answer,
            );
        }
        if matches!(row.needs, Needs::PlatformAdmin) {
            let answer = trial.ask(row, Some(&lacking.2)).await;
            check("a customer's administrator", turned_away(&answer), &answer);
        }
        let missing: Vec<&[Permission]> = if one_is_enough {
            vec![rights]
        } else {
            rights.chunks(1).collect()
        };
        for without in missing {
            let mut denials = Vec::new();
            for right in without {
                let denial = policy
                    .override_permission(
                        tenant,
                        lacking.0,
                        Scope::Tenant,
                        rule(*right, Effect::Deny),
                        Actor::SYSTEM,
                    )
                    .await
                    .unwrap();
                denials.push(denial);
            }
            let answer = trial.ask(row, Some(&lacking.2)).await;
            check(
                &format!("everything but {without:?}"),
                turned_away(&answer),
                &answer,
            );
            for denial in denials {
                policy
                    .remove_override(tenant, denial, Actor::SYSTEM)
                    .await
                    .unwrap();
            }
        }
        let who = match row.needs {
            Needs::PlatformAdmin => platform,
            _ => holding,
        };
        let enough: Vec<&[Permission]> = if one_is_enough {
            rights.chunks(1).collect()
        } else {
            vec![rights]
        };
        for with in enough {
            let mut grants = Vec::new();
            for right in with {
                let grant = policy
                    .override_permission(
                        tenant,
                        who.0,
                        Scope::Tenant,
                        rule(*right, Effect::Allow),
                        Actor::SYSTEM,
                    )
                    .await
                    .unwrap();
                grants.push(grant);
            }
            let mut client = &who.1;
            if row.fresh {
                let answer = trial.ask(row, Some(&who.1)).await;
                check(
                    "an old sign-in",
                    answer.1 == "fresh_passkey_required",
                    &answer,
                );
                client = &who.2;
            }
            let answer = trial.ask(row, Some(client)).await;
            check(
                &format!("exactly {with:?}"),
                turned_away(&answer) == row.absent,
                &answer,
            );
            for grant in grants {
                policy
                    .remove_override(tenant, grant, Actor::SYSTEM)
                    .await
                    .unwrap();
            }
        }
    }
    let _ = std::fs::remove_dir_all(folder);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

async fn forged(
    app: &Router,
    row: &Row,
    path: &str,
    cookie: &str,
    origin: &str,
    token: &str,
) -> StatusCode {
    use axum::{body::Body, extract::ConnectInfo, http::Request};
    use tower::ServiceExt;

    let request = Request::builder()
        .method(row.method)
        .uri(path)
        .extension(ConnectInfo(
            "198.51.100.94:40000"
                .parse::<std::net::SocketAddr>()
                .unwrap(),
        ))
        .header("origin", origin)
        .header("cookie", cookie)
        .header("x-csrf-token", token)
        .header("content-type", "application/json")
        .body(
            row.body
                .as_ref()
                .map_or_else(Body::empty, |body| Body::from(body.to_string())),
        )
        .unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}
