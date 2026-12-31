//! Which directories may sign people in, and what their groups may do in a customer. Platform
//! administrators add a provider, because its domain leads everybody who types it there; who
//! gets which role stays with the customer's own access management.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    administration::Administration,
    audit::{self, Action, Actor, Event, Outcome},
    auth::{
        AuthError, AuthService,
        oidc::ProviderSpec,
        sessions::{SessionToken, Sessions},
    },
    authorization::{AccessError, Scope},
    database::driver as sqlx,
};

type Result<T> = std::result::Result<T, AccessError>;

const MAPPINGS: i64 = 200;

#[derive(Debug, Serialize)]
pub struct ProviderView {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_name: String,
    /// `entra`, `adfs`, or `ldap` for a directory asked with the password.
    pub kind: String,
    pub domain: String,
    pub issuer: Option<String>,
    pub client_id: Option<String>,
    pub created_at: i64,
}
crate::database::postgres_row!(ProviderView {
    id,
    tenant_id,
    tenant_name,
    kind,
    domain,
    issuer,
    client_id,
    created_at
});

#[derive(Debug, Serialize)]
pub struct Added {
    pub id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSecret {
    #[serde(deserialize_with = "crate::auth::oidc::secret")]
    pub client_secret: Zeroizing<String>,
}

#[derive(Debug, Serialize)]
pub struct Source {
    pub id: Uuid,
    pub kind: String,
    pub domain: String,
}
crate::database::postgres_row!(Source { id, kind, domain });

#[derive(Debug, Serialize)]
pub struct Mapping {
    pub id: Uuid,
    pub directory_id: Uuid,
    pub group: String,
    pub role_id: Uuid,
    pub role_name: String,
    /// Narrowed to a site, group or device; otherwise the whole customer.
    pub narrowed: bool,
}

#[derive(Debug, Serialize)]
pub struct Groups {
    pub sources: Vec<Source>,
    pub mappings: Vec<Mapping>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewMapping {
    pub directory: Uuid,
    pub group: String,
    pub role: Uuid,
    pub scope: Scope,
}

fn refusal(error: AuthError) -> AccessError {
    match error {
        AuthError::InvalidInput => AccessError::InvalidInput,
        AuthError::Conflict => AccessError::Conflict,
        _ => AccessError::Unavailable,
    }
}

impl Administration {
    pub async fn providers(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
    ) -> Result<Vec<ProviderView>> {
        let identity = sessions.validate(token, false).await?;
        crate::administration::platform_admin(self.pool(), &identity, false).await?;
        let tenants: Vec<Uuid> =
            sqlx::query_scalar("SELECT DISTINCT tenant_id FROM midas.directory_domains")
                .fetch_all(self.pool())
                .await?;
        let mut views: Vec<ProviderView> = Vec::new();
        for tenant in tenants {
            let mut tx = self.tenant_tx(tenant).await?;
            views.extend(sqlx::query_as::<_, ProviderView>("SELECT d.id, d.tenant_id, t.name AS tenant_name, d.kind, d.domain, d.issuer, d.client_id, extract(epoch FROM d.created_at)::bigint AS created_at FROM midas.directories d JOIN midas.tenants t ON t.id = d.tenant_id WHERE d.tenant_id = $1")
                .bind(tenant).fetch_all(&mut *tx).await?);
            tx.commit().await?;
        }
        views.sort_by(|one, other| {
            (&one.tenant_name, &one.domain).cmp(&(&other.tenant_name, &other.domain))
        });
        Ok(views)
    }

    pub async fn add_provider(
        &self,
        auth: &AuthService,
        sessions: &Sessions,
        token: &SessionToken,
        spec: &ProviderSpec,
    ) -> Result<Added> {
        let identity = self.platform(sessions, token).await?;
        let id = auth
            .add_provider(spec, Actor::session(&identity))
            .await
            .map_err(refusal)?;
        Ok(Added { id })
    }

    async fn provider_tenant(&self, provider: Uuid) -> Result<Uuid> {
        sqlx::query_scalar("SELECT tenant_id FROM midas.directory_domains WHERE directory_id = $1")
            .bind(provider)
            .fetch_optional(self.pool())
            .await?
            .ok_or(AccessError::Denied)
    }

    pub async fn renew_provider(
        &self,
        auth: &AuthService,
        sessions: &Sessions,
        token: &SessionToken,
        provider: Uuid,
        secret: &NewSecret,
    ) -> Result<()> {
        let identity = self.platform(sessions, token).await?;
        let tenant = self.provider_tenant(provider).await?;
        let changed = auth
            .renew_provider(
                tenant,
                provider,
                &secret.client_secret,
                Actor::session(&identity),
            )
            .await
            .map_err(refusal)?;
        changed.then_some(()).ok_or(AccessError::Denied)
    }

