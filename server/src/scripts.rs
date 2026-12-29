//! The script library: versioned scripts of a customer. A saved version never changes, so a run
//! and its audit entry always refer to the same text.

use std::collections::HashSet;

use midas_remote_auth::script::{Language, content_digest};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::Enrollment,
};

type Result<T> = std::result::Result<T, AccessError>;

pub const MAX_BODY: usize = 65_536;
const MAX_PARAMETERS: usize = 32;
const MAX_DEFAULT: usize = 1024;
const MAX_SCRIPTS: i64 = 1000;

fn language<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Language, D::Error> {
    let name = String::deserialize(deserializer)?;
    Language::parse(&name).ok_or_else(|| serde::de::Error::custom("unknown script language"))
}

/// A named value the operator gives for a run. A secret one has no default, and its value never
/// reaches the database, the audit or a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionSpec {
    #[serde(deserialize_with = "language")]
    pub language: Language,
    pub body: String,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    pub timeout_seconds: i32,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewScript {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: VersionSpec,
}

/// A new version on top of `base`, the version the editor started from.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewVersion {
    pub base: i32,
    pub version: VersionSpec,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptChange {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub archived: bool,
}

#[derive(Debug, Serialize)]
pub struct ScriptSummary {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub archived: bool,
    pub version: i32,
    pub language: String,
    pub updated_at: i64,
}
crate::database::postgres_row!(ScriptSummary {
    id,
    name,
    description,
    archived,
    version,
    language,
    updated_at
});

#[derive(Debug, Serialize)]
pub struct VersionView {
    pub version: i32,
    pub language: String,
    pub body: String,
    pub parameters: Vec<Parameter>,
    pub timeout_seconds: i32,
    pub sha256: String,
    pub note: String,
    pub created_by: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Serialize)]
pub struct VersionEntry {
    pub version: i32,
    pub sha256: String,
    pub note: String,
    pub created_by: Option<String>,
    pub created_at: i64,
}
crate::database::postgres_row!(VersionEntry {
    version,
    sha256,
    note,
    created_by,
    created_at
});

#[derive(Debug, Serialize)]
pub struct ScriptView {
    #[serde(flatten)]
    pub script: ScriptSummary,
    pub versions: Vec<VersionEntry>,
}

