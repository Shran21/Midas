//! The grant for one restart of one device, in a signature domain of its own.

use prost::Message;
use uuid::Uuid;

use crate::{Connection, Error, SignedGrant, SigningKey, uuid, verify_payload};

/// Time from signing until the agent must have accepted it; the notice period comes after.
pub const MAX_LIFETIME_SECONDS: i64 = 30;
pub const MAX_WARNING_SECONDS: u32 = 3600;
const DOMAIN: &[u8] = b"MIDAS/restart-grant/v1\0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: Uuid,
    pub challenge: Uuid,
    pub run: Uuid,
    pub operator: Uuid,
    pub connection: Connection,
    /// How long signed-in users are warned before the restart.
    pub warning_seconds: u32,
    pub may_postpone: bool,
    pub issued_at: i64,
    pub expires_at: i64,
}

impl Claims {
    fn valid(&self) -> bool {
        let lifetime = self.expires_at.checked_sub(self.issued_at);
        !self.id.is_nil()
            && !self.challenge.is_nil()
            && !self.run.is_nil()
            && !self.operator.is_nil()
            && self.connection.valid()
            && (1..=MAX_WARNING_SECONDS).contains(&self.warning_seconds)
            && self.issued_at >= 0
            && self.expires_at <= 253_402_300_799
            && lifetime.is_some_and(|seconds| (1..=MAX_LIFETIME_SECONDS).contains(&seconds))
    }
}

#[derive(Clone, PartialEq, Message)]
struct Wire {
    #[prost(uint32, tag = "1")]
    version: u32,
    #[prost(bytes = "vec", tag = "2")]
    id: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    challenge: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    run: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    operator: Vec<u8>,
    #[prost(bytes = "vec", tag = "6")]
    tenant: Vec<u8>,
    #[prost(bytes = "vec", tag = "7")]
    device: Vec<u8>,
    #[prost(bytes = "vec", tag = "8")]
    connection: Vec<u8>,
    #[prost(uint32, tag = "9")]
    warning_seconds: u32,
    #[prost(bool, tag = "10")]
    may_postpone: bool,
    #[prost(int64, tag = "11")]
    issued_at: i64,
    #[prost(int64, tag = "12")]
    expires_at: i64,
}

impl SigningKey {
    pub fn sign_restart(&self, claims: &Claims) -> Result<SignedGrant, Error> {
        if !claims.valid() {
            return Err(Error::Invalid);
        }
        let payload = Wire {
            version: 1,
            id: claims.id.as_bytes().to_vec(),
            challenge: claims.challenge.as_bytes().to_vec(),
            run: claims.run.as_bytes().to_vec(),
            operator: claims.operator.as_bytes().to_vec(),
            tenant: claims.connection.tenant.as_bytes().to_vec(),
            device: claims.connection.device.as_bytes().to_vec(),
            connection: claims.connection.id.as_bytes().to_vec(),
            warning_seconds: claims.warning_seconds,
            may_postpone: claims.may_postpone,
            issued_at: claims.issued_at,
            expires_at: claims.expires_at,
        }
        .encode_to_vec();
        self.sign_payload(DOMAIN, payload)
    }
}

/// Reads a grant signed by `key`; the caller compares it with its own challenge and connection.
pub fn verify(key: &[u8; 32], grant: &SignedGrant) -> Result<Claims, Error> {
    verify_payload(key, DOMAIN, grant)?;
    let wire = Wire::decode(grant.payload.as_slice()).map_err(|_| Error::Invalid)?;
    if wire.version != 1 || wire.encode_to_vec() != grant.payload {
        return Err(Error::Invalid);
    }
    let claims = Claims {
        id: uuid(&wire.id)?,
        challenge: uuid(&wire.challenge)?,
        run: uuid(&wire.run)?,
        operator: uuid(&wire.operator)?,
        connection: Connection {
            tenant: uuid(&wire.tenant)?,
            device: uuid(&wire.device)?,
            id: uuid(&wire.connection)?,
        },
        warning_seconds: wire.warning_seconds,
        may_postpone: wire.may_postpone,
        issued_at: wire.issued_at,
        expires_at: wire.expires_at,
    };
    if !claims.valid() {
        return Err(Error::Invalid);
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_round_trips_and_is_no_script_grant() {
        let key = SigningKey::generate().unwrap();
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::new_v4(),
            run: Uuid::new_v4(),
            operator: Uuid::new_v4(),
            connection: Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            },
            warning_seconds: 300,
            may_postpone: true,
            issued_at: 1_000,
            expires_at: 1_030,
        };
        let grant = key.sign_restart(&claims).unwrap();
        assert_eq!(verify(&key.public_key(), &grant), Ok(claims.clone()));
        assert!(crate::script::verify(&key.public_key(), &grant).is_err());
        let other = SigningKey::generate().unwrap();
        assert!(verify(&other.public_key(), &grant).is_err());
        let mut changed = grant;
        *changed.payload.last_mut().unwrap() ^= 1;
        assert!(verify(&key.public_key(), &changed).is_err());
        for invalid in [
            Claims {
                expires_at: 1_031,
                ..claims.clone()
            },
            Claims {
                warning_seconds: 0,
                ..claims
            },
        ] {
            assert!(key.sign_restart(&invalid).is_err());
        }
    }
}
