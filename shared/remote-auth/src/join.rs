//! Joining a device to a domain: the grants for making the package and for applying it, each in a
//! signature domain of its own, and the package's encryption. The connector seals the package to
//! a key only the target device holds, so whatever carries or stores it cannot read it.

use prost::Message;
use ring::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey},
    agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral},
    digest::{Context, SHA256, digest},
    hkdf::{HKDF_SHA256, KeyType, Salt},
    rand::SystemRandom,
};
use uuid::Uuid;

use crate::{Connection, Error, SignedGrant, SigningKey, uuid, verify_payload};

/// Time from signing until the work must have started.
pub const MAX_LIFETIME_SECONDS: i64 = 30;
/// A package is a few KiB; more is not one.
pub const MAX_PACKAGE: usize = 32 * 1024;
const PUBLIC: usize = 32;
const TAG: usize = 16;
pub const MAX_SEALED: usize = PUBLIC + MAX_PACKAGE + TAG;

/// What the grant allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The connector creates the computer in the directory; the subject is the target's key.
    Provision,
    /// The target takes the package; the subject is its digest.
    Apply,
}

impl Purpose {
    const fn domain(self) -> &'static [u8] {
        match self {
            Self::Provision => b"MIDAS/domain-provision-grant/v1\0",
            Self::Apply => b"MIDAS/domain-apply-grant/v1\0",
        }
    }
}

/// Which computer joins what.
#[derive(Clone, Copy, Debug)]
pub struct Details<'a> {
    pub domain: &'a str,
    pub unit: &'a str,
    pub name: &'a str,
    /// Take over an account of the name instead of creating one.
    pub reuse: bool,
}

impl Details<'_> {
    pub fn digest(&self) -> [u8; 32] {
        let mut context = Context::new(&SHA256);
        context.update(b"MIDAS/domain-join-details/v1\0");
        for part in [self.domain, self.unit, self.name] {
            context.update(&(part.len() as u64).to_le_bytes());
            context.update(part.as_bytes());
        }
        context.update(&[u8::from(self.reuse)]);
        fixed(context.finish().as_ref())
    }
}

fn fixed(bytes: &[u8]) -> [u8; 32] {
    bytes.try_into().expect("32 bytes")
}

pub fn package_digest(sealed: &[u8]) -> [u8; 32] {
    fixed(digest(&SHA256, sealed).as_ref())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: Uuid,
    /// The agent's single-use answer to this join.
    pub challenge: Uuid,
    pub join: Uuid,
    pub operator: Uuid,
    /// The connection of whoever does this part.
    pub connection: Connection,
    /// The device that joins.
    pub target: Uuid,
    pub details: [u8; 32],
    pub subject: [u8; 32],
    pub issued_at: i64,
    pub expires_at: i64,
}

impl Claims {
    fn valid(&self) -> bool {
        let lifetime = self.expires_at.checked_sub(self.issued_at);
        [
            self.id,
            self.challenge,
            self.join,
            self.operator,
            self.target,
        ]
        .iter()
        .all(|id| !id.is_nil())
            && self.connection.valid()
            && self.issued_at >= 0
            && self.expires_at <= 253_402_300_799
            && lifetime.is_some_and(|seconds| (1..=MAX_LIFETIME_SECONDS).contains(&seconds))
    }