macro_rules! summary_sql {
    ($tail:literal) => {
        concat!(
            "SELECT s.id, s.name, s.description, s.archived, v.version, v.language, extract(epoch FROM v.created_at)::bigint AS updated_at FROM midas.scripts s JOIN LATERAL (SELECT version, language, created_at FROM midas.script_versions WHERE tenant_id = s.tenant_id AND script_id = s.id ORDER BY version DESC LIMIT 1) v ON true ",
            $tail
        )
    };
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn line(text: &str, least: usize, most: usize) -> bool {
    (least..=most).contains(&text.trim().chars().count()) && !text.chars().any(char::is_control)
}

fn parameter_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Parameter {
    fn valid(&self) -> bool {
        parameter_name(&self.name)
            && line(&self.label, 0, 120)
            && self.default.as_ref().is_none_or(|value| {
                !self.secret && value.len() <= MAX_DEFAULT && !value.contains('\0')
            })
    }
}

impl VersionSpec {
    fn valid(&self) -> bool {
        // Windows environment names ignore case, and a parameter arrives as one.
        let names: HashSet<String> = self
            .parameters
            .iter()
            .map(|parameter| parameter.name.to_ascii_lowercase())
            .collect();
        !self.body.trim().is_empty()
            && self.body.len() <= MAX_BODY
            && !self.body.contains('\0')
            && self.parameters.len() <= MAX_PARAMETERS
            && names.len() == self.parameters.len()
            && self.parameters.iter().all(Parameter::valid)
            && (1..=3600).contains(&self.timeout_seconds)
            && line(&self.note, 0, 200)
    }
}

fn description_valid(text: &str) -> bool {
    text.chars().count() <= 1000 && !text.chars().any(|c| c.is_control() && c != '\n')
}

impl Enrollment {
    /// Reading the library: whoever writes scripts or may run them across the customer.
    pub(crate) async fn script_reader(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<()> {
        match self
            .policy_operator(sessions, token, tenant, Permission::ScriptManage, false)
            .await
        {
            Err(AccessError::Denied) => self
                .policy_operator(sessions, token, tenant, Permission::ScriptExecute, false)
                .await
                .map(|_| ()),
            other => other.map(|_| ()),
        }
    }

    pub async fn scripts(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<ScriptSummary>> {
        self.script_reader(sessions, token, tenant).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let scripts = sqlx::query_as(summary_sql!("ORDER BY s.archived, lower(s.name), s.id"))
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(scripts)
    }

    pub async fn script(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        script: Uuid,
    ) -> Result<ScriptView> {
        self.script_reader(sessions, token, tenant).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let view = script_view(&mut tx, script).await?;
        tx.commit().await?;
        Ok(view)
    }

    pub async fn script_version(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        script: Uuid,
        version: i32,
    ) -> Result<VersionView> {
        self.script_reader(sessions, token, tenant).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        type Row = (
            String,
            String,
            String,
            i32,
            String,
            String,
            Option<String>,
            i64,
        );
        let row: Option<Row> = sqlx::query_as("SELECT v.language, v.body, v.parameters::text, v.timeout_seconds, encode(v.sha256, 'hex'), v.note, o.display_name, extract(epoch FROM v.created_at)::bigint FROM midas.script_versions v LEFT JOIN midas.operators o ON o.id = v.created_by WHERE v.script_id = $1 AND v.version = $2")
            .bind(script).bind(version).fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        let (language, body, parameters, timeout_seconds, sha256, note, created_by, created_at) =
            row.ok_or(AccessError::Denied)?;
        Ok(VersionView {
            version,
            language,
            body,
            parameters: serde_json::from_str(&parameters).map_err(|_| AccessError::Unavailable)?,
            timeout_seconds,
            sha256,
            note,
            created_by,
            created_at,
        })
    }

    pub async fn create_script(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewScript,
    ) -> Result<ScriptView> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ScriptManage, true)
            .await?;
        if !line(&new.name, 1, 120) || !description_valid(&new.description) || !new.version.valid()
        {
            return Err(AccessError::InvalidInput);
        }
        let id = Uuid::new_v4();
        let mut tx = self.tenant_tx(tenant).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM midas.scripts")
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_SCRIPTS {
            return Err(AccessError::Conflict);
        }
        sqlx::query(
            "INSERT INTO midas.scripts (tenant_id, id, name, description) VALUES ($1, $2, $3, $4)",
        )
        .bind(tenant)
        .bind(id)
        .bind(new.name.trim())
        .bind(new.description.trim())
        .execute(&mut *tx)
        .await?;
        save_version(&mut tx, &identity, tenant, id, 1, &new.version).await?;
        record(
            &mut tx,
            Action::ScriptCreate,
            &identity,
            tenant,
            id,
            &new.name,
            Some((1, &new.version)),
        )
        .await?;
        let view = script_view(&mut tx, id).await?;
        tx.commit().await?;
        Ok(view)
    }

    /// Saves the next version; an edit that started from an older one conflicts, so two editors
    /// never overwrite each other silently.
    pub async fn add_script_version(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        script: Uuid,
        new: &NewVersion,
    ) -> Result<ScriptView> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ScriptManage, true)
            .await?;
        if !new.version.valid() {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        let (name, archived): (String, bool) =
            sqlx::query_as("SELECT name, archived FROM midas.scripts WHERE id = $1 FOR UPDATE")
                .bind(script)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(AccessError::Denied)?;
        let latest: i32 = sqlx::query_scalar(
            "SELECT max(version) FROM midas.script_versions WHERE script_id = $1",
        )
        .bind(script)
        .fetch_one(&mut *tx)
        .await?;
        if archived || latest != new.base {
            return Err(AccessError::Conflict);
        }
        save_version(&mut tx, &identity, tenant, script, latest + 1, &new.version).await?;
        record(
            &mut tx,
            Action::ScriptVersionAdd,
            &identity,
            tenant,
            script,
            &name,
            Some((latest + 1, &new.version)),
        )
        .await?;
        let view = script_view(&mut tx, script).await?;
        tx.commit().await?;
        Ok(view)
    }

    /// Renames, describes, archives or restores a script; its versions stay.
    pub async fn change_script(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        script: Uuid,
        change: &ScriptChange,
    ) -> Result<ScriptView> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::ScriptManage, true)
            .await?;
        if !line(&change.name, 1, 120) || !description_valid(&change.description) {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        let changed = sqlx::query(
            "UPDATE midas.scripts SET name = $2, description = $3, archived = $4 WHERE id = $1",
        )
        .bind(script)
        .bind(change.name.trim())
        .bind(change.description.trim())
        .bind(change.archived)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(AccessError::Denied);
        }
        let action = if change.archived {
            Action::ScriptArchive
        } else {
            Action::ScriptChange
        };
        record(
            &mut tx,
            action,
            &identity,
            tenant,
            script,
            &change.name,
            None,
        )
        .await?;
        let view = script_view(&mut tx, script).await?;
        tx.commit().await?;
        Ok(view)
    }
}

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

