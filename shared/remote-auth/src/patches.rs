//! The grant for installing exact updates on one device, in a signature domain of its own.

use prost::Message;
use ring::digest::{Context, SHA256};
use uuid::Uuid;

use crate::{Connection, Error, SignedGrant, SigningKey, uuid, verify_payload};

/// Time from signing until the installation must have started.
pub const MAX_LIFETIME_SECONDS: i64 = 30;
const DOMAIN: &[u8] = b"MIDAS/patch-grant/v1\0";

/// The digest of the updates by id and revision, in the given order.
pub fn items_digest(items: &[(Uuid, i32)]) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    context.update(b"MIDAS/patch-items/v1\0");
    for (id, revision) in items {
        context.update(id.as_bytes());
        context.update(&revision.to_le_bytes());
    }
    context.finish().as_ref().try_into().expect("SHA-256")
}

/// In whose name an application is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Whose {
    Machine = 0,
    User = 1,
    /// The package manager of a Linux system.
    System = 2,
}

/// The id of an application update: whoever knows the package, the offered version and in whose
/// name it is installed derives the same one, so an id in a grant stands for exactly these.
pub fn application_id(whose: Whose, package: &str, version: &str) -> Uuid {
    let mut context = Context::new(&SHA256);
    context.update(b"MIDAS/application-update/v1\0");
    context.update(&[whose as u8]);
    for part in [package.to_lowercase().as_str(), version] {
        context.update(&(part.len() as u64).to_le_bytes());
        context.update(part.as_bytes());
    }
    derived(context)
}

/// The id of a package from the library: the digest of its whole encoded description.
pub fn package_id(description: &[u8]) -> Uuid {
    let mut context = Context::new(&SHA256);
    context.update(b"MIDAS/package/v1\0");
    context.update(description);
    derived(context)
}

fn derived(context: Context) -> Uuid {
    let digest = context.finish();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.as_ref()[..16]);
    // Version 8 leaves the content to its maker.
    bytes[6] = bytes[6] & 0x0f | 0x80;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    Uuid::from_bytes(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: Uuid,
    pub challenge: Uuid,
    pub run: Uuid,
    /// Who approved the updates.
    pub operator: Uuid,
    pub connection: Connection,
    pub items: [u8; 32],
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
    #[prost(bytes = "vec", tag = "9")]
    items: Vec<u8>,
    #[prost(int64, tag = "10")]
    issued_at: i64,
    #[prost(int64, tag = "11")]
    expires_at: i64,
}

impl SigningKey {
    pub fn sign_patches(&self, claims: &Claims) -> Result<SignedGrant, Error> {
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
            items: claims.items.to_vec(),
            issued_at: claims.issued_at,
            expires_at: claims.expires_at,
        }
        .encode_to_vec();
        self.sign_payload(DOMAIN, payload)
    }
}

/// Reads a grant signed by `key`; the caller compares it with its own challenge, connection and
/// the updates it received.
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
        items: wire
            .items
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid)?,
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
    fn an_application_id_stands_for_context_package_and_version() {
        let id = application_id(Whose::Machine, "Mozilla.Firefox", "1.2");
        assert_eq!(id, application_id(Whose::Machine, "mozilla.firefox", "1.2"));
        for other in [
            application_id(Whose::User, "Mozilla.Firefox", "1.2"),
            application_id(Whose::Machine, "Mozilla.Firefox", "1.3"),
            application_id(Whose::Machine, "Mozilla.Firefox1", ".2"),
        ] {
            assert_ne!(id, other);
        }
        assert_eq!(id.get_version_num(), 8);
    }

    #[test]
    fn a_grant_names_exact_updates_and_is_no_other_grant() {
        let key = SigningKey::generate().unwrap();
        let update = Uuid::new_v4();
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
            items: items_digest(&[(update, 200)]),
            issued_at: 1_000,
            expires_at: 1_030,
        };
        let grant = key.sign_patches(&claims).unwrap();
        assert_eq!(verify(&key.public_key(), &grant), Ok(claims.clone()));
        assert!(crate::script::verify(&key.public_key(), &grant).is_err());
        assert!(crate::restart::verify(&key.public_key(), &grant).is_err());
        assert_ne!(items_digest(&[(update, 201)]), claims.items);
        assert_ne!(items_digest(&[]), claims.items);
        let mut changed = grant;
        *changed.payload.last_mut().unwrap() ^= 1;
        assert!(verify(&key.public_key(), &changed).is_err());
    }
}
