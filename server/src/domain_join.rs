//! Looking before a device joins the customer's domain. The device itself and the customer's
//! connector are asked, one after the other; nothing is changed on either or in the directory.
//! Reading the directory for discovery and joining a device are separate rights.

use std::time::Duration;

use midas_protocol::{
    Body, DirectoryAssignment,
    directory::within,
    domain::{Check, Checked, Existing, Membership, Units, UnitsFound, valid_computer_name},
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    script_runs::{Offers, Order},
};

type Result<T> = std::result::Result<T, AccessError>;

/// Finding a domain controller and the directory may both take a while.
const ANSWER: Duration = Duration::from_secs(60);
/// Kerberos refuses a clock that is further away.
const MAX_SKEW: i64 = 300;
const NOTICED_SKEW: i64 = 60;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckRequest {
    /// The distinguished name of the organizational unit.
    pub unit: String,
    /// The computer's name in the domain.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    Warning,
    Failed,
}

/// One thing looked at; `code` says what was found and `detail` names it.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: &'static str,
    pub state: State,
    pub code: String,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub domain: String,
    pub connector: String,
    pub bases: Vec<String>,
    /// The agent of the device lets operators join it.
    pub target_ready: bool,
    /// The connector holds an account for joining.
    pub connector_ready: bool,
    /// The connector can also create the computer; only a Windows one can.
    pub connector_creates: bool,
    pub last: Option<CheckView>,
    pub join: Option<crate::domain_package::JoinView>,
}