    /// Everything that came through the provider goes with it: its identities, its groups and
    /// the roles they gave. The accounts stay, without them.
    pub async fn remove_provider(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        provider: Uuid,
    ) -> Result<()> {
        let identity = self.platform(sessions, token).await?;
        let tenant = self.provider_tenant(provider).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let people: Vec<Uuid> = sqlx::query_scalar(
            "SELECT operator_id FROM midas.directory_identities WHERE tenant_id = $1 AND directory_id = $2",
        )
        .bind(tenant)
        .bind(provider)
        .fetch_all(&mut *tx)
        .await?;
        let domain: Option<String> = sqlx::query_scalar(
            "DELETE FROM midas.directories WHERE tenant_id = $1 AND id = $2 RETURNING domain",
        )
        .bind(tenant)
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?;
        let domain = domain.ok_or(AccessError::Denied)?;
        let mut event = Event::new(
            Action::DirectoryRemove,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("directory_id", provider.to_string())
        .detail("domain", domain)
        .detail("people", people.len());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        for operator in people {
            sessions.end_all(operator).await?;
        }
        Ok(())
    }

    pub async fn directory_groups(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Groups> {
        self.manager(sessions, token, tenant, false).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let sources = sqlx::query_as(
            "SELECT id, kind, domain FROM midas.directories WHERE tenant_id = $1 ORDER BY domain",
        )
        .bind(tenant)
        .fetch_all(&mut *tx)
        .await?;
        let rows: Vec<(Uuid, Uuid, String, Uuid, String, bool)> = sqlx::query_as("SELECT g.id, g.directory_id, g.group_dn, g.role_id, r.name, num_nonnulls(g.site_id, g.group_id, g.device_id) > 0 FROM midas.directory_groups g JOIN midas.roles r ON r.id = g.role_id WHERE g.tenant_id = $1 ORDER BY g.group_dn, r.name, g.id")
            .bind(tenant).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(Groups {
            sources,
            mappings: rows
                .into_iter()
                .map(
                    |(id, directory_id, group, role_id, role_name, narrowed)| Mapping {
                        id,
                        directory_id,
                        group,
                        role_id,
                        role_name,
                        narrowed,
                    },
                )
                .collect(),
        })
    }

    /// Nobody can hand out through a group what they do not hold themselves.
    pub async fn map_group(
        &self,
        auth: &AuthService,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewMapping,
    ) -> Result<Added> {
        let identity = self.manager(sessions, token, tenant, true).await?;
        let group = new.group.trim();
        if !(3..=500).contains(&group.chars().count()) || group.chars().any(char::is_control) {
            return Err(AccessError::InvalidInput);
        }
        let allows = self
            .role_rules(new.role, "allow")
            .await?
            .ok_or(AccessError::InvalidInput)?;
        self.ensure_held(&identity, tenant, &allows).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let (known, count): (bool, i64) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM midas.directories WHERE tenant_id = $1 AND id = $2), (SELECT count(*) FROM midas.directory_groups WHERE tenant_id = $1)")
            .bind(tenant).bind(new.directory).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        if !known {
            return Err(AccessError::InvalidInput);
        }
        if count >= MAPPINGS {
            return Err(AccessError::Conflict);
        }
        let id = auth
            .map_directory_group(
                tenant,
                new.directory,
                group,
                new.role,
                new.scope,
                Actor::session(&identity),
            )
            .await
            .map_err(refusal)?;
        Ok(Added { id })
    }

    /// Takes the roles back at once from everybody who had them through this group.
    pub async fn unmap_group(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        mapping: Uuid,
    ) -> Result<()> {
        let identity = self.manager(sessions, token, tenant, true).await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let role: Option<Uuid> = sqlx::query_scalar(
            "SELECT role_id FROM midas.directory_groups WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant)
        .bind(mapping)
        .fetch_optional(&mut *tx)
        .await?;
        let role = role.ok_or(AccessError::Denied)?;
        // A refusal in the role may be what somebody wants to get rid of.
        let denies = self.role_rules(role, "deny").await?.unwrap_or_default();
        self.ensure_held(&identity, tenant, &denies).await?;
        sqlx::query("DELETE FROM midas.directory_groups WHERE tenant_id = $1 AND id = $2")
            .bind(tenant)
            .bind(mapping)
            .execute(&mut *tx)
            .await?;
        let mut event = Event::new(
            Action::DirectoryGroupUnmap,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("mapping_id", mapping.to_string())
        .detail("role_id", role.to_string());
        event.tenant = Some(tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn role_rules(&self, role: Uuid, effect: &str) -> Result<Option<Vec<String>>> {
        Ok(sqlx::query_scalar("SELECT coalesce(array_agg(p.permission) FILTER (WHERE p.effect = $2), '{}') FROM midas.roles r LEFT JOIN midas.role_permissions p ON p.role_id = r.id WHERE r.id = $1 AND (r.enabled OR $2 = 'deny') GROUP BY r.id")
            .bind(role).bind(effect).fetch_optional(self.pool()).await?)
    }
}