async fn script_view(tx: &mut Tx<'_>, script: Uuid) -> Result<ScriptView> {
    let summary: ScriptSummary = sqlx::query_as(summary_sql!("WHERE s.id = $1"))
        .bind(script)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AccessError::Denied)?;
    let versions = sqlx::query_as("SELECT v.version, encode(v.sha256, 'hex') AS sha256, v.note, o.display_name AS created_by, extract(epoch FROM v.created_at)::bigint AS created_at FROM midas.script_versions v LEFT JOIN midas.operators o ON o.id = v.created_by WHERE v.script_id = $1 ORDER BY v.version DESC")
        .bind(script).fetch_all(&mut **tx).await?;
    Ok(ScriptView {
        script: summary,
        versions,
    })
}

async fn save_version(
    tx: &mut Tx<'_>,
    identity: &SessionInfo,
    tenant: Uuid,
    script: Uuid,
    version: i32,
    spec: &VersionSpec,
) -> Result<()> {
    let parameters =
        serde_json::to_string(&spec.parameters).map_err(|_| AccessError::InvalidInput)?;
    sqlx::query("INSERT INTO midas.script_versions (tenant_id, script_id, version, language, body, parameters, timeout_seconds, sha256, note, created_by) VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7, $8, $9, $10)")
        .bind(tenant).bind(script).bind(version).bind(spec.language.as_str()).bind(&spec.body)
        .bind(parameters).bind(spec.timeout_seconds)
        .bind(content_digest(spec.language, &spec.body).as_slice())
        .bind(spec.note.trim()).bind(identity.operator_id)
        .execute(&mut **tx).await?;
    Ok(())
}

/// The audit names the version by its digest and never holds the text itself.
async fn record(
    tx: &mut Tx<'_>,
    action: Action,
    identity: &SessionInfo,
    tenant: Uuid,
    script: Uuid,
    name: &str,
    version: Option<(i32, &VersionSpec)>,
) -> Result<()> {
    let mut event = Event::new(action, Outcome::Success, Actor::session(identity))
        .detail("script_id", script.to_string())
        .detail("name", name.trim());
    if let Some((number, spec)) = version {
        event = event
            .detail("version", number)
            .detail("language", spec.language.as_str())
            .detail("sha256", hex(&content_digest(spec.language, &spec.body)));
    }
    event.tenant = Some(tenant);
    audit::append_tenant(tx, &event).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> VersionSpec {
        VersionSpec {
            language: Language::Powershell7,
            body: "Get-Date".into(),
            parameters: vec![Parameter {
                name: "Path".into(),
                label: "Mappa".into(),
                required: true,
                secret: false,
                default: Some("C:\\Temp".into()),
            }],
            timeout_seconds: 60,
            note: String::new(),
        }
    }

    #[test]
    fn versions_are_bounded_and_parameters_unambiguous() {
        assert!(spec().valid());
        let with = |change: &dyn Fn(&mut VersionSpec)| {
            let mut changed = spec();
            change(&mut changed);
            changed.valid()
        };
        assert!(!with(&|v| v.body = " \n".into()));
        assert!(!with(&|v| v.body = "x".repeat(MAX_BODY + 1)));
        assert!(!with(&|v| v.body = "a\0b".into()));
        assert!(!with(&|v| v.timeout_seconds = 0));
        assert!(!with(&|v| v.timeout_seconds = 3601));
        assert!(!with(&|v| v.parameters[0].name = "1st".into()));
        assert!(!with(&|v| v.parameters[0].name = "a b".into()));
        // A stored default would put the secret into the database.
        assert!(!with(&|v| v.parameters[0].secret = true));
        assert!(!with(&|v| {
            let mut same = v.parameters[0].clone();
            same.name = "PATH".into();
            v.parameters.push(same);
        }));
    }
}