#[derive(Debug, Serialize)]
pub struct UnitList {
    pub units: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct CheckView {
    pub id: Uuid,
    pub customer: String,
    pub device: String,
    pub operator: Option<String>,
    pub domain: String,
    pub unit: String,
    pub name: String,
    pub current_name: String,
    pub ready: bool,
    #[serde(serialize_with = "crate::alerts::json")]
    pub items: String,
    pub created_at: i64,
}
crate::database::postgres_row!(CheckView {
    id,
    customer,
    device,
    operator,
    domain,
    unit,
    name,
    current_name,
    ready,
    items,
    created_at
});

struct Connector {
    device: Uuid,
    name: String,
    capabilities: Vec<String>,
    assignment: DirectoryAssignment,
}

/// Why an agent could not be asked, as an item's code.
type Unasked = &'static str;

fn item(id: &'static str, state: State, code: &str, detail: impl Into<String>) -> Item {
    Item {
        id,
        state,
        code: code.into(),
        detail: detail.into(),
    }
}

/// What the device's own answer means for joining it to `domain` as `name`.
fn judge_device(checked: &Checked, domain: &str, name: &str) -> Vec<Item> {
    use State::{Failed, Ok, Warning};
    let mut items = vec![if checked.joinable {
        item("edition", Ok, "fits", &checked.edition)
    } else {
        item("edition", Failed, "home", &checked.edition)
    }];
    items.push(match checked.membership() {
        Membership::Workgroup => item("membership", Ok, "workgroup", ""),
        // Neither is retried or moved by itself.
        Membership::Domain if checked.domain.eq_ignore_ascii_case(domain) => {
            item("membership", Failed, "already_member", &checked.domain)
        }
        Membership::Domain => item("membership", Failed, "other_domain", &checked.domain),
        Membership::Unknown => item("membership", Failed, "unknown", ""),
    });
    if checked.controller.is_empty() {
        let code = checked.controller_error.to_string();
        items.push(item("dns", Failed, "no_controller", code));
    } else {
        items.push(item("dns", Ok, "found", &checked.controller));
        let closed: Vec<String> = checked.closed_ports.iter().map(u32::to_string).collect();
        items.push(if closed.is_empty() {
            item("network", Ok, "open", "")
        } else {
            item("network", Failed, "closed", closed.join(", "))
        });
        items.push(match checked.clock_ahead {
            Some(ahead) if ahead.saturating_abs() > MAX_SKEW => {
                item("time", Failed, "too_far", ahead.to_string())
            }
            Some(ahead) if ahead.saturating_abs() > NOTICED_SKEW => {
                item("time", Warning, "off", ahead.to_string())
            }
            Some(ahead) => item("time", Ok, "close", ahead.to_string()),
            None => item("time", Warning, "unknown", ""),
        });
    }
    items.push(if checked.restart_pending {
        item("restart", Warning, "pending", "")
    } else {
        item("restart", Ok, "none", "")
    });
    items.push(if checked.host_name.eq_ignore_ascii_case(name) {
        item("name", Ok, "same", &checked.host_name)
    } else {
        item("name", Warning, "rename", &checked.host_name)
    });
    items
}

/// What the directory says about the unit and the name.
fn judge_unit(found: &UnitsFound) -> Vec<Item> {
    use State::{Failed, Ok, Warning};
    if !found.error.is_empty() {
        return vec![item("unit", Failed, &found.error, "")];
    }
    if !found.found {
        return vec![item("unit", Failed, "missing", "")];
    }
    vec![
        item("unit", Ok, "found", ""),
        if found.may_create {
            item("right", Ok, "granted", "")
        } else {
            item("right", Failed, "missing", "")
        },
        match found.existing() {
            Existing::None => item("account", Ok, "none", ""),
            // Windows takes it over only for its creator or with a policy.
            Existing::Here => item("account", Warning, "exists", ""),
            Existing::Elsewhere => item("account", Failed, "elsewhere", ""),
            Existing::Unknown => item("account", Failed, "unknown", ""),
        },
    ]
}

fn known_error(code: &str) -> bool {
    code.len() <= 32
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

impl Enrollment {
    async fn joiner(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        target: Target,
        fresh: bool,
    ) -> Result<SessionInfo> {
        let identity = sessions.validate(token, false).await?;
        let permission = Permission::DomainJoin;
        if fresh {
            self.authorizer
                .authorize_identity(&identity, target, permission)
                .await?;
        } else {
            self.authorizer
                .authorize_view(&identity, target, permission)
                .await?;
        }
        Ok(identity)
    }

    async fn joining_connector(&self, tenant: Uuid) -> Result<Option<Connector>> {
        type Row = (
            Uuid,
            String,
            Vec<String>,
            i64,
            String,
            String,
            String,
            Vec<String>,
        );
        let mut tx = self.tenant_tx(tenant).await?;
        let row: Option<Row> = sqlx::query_as("SELECT c.device_id, d.name, d.capabilities, c.revision, c.domain, c.url, c.ca_pem, c.base_dns FROM midas.directory_connectors c JOIN midas.devices d ON d.tenant_id = c.tenant_id AND d.id = c.device_id WHERE d.enrollment = 'active'")
            .fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        let Some((device, name, capabilities, revision, domain, url, ca_pem, base_dns)) = row
        else {
            return Ok(None);
        };
        Ok(Some(Connector {
            device,
            name,
            capabilities,
            assignment: DirectoryAssignment {
                revision: u64::try_from(revision).map_err(|_| AccessError::Unavailable)?,
                domain,
                url,
                ca_pem,
                base_dns,
            },
        }))
    }

    /// Asks one agent one question, in the place of a script run.
    pub(crate) async fn ask_agent(
        &self,
        identity: AgentIdentity,
        offered: impl Fn(&Offers) -> bool,
        question: impl FnOnce(Vec<u8>) -> Body,
    ) -> std::result::Result<Body, Unasked> {
        let reserved = match self.script_agents.reserve(identity) {
            Ok(reserved) if offered(&reserved.offers) => reserved,
            Ok(_) => return Err("not_enabled"),
            Err(AccessError::Conflict) => return Err("busy"),
            Err(_) => return Err("offline"),
        };
        let run = Uuid::new_v4();
        let (inbound, mut messages) = mpsc::unbounded_channel();
        let order = Order::Open {
            run,
            inbound,
            message: Box::new(question(run.as_bytes().to_vec())),
        };
        if reserved.orders.send(order).await.is_err() {
            return Err("offline");
        }
        match tokio::time::timeout(ANSWER, messages.recv()).await {
            Ok(Some(answer)) => Ok(answer),
            Ok(None) => Err("offline"),
            Err(_) => Err("no_answer"),
        }
    }

    async fn ask_units(
        &self,
        tenant: Uuid,
        connector: &Connector,
        unit: &str,
        name: &str,
    ) -> std::result::Result<UnitsFound, Unasked> {
        let identity = AgentIdentity {
            tenant,
            device: connector.device,
        };
        let question = |run| {
            Body::DomainUnits(Units {
                run,
                directory: Some(connector.assignment.clone()),
                unit: unit.into(),
                name: name.into(),
            })
        };
        let answer = self
            .ask_agent(identity, |offers| offers.domain_units, question)
            .await?;
        match answer {
            Body::DomainUnitsFound(found) if known_error(&found.error) => Ok(found),
            _ => Err("no_answer"),
        }
    }

    /// The domain a device of this customer would join, and the latest check.
    pub async fn join_plan(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<Option<Plan>> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.joiner(sessions, token, target, false).await?;
        let Some(connector) = self.joining_connector(tenant).await? else {
            return Ok(None);
        };
        let mut tx = self.tenant_tx(tenant).await?;
        let capabilities: Vec<String> =
            sqlx::query_scalar("SELECT capabilities FROM midas.devices WHERE id = $1")
                .bind(device)
                .fetch_one(&mut *tx)
                .await?;
        let last = sqlx::query_as(concat!(
            "SELECT c.id, t.name AS customer, d.name AS device, o.display_name AS operator, c.domain, c.unit, c.name, c.current_name, c.ready, c.items::text AS items, extract(epoch FROM c.created_at)::bigint AS created_at FROM midas.domain_checks c JOIN midas.tenants t ON t.id = c.tenant_id JOIN midas.devices d ON d.tenant_id = c.tenant_id AND d.id = c.device_id LEFT JOIN midas.operators o ON o.id = c.operator_id",
            " WHERE c.device_id = $1 ORDER BY c.created_at DESC, c.id LIMIT 1"
        ))
        .bind(device)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        let has = |capabilities: &[String], name: &str| capabilities.iter().any(|c| c == name);
        Ok(Some(Plan {
            target_ready: has(&capabilities, midas_protocol::domain::CHECK_CAPABILITY),
            connector_ready: has(
                &connector.capabilities,
                midas_protocol::domain::UNITS_CAPABILITY,
            ),
            connector_creates: has(
                &connector.capabilities,
                midas_protocol::domain::PROVISION_CAPABILITY,
            ),
            join: self.latest_join(tenant, device).await?,
            domain: connector.assignment.domain,
            bases: connector.assignment.base_dns,
            connector: connector.name,
            last,
        }))
    }

    /// The organizational units the connector may offer, read as the joining account.
    pub async fn join_units(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<UnitList> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.joiner(sessions, token, target, true).await?;
        let connector = self
            .joining_connector(tenant)
            .await?
            .ok_or(AccessError::Denied)?;
        let found =
            self.ask_units(tenant, &connector, "", "")
                .await
                .map_err(|code| match code {
                    "busy" => AccessError::Conflict,
                    _ => AccessError::Offline,
                })?;
        if !found.error.is_empty() {
            tracing::warn!(error = found.error, "organizational units not listed");
            return Err(AccessError::Unavailable);
        }
        // The connector is not trusted to keep to the boundary.
        let mut units = found.units;
        units.truncate(midas_protocol::domain::MAX_UNITS);
        units.retain(|unit| {
            connector
                .assignment
                .base_dns
                .iter()
                .any(|base| within(unit, base))
        });
        Ok(UnitList {
            units,
            truncated: found.truncated,
        })
    }

    /// Looks at the device and the unit, and keeps what was found.
    pub async fn check_join(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        request: &CheckRequest,
    ) -> Result<()> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let identity = self.joiner(sessions, token, target, true).await?;
        self.halt.check(tenant)?;
        let connector = self
            .joining_connector(tenant)
            .await?
            .ok_or(AccessError::Conflict)?;
        let assignment = &connector.assignment;
        let unit = request.unit.trim();
        let name = request.name.trim();
        let inside = unit.chars().count() <= midas_protocol::directory::MAX_DN_CHARS
            && assignment.base_dns.iter().any(|base| within(unit, base));
        if !inside || !valid_computer_name(name) {
            return Err(AccessError::InvalidInput);
        }
        let domain = assignment.domain.clone();
        let agent = AgentIdentity { tenant, device };
        let question = |run| {
            Body::DomainCheck(Check {
                run,
                domain: domain.clone(),
            })
        };
        let answer = self
            .ask_agent(agent, |offers| offers.domain_check, question)
            .await;
        let (mut items, current) = match answer {
            Ok(Body::DomainChecked(checked)) => (
                judge_device(&checked, &domain, name),
                checked.host_name.chars().take(64).collect(),
            ),
            Ok(_) => (
                vec![item("device", State::Failed, "no_answer", "")],
                String::new(),
            ),
            Err(code) => (vec![item("device", State::Failed, code, "")], String::new()),
        };
        items.extend(match self.ask_units(tenant, &connector, unit, name).await {
            Ok(found) => judge_unit(&found),
            Err(code) => vec![item("connector", State::Failed, code, &connector.name)],
        });
        // What an agent wrote stays short, whatever it was.
        for item in &mut items {
            item.detail = item
                .detail
                .chars()
                .filter(|c| *c != '\0')
                .take(256)
                .collect();
        }
        let ready = items.iter().all(|item| item.state != State::Failed);
        let kept = serde_json::to_string(&items).map_err(|_| AccessError::Unavailable)?;
        let id = Uuid::new_v4();
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("INSERT INTO midas.domain_checks (tenant_id, id, device_id, operator_id, connector_revision, domain, unit, name, current_name, ready, items) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::jsonb)")
            .bind(tenant).bind(id).bind(device).bind(identity.operator_id)
            .bind(i64::try_from(assignment.revision).unwrap_or(i64::MAX))
            .bind(&domain).bind(unit).bind(name).bind(&current).bind(ready).bind(kept)
            .execute(&mut *tx).await?;
        let failed: Vec<&str> = items
            .iter()
            .filter(|item| item.state == State::Failed)
            .map(|item| item.id)
            .collect();
        let mut event = Event::new(
            Action::DomainCheck,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("check_id", id.to_string())
        .detail("connector", connector.device.to_string())
        .detail("domain", domain)
        .detail("unit", unit)
        .detail("name", name)
        .detail("current_name", current)
        .detail("result", if ready { "ready" } else { "not_ready" })
        .detail("failed", failed.join(", "));
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Checked {
        Checked {
            host_name: "PC-01".into(),
            edition: "Professional".into(),
            joinable: true,
            membership: Membership::Workgroup as i32,
            controller: "dc1.corp.example".into(),
            clock_ahead: Some(-3),
            ..Default::default()
        }
    }
    fn state(items: &[Item], id: &str) -> Option<(State, String)> {
        items
            .iter()
            .find(|item| item.id == id)
            .map(|item| (item.state, item.code.clone()))
    }

    #[test]
    fn a_device_is_ready_or_says_why_not() {
        let items = judge_device(&good(), "corp.example", "pc-01");
        assert!(items.iter().all(|item| item.state == State::Ok));
        assert_eq!(items.len(), 7);
        type Case = (fn(&mut Checked), &'static str, State, &'static str);
        let cases: [Case; 11] = [
            (|c| c.joinable = false, "edition", State::Failed, "home"),
            (
                |c| {
                    c.membership = Membership::Domain as i32;
                    c.domain = "Corp.Example".into();
                },
                "membership",
                State::Failed,
                "already_member",
            ),
            (
                |c| {
                    c.membership = Membership::Domain as i32;
                    c.domain = "other.example".into();
                },
                "membership",
                State::Failed,
                "other_domain",
            ),
            (|c| c.membership = 0, "membership", State::Failed, "unknown"),
            (
                |c| c.controller.clear(),
                "dns",
                State::Failed,
                "no_controller",
            ),
            (
                |c| c.closed_ports = vec![88, 445],
                "network",
                State::Failed,
                "closed",
            ),
            (
                |c| c.clock_ahead = Some(301),
                "time",
                State::Failed,
                "too_far",
            ),
            (
                |c| c.clock_ahead = Some(i64::MIN),
                "time",
                State::Failed,
                "too_far",
            ),
            (|c| c.clock_ahead = Some(-90), "time", State::Warning, "off"),
            (
                |c| c.restart_pending = true,
                "restart",
                State::Warning,
                "pending",
            ),
            (
                |c| c.host_name = "OLD".into(),
                "name",
                State::Warning,
                "rename",
            ),
        ];
        for (change, id, expected, code) in cases {
            let mut checked = good();
            change(&mut checked);
            let items = judge_device(&checked, "corp.example", "PC-01");
            assert_eq!(state(&items, id), Some((expected, code.into())), "{code}");
        }
    }

    #[test]
    fn the_unit_needs_the_right_to_create_computers() {
        let found = |may_create, existing: Existing| UnitsFound {
            found: true,
            may_create,
            existing: existing as i32,
            ..Default::default()
        };
        let items = judge_unit(&found(true, Existing::None));
        assert!(items.iter().all(|item| item.state == State::Ok));
        let items = judge_unit(&found(false, Existing::Elsewhere));
        assert_eq!(
            state(&items, "right"),
            Some((State::Failed, "missing".into()))
        );
        assert_eq!(
            state(&items, "account"),
            Some((State::Failed, "elsewhere".into()))
        );
        let items = judge_unit(&found(true, Existing::Here));
        assert_eq!(
            state(&items, "account"),
            Some((State::Warning, "exists".into()))
        );
        assert_eq!(judge_unit(&UnitsFound::default())[0].code, "missing");
        let refused = UnitsFound {
            error: "bind".into(),
            ..Default::default()
        };
        assert_eq!(judge_unit(&refused)[0].code, "bind");
    }
}