    /// What a sealed package is bound to: this device, this join and its details.
    pub fn binding(&self) -> [u8; 32] {
        let mut context = Context::new(&SHA256);
        context.update(b"MIDAS/domain-join-binding/v1\0");
        for id in [self.connection.tenant, self.target, self.join] {
            context.update(id.as_bytes());
        }
        context.update(&self.details);
        fixed(context.finish().as_ref())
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
    join: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    operator: Vec<u8>,
    #[prost(bytes = "vec", tag = "6")]
    tenant: Vec<u8>,
    #[prost(bytes = "vec", tag = "7")]
    device: Vec<u8>,
    #[prost(bytes = "vec", tag = "8")]
    connection: Vec<u8>,
    #[prost(bytes = "vec", tag = "9")]
    target: Vec<u8>,
    #[prost(bytes = "vec", tag = "10")]
    details: Vec<u8>,
    #[prost(bytes = "vec", tag = "11")]
    subject: Vec<u8>,
    #[prost(int64, tag = "12")]
    issued_at: i64,
    #[prost(int64, tag = "13")]
    expires_at: i64,
}

impl SigningKey {
    pub fn sign_join(&self, purpose: Purpose, claims: &Claims) -> Result<SignedGrant, Error> {
        if !claims.valid() {
            return Err(Error::Invalid);
        }
        let payload = Wire {
            version: 1,
            id: claims.id.as_bytes().to_vec(),
            challenge: claims.challenge.as_bytes().to_vec(),
            join: claims.join.as_bytes().to_vec(),
            operator: claims.operator.as_bytes().to_vec(),
            tenant: claims.connection.tenant.as_bytes().to_vec(),
            device: claims.connection.device.as_bytes().to_vec(),
            connection: claims.connection.id.as_bytes().to_vec(),
            target: claims.target.as_bytes().to_vec(),
            details: claims.details.to_vec(),
            subject: claims.subject.to_vec(),
            issued_at: claims.issued_at,
            expires_at: claims.expires_at,
        }
        .encode_to_vec();
        self.sign_payload(purpose.domain(), payload)
    }
}

/// Reads a grant signed by `key` for this purpose. The caller still compares it with its own
/// connection, join and challenge, and with the digests of what it received.
pub fn verify(key: &[u8; 32], purpose: Purpose, grant: &SignedGrant) -> Result<Claims, Error> {
    verify_payload(key, purpose.domain(), grant)?;
    let wire = Wire::decode(grant.payload.as_slice()).map_err(|_| Error::Invalid)?;
    if wire.version != 1 || wire.encode_to_vec() != grant.payload {
        return Err(Error::Invalid);
    }
    let digest = |bytes: &[u8]| <[u8; 32]>::try_from(bytes).map_err(|_| Error::Invalid);
    let claims = Claims {
        id: uuid(&wire.id)?,
        challenge: uuid(&wire.challenge)?,
        join: uuid(&wire.join)?,
        operator: uuid(&wire.operator)?,
        connection: Connection {
            tenant: uuid(&wire.tenant)?,
            device: uuid(&wire.device)?,
            id: uuid(&wire.connection)?,
        },
        target: uuid(&wire.target)?,
        details: digest(&wire.details)?,
        subject: digest(&wire.subject)?,
        issued_at: wire.issued_at,
        expires_at: wire.expires_at,
    };
    if !claims.valid() {
        return Err(Error::Invalid);
    }
    Ok(claims)
}

/// The target's key for one package. It lives only in memory and opens one package at most.
pub struct Recipient {
    secret: EphemeralPrivateKey,
    public: [u8; PUBLIC],
}

struct KeyLength;
impl KeyType for KeyLength {
    fn len(&self) -> usize {
        CHACHA20_POLY1305.key_len()
    }
}

fn new_key() -> Result<(EphemeralPrivateKey, [u8; PUBLIC]), Error> {
    let secret =
        EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).map_err(|_| Error::Invalid)?;
    let public = secret.compute_public_key().map_err(|_| Error::Invalid)?;
    let public = public.as_ref().try_into().map_err(|_| Error::Invalid)?;
    Ok((secret, public))
}

/// The key both ends derive. It is used once, for one package, so its nonce can be fixed.
fn shared(
    secret: EphemeralPrivateKey,
    theirs: &[u8],
    sender: &[u8],
    recipient: &[u8],
    binding: &[u8; 32],
) -> Result<LessSafeKey, Error> {
    let theirs = UnparsedPublicKey::new(&X25519, theirs);
    let key = agree_ephemeral(secret, &theirs, |secret| {
        let salt = Salt::new(HKDF_SHA256, b"MIDAS/domain-join-package/v1");
        let mut key = [0; 32];
        salt.extract(secret)
            .expand(&[sender, recipient, binding], KeyLength)?
            .fill(&mut key)?;
        UnboundKey::new(&CHACHA20_POLY1305, &key)
    })
    .map_err(|_| Error::Invalid)?
    .map_err(|_| Error::Invalid)?;
    Ok(LessSafeKey::new(key))
}

fn nonce() -> Nonce {
    Nonce::assume_unique_for_key([0; 12])
}

/// Encrypts a package to the target's key.
pub fn seal(
    recipient: &[u8; PUBLIC],
    binding: &[u8; 32],
    package: &[u8],
) -> Result<Vec<u8>, Error> {
    if package.is_empty() || package.len() > MAX_PACKAGE {
        return Err(Error::Invalid);
    }
    let (secret, public) = new_key()?;
    let key = shared(secret, recipient, &public, recipient, binding)?;
    let mut sealed = Vec::with_capacity(PUBLIC + package.len() + TAG);
    sealed.extend_from_slice(&public);
    sealed.extend_from_slice(package);
    let tag = key
        .seal_in_place_separate_tag(nonce(), Aad::from(binding), &mut sealed[PUBLIC..])
        .map_err(|_| Error::Invalid)?;
    sealed.extend_from_slice(tag.as_ref());
    Ok(sealed)
}

impl Recipient {
    pub fn generate() -> Result<Self, Error> {
        let (secret, public) = new_key()?;
        Ok(Self { secret, public })
    }

