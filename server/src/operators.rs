//! What the platform's administrators can do about somebody else's account: end it, hand over the
//! administration, and let somebody back in who lost their passkey.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    administration::Administration,
    audit::{self, Action, Actor, Event, Outcome},
    auth::{
        AuthError, AuthService,
        sessions::{SessionToken, Sessions},
    },
    authorization::AccessError,
    database::driver as sqlx,
};

type Result<T> = std::result::Result<T, AccessError>;

#[derive(Debug, Serialize)]
pub struct Account {
    pub id: Uuid,
    pub login: String,
    pub display_name: String,
    pub enabled: bool,
    pub platform_admin: bool,
    pub passkeys: i64,
    /// Signs in through a customer's directory, which decides about the password.
    pub directory: bool,
}
crate::database::postgres_row!(Account {
    id,
    login,
    display_name,
    enabled,
    platform_admin,
    passkeys,
    directory
});

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountChange {
    pub enabled: bool,
    pub platform_admin: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRecovery {
    /// For a passkey that was lost or stolen; none of them works any more.
    pub forget_passkeys: bool,
}

/// Shown once; only their digests are stored.
#[derive(Debug, Serialize)]
pub struct RecoveryCodes {
    pub login: String,
    pub display_name: String,
    pub recovery_codes: Vec<String>,
}

impl Administration {
    pub async fn operators(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
    ) -> Result<Vec<Account>> {
        let identity = sessions.validate(token, false).await?;
        crate::administration::platform_admin(self.pool(), &identity, false).await?;
        Ok(sqlx::query_as("SELECT o.id, o.login, o.display_name, o.enabled, o.platform_admin, (SELECT count(*) FROM midas.passkeys p WHERE p.operator_id = o.id) AS passkeys, o.from_directory AS directory FROM midas.operators o ORDER BY NOT o.enabled, lower(o.display_name), o.login LIMIT 1000")
            .fetch_all(self.pool())
            .await?)
    }

    /// Nobody can end their own account or administration, so one administrator always remains.
    pub async fn change_operator(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        operator: Uuid,
        change: &AccountChange,
    ) -> Result<()> {
        let identity = self.platform(sessions, token).await?;
        if operator == identity.operator_id {
            return Err(AccessError::Conflict);
        }
        let mut tx = self.pool().begin().await?;
        let before: Option<(bool, bool)> = sqlx::query_as(
            "SELECT enabled, platform_admin FROM midas.operators WHERE id = $1 FOR UPDATE",
        )
        .bind(operator)
        .fetch_optional(&mut *tx)
        .await?;
        let (enabled, admin) = before.ok_or(AccessError::Denied)?;
        if (enabled, admin) == (change.enabled, change.platform_admin) {
            return Ok(());
        }
        // A new version ends every session and everything that depends on one.
        sqlx::query("UPDATE midas.operators SET enabled = $2, platform_admin = $3, credential_version = credential_version + 1 WHERE id = $1")
            .bind(operator)
            .bind(change.enabled)
            .bind(change.platform_admin)
            .execute(&mut *tx)
            .await?;
        let actor = Actor::session(&identity);
        for (action, was, is) in [
            (Action::OperatorSet, enabled, change.enabled),
            (Action::PlatformAdminSet, admin, change.platform_admin),
        ] {
            if was != is {
                let mut event = Event::new(action, Outcome::Success, actor).detail("enabled", is);
                event.subject = Some(operator);
                audit::append_platform(&mut tx, &event).await?;
            }
        }
        tx.commit().await?;
        sessions.end_all(operator).await?;
        Ok(())
    }

    /// New codes in place of the old ones; every session of the account ends.
    pub async fn recover_operator(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        operator: Uuid,
        recovery: &AccountRecovery,
    ) -> Result<RecoveryCodes> {
        let identity = self.platform(sessions, token).await?;
        if operator == identity.operator_id {
            return Err(AccessError::Conflict);
        }
        let mut tx = self.pool().begin().await?;
        let account: Option<(String, String, bool)> = sqlx::query_as("SELECT login, display_name, from_directory FROM midas.operators WHERE id = $1 AND enabled FOR UPDATE")
            .bind(operator)
            .fetch_optional(&mut *tx)
            .await?;
        let (login, display_name, directory) = account.ok_or(AccessError::Denied)?;
        if directory {
            return Err(AccessError::Conflict);
        }
        if recovery.forget_passkeys {
            sqlx::query("DELETE FROM midas.passkeys WHERE operator_id = $1")
                .bind(operator)
                .execute(&mut *tx)
                .await?;
        }
        let codes = AuthService::replace_codes(&mut tx, operator)
            .await
            .map_err(|error| match error {
                AuthError::InvalidCredentials => AccessError::Denied,
                _ => AccessError::Unavailable,
            })?;
        let mut event = Event::new(
            Action::OperatorRecovery,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("passkeys_removed", recovery.forget_passkeys);
        event.subject = Some(operator);
        audit::append_platform(&mut tx, &event).await?;
        tx.commit().await?;
        sessions.end_all(operator).await?;
        Ok(RecoveryCodes {
            login,
            display_name,
            recovery_codes: codes.iter().map(|code| code.to_string()).collect(),
        })
    }
}
