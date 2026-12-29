//! The grant for one script run on one device. It has its own signature domain, so a remote
//! support grant never passes as a script run or the other way round, and it names the exact text
//! and parameters by digest: a changed script does not match its grant.

use prost::Message;
use ring::digest::{Context, SHA256};
use uuid::Uuid;

use crate::{Connection, Error, SignedGrant, SigningKey, uuid, verify_payload};

/// Time from signing until the run must have started; the run itself has its own limit.
pub const MAX_LIFETIME_SECONDS: i64 = 30;
pub const MAX_TIMEOUT_SECONDS: u32 = 3600;
const DOMAIN: &[u8] = b"MIDAS/script-run-grant/v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Powershell7,
    Powershell51,
    Cmd,
    Bash,
}

impl Language {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Powershell7 => "powershell7",
            Self::Powershell51 => "powershell51",
            Self::Cmd => "cmd",
            Self::Bash => "bash",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Powershell7, Self::Powershell51, Self::Cmd, Self::Bash]
            .into_iter()
            .find(|language| language.as_str() == name)
    }
}

/// The digest of a script version: its language and exact text.
pub fn content_digest(language: Language, body: &str) -> [u8; 32] {
    digest(
        b"MIDAS/script/v1\0",
        [language.as_str().as_bytes(), body.as_bytes()],
    )
}

/// The digest of a run's parameters, by name and value in the given order.
pub fn parameters_digest(parameters: &[(String, String)]) -> [u8; 32] {
    digest(
        b"MIDAS/script-parameters/v1\0",
        parameters
            .iter()
            .flat_map(|(name, value)| [name.as_bytes(), value.as_bytes()]),
    )
}

/// Every part is preceded by its length, so no two different lists give the same input.
fn digest<'a>(domain: &[u8], parts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    context.update(domain);
    for part in parts {
        context.update(&(part.len() as u64).to_le_bytes());
        context.update(part);
    }
    context.finish().as_ref().try_into().expect("SHA-256")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: Uuid,
    /// The agent's single-use answer to this run.
    pub challenge: Uuid,
    pub run: Uuid,
    pub operator: Uuid,
    pub connection: Connection,
    pub language: Language,
    pub content: [u8; 32],
    pub parameters: [u8; 32],
    /// The account the agent named for the run, such as `SYSTEM`.
    pub identity: String,
    pub timeout_seconds: u32,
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
            && identity_valid(&self.identity)
            && (1..=MAX_TIMEOUT_SECONDS).contains(&self.timeout_seconds)
            && self.issued_at >= 0
            && self.expires_at <= 253_402_300_799
            && lifetime.is_some_and(|seconds| (1..=MAX_LIFETIME_SECONDS).contains(&seconds))
    }
}

pub fn identity_valid(identity: &str) -> bool {
    !identity.trim().is_empty() && identity.len() <= 128 && !identity.chars().any(char::is_control)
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
    #[prost(string, tag = "9")]
    language: String,
    #[prost(bytes = "vec", tag = "10")]
    content: Vec<u8>,
    #[prost(bytes = "vec", tag = "11")]
    parameters: Vec<u8>,
    #[prost(string, tag = "12")]
    identity: String,
    #[prost(uint32, tag = "13")]
    timeout_seconds: u32,
    #[prost(int64, tag = "14")]
    issued_at: i64,
    #[prost(int64, tag = "15")]
    expires_at: i64,
}

impl SigningKey {
    pub fn sign_script(&self, claims: &Claims) -> Result<SignedGrant, Error> {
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
            language: claims.language.as_str().into(),
            content: claims.content.to_vec(),
            parameters: claims.parameters.to_vec(),
            identity: claims.identity.clone(),
            timeout_seconds: claims.timeout_seconds,
            issued_at: claims.issued_at,
            expires_at: claims.expires_at,
        }
        .encode_to_vec();
        self.sign_payload(DOMAIN, payload)
    }
}

/// Reads a grant signed by `key`. The caller still compares it with its own run, connection and
/// challenge, and with the digests of what it received.
pub fn verify(key: &[u8; 32], grant: &SignedGrant) -> Result<Claims, Error> {
    verify_payload(key, DOMAIN, grant)?;
    let wire = Wire::decode(grant.payload.as_slice()).map_err(|_| Error::Invalid)?;
    if wire.version != 1 || wire.encode_to_vec() != grant.payload {
        return Err(Error::Invalid);
    }
    let digest = |bytes: &[u8]| <[u8; 32]>::try_from(bytes).map_err(|_| Error::Invalid);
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
        language: Language::parse(&wire.language).ok_or(Error::Invalid)?,
        content: digest(&wire.content)?,
        parameters: digest(&wire.parameters)?,
        identity: wire.identity,
        timeout_seconds: wire.timeout_seconds,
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

    fn claims() -> Claims {
        Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::new_v4(),
            run: Uuid::new_v4(),
            operator: Uuid::new_v4(),
            connection: Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            },
            language: Language::Bash,
            content: content_digest(Language::Bash, "id"),
            parameters: parameters_digest(&[("Days".into(), "7".into())]),
            identity: "root".into(),
            timeout_seconds: 60,
            issued_at: 1_000,
            expires_at: 1_030,
        }
    }

    #[test]
    fn a_grant_round_trips_and_any_change_breaks_it() {
        let key = SigningKey::generate().unwrap();
        let claims = claims();
        let grant = key.sign_script(&claims).unwrap();
        assert_eq!(verify(&key.public_key(), &grant), Ok(claims.clone()));
        for index in 0..grant.payload.len() {
            let mut changed = grant.clone();
            changed.payload[index] ^= 1;
            assert_eq!(
                verify(&key.public_key(), &changed),
                Err(Error::Signature),
                "byte {index}"
            );
        }
        let other = SigningKey::generate().unwrap();
        assert_eq!(verify(&other.public_key(), &grant), Err(Error::Signature));
    }

    #[test]
    fn grants_of_the_two_kinds_are_not_interchangeable() {
        let key = SigningKey::generate().unwrap();
        let script = key.sign_script(&claims()).unwrap();
        assert!(matches!(
            crate::verify(&key.public_key(), &script),
            Err(Error::Signature)
        ));
        let remote = key
            .sign_payload(crate::DOMAIN, script.payload.clone())
            .unwrap();
        assert_eq!(verify(&key.public_key(), &remote), Err(Error::Signature));
    }

    #[test]
    fn unbounded_or_empty_claims_are_not_signed() {
        let key = SigningKey::generate().unwrap();
        for change in [
            (|c: &mut Claims| c.expires_at = c.issued_at + 31) as fn(&mut Claims),
            |c| c.expires_at = c.issued_at,
            |c| c.timeout_seconds = 0,
            |c| c.timeout_seconds = MAX_TIMEOUT_SECONDS + 1,
            |c| c.identity = " ".into(),
            |c| c.identity = "a\nb".into(),
            |c| c.challenge = Uuid::nil(),
            |c| c.connection.tenant = Uuid::nil(),
        ] {
            let mut changed = claims();
            change(&mut changed);
            assert_eq!(key.sign_script(&changed), Err(Error::Invalid));
        }
    }

    #[test]
    fn digests_separate_names_values_and_languages() {
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let base = parameters_digest(&[pair("a", "bc")]);
        assert_ne!(base, parameters_digest(&[pair("ab", "c")]));
        assert_ne!(base, parameters_digest(&[pair("a", "bc"), pair("", "")]));
        assert_ne!(
            content_digest(Language::Cmd, "dir"),
            content_digest(Language::Bash, "dir")
        );
    }
}