    pub fn public_key(&self) -> [u8; PUBLIC] {
        self.public
    }

    /// Decrypts the package. The key is spent by the attempt, whatever its outcome.
    pub fn open(self, binding: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, Error> {
        if sealed.len() <= PUBLIC + TAG || sealed.len() > MAX_SEALED {
            return Err(Error::Invalid);
        }
        let (sender, package) = sealed.split_at(PUBLIC);
        let key = shared(self.secret, sender, sender, &self.public, binding)?;
        let mut package = package.to_vec();
        let length = key
            .open_in_place(nonce(), Aad::from(binding), &mut package)
            .map_err(|_| Error::Signature)?
            .len();
        package.truncate(length);
        Ok(package)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAILS: Details<'static> = Details {
        domain: "corp.example",
        unit: "OU=Workstations,DC=corp,DC=example",
        name: "PC-01",
        reuse: false,
    };

    fn claims() -> Claims {
        Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::new_v4(),
            join: Uuid::new_v4(),
            operator: Uuid::new_v4(),
            connection: Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            },
            target: Uuid::new_v4(),
            details: DETAILS.digest(),
            subject: [7; 32],
            issued_at: 1_000,
            expires_at: 1_030,
        }
    }

    #[test]
    fn a_grant_serves_one_purpose_and_any_change_breaks_it() {
        let key = SigningKey::generate().unwrap();
        let claims = claims();
        let public = key.public_key();
        for (purpose, other) in [
            (Purpose::Provision, Purpose::Apply),
            (Purpose::Apply, Purpose::Provision),
        ] {
            let grant = key.sign_join(purpose, &claims).unwrap();
            assert_eq!(verify(&public, purpose, &grant), Ok(claims.clone()));
            assert_eq!(verify(&public, other, &grant), Err(Error::Signature));
            for index in 0..grant.payload.len() {
                let mut changed = grant.clone();
                changed.payload[index] ^= 1;
                assert_eq!(verify(&public, purpose, &changed), Err(Error::Signature));
            }
        }
        for change in [
            (|c: &mut Claims| c.expires_at = c.issued_at + 31) as fn(&mut Claims),
            |c| c.target = Uuid::nil(),
            |c| c.challenge = Uuid::nil(),
        ] {
            let mut changed = claims.clone();
            change(&mut changed);
            assert_eq!(key.sign_join(Purpose::Apply, &changed), Err(Error::Invalid));
        }
    }

    #[test]
    fn every_detail_changes_the_digest() {
        let base = DETAILS.digest();
        for changed in [
            Details {
                domain: "corp.exampl",
                unit: "eOU=Workstations,DC=corp,DC=example",
                ..DETAILS
            },
            Details {
                name: "PC-02",
                ..DETAILS
            },
            Details {
                reuse: true,
                ..DETAILS
            },
        ] {
            assert_ne!(changed.digest(), base);
        }
    }

    #[test]
    fn only_the_recipient_opens_a_package_and_only_for_its_join() {
        let package = b"computer account password".repeat(100);
        let claims = claims();
        let binding = claims.binding();
        let recipient = Recipient::generate().unwrap();
        let sealed = seal(&recipient.public_key(), &binding, &package).unwrap();
        assert!(
            !sealed.windows(16).any(|part| part == &package[..16]),
            "nothing of the package shows"
        );
        assert_eq!(recipient.open(&binding, &sealed), Ok(package.clone()));

        let stranger = Recipient::generate().unwrap();
        assert!(stranger.open(&binding, &sealed).is_err());
        for change in [
            (|c: &mut Claims| c.join = Uuid::new_v4()) as fn(&mut Claims),
            |c| c.target = Uuid::new_v4(),
            |c| c.connection.tenant = Uuid::new_v4(),
            |c| c.details = [0; 32],
        ] {
            let mut other = claims.clone();
            change(&mut other);
            let recipient = Recipient::generate().unwrap();
            let sealed = seal(&recipient.public_key(), &binding, &package).unwrap();
            assert!(recipient.open(&other.binding(), &sealed).is_err());
        }
        for index in [0, PUBLIC, sealed.len() - 1] {
            let recipient = Recipient::generate().unwrap();
            let mut sealed = seal(&recipient.public_key(), &binding, &package).unwrap();
            sealed[index] ^= 1;
            assert!(recipient.open(&binding, &sealed).is_err(), "byte {index}");
        }
        assert!(seal(&[0; 32], &binding, &package).is_err(), "a weak key");
        assert!(seal(&[9; 32], &binding, b"").is_err());
        assert!(seal(&[9; 32], &binding, &vec![1; MAX_PACKAGE + 1]).is_err());
    }
}
