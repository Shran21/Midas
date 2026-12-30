//! The grant for one interactive terminal on one device, in a signature domain of its own. It
//! names the shell, the account and the longest time the terminal may stay open.

use midas_protocol::tools::Scope;
use prost::Message;
use uuid::Uuid;

use crate::{
    Connection, Error, SignedGrant, SigningKey,
    script::{Language, identity_valid},
    uuid, verify_payload,
};

/// Time from signing until the shell must have started.
pub const MAX_LIFETIME_SECONDS: i64 = 30;
pub const MAX_OPEN_SECONDS: u32 = 8 * 3600;
const DOMAIN: &[u8] = b"MIDAS/terminal-grant/v1\0";

/// Whose rights the shell has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAs {
    /// The account of the agent's service.
    Service,
    /// The user signed in on the device, with their ordinary rights.
    User,
    /// The administrator of a Linux device, through a separate helper.
    Root,
}

impl RunAs {
    pub const ALL: [Self; 3] = [Self::Service, Self::User, Self::Root];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::User => "user",
            Self::Root => "root",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|run_as| run_as.as_str() == name)
    }
}

/// What the terminal runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Shell(Language),
    /// Files, processes and services within a scope.
    Tools(Scope),
}

impl Program {
    pub fn name(self) -> String {
        match self {
            Self::Shell(language) => language.as_str().into(),
            Self::Tools(scope) => format!("tools.{}", scope.letters()),
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        match name.strip_prefix("tools.") {
            Some(letters) => Scope::parse(letters).map(Self::Tools),
            None => Language::parse(name).map(Self::Shell),
        }
    }
    /// Whether an offer of this allows `other`.
    pub fn covers(self, other: Self) -> bool {
        match (self, other) {
            (Self::Tools(offered), Self::Tools(asked)) => offered.covers(asked),
            _ => self == other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: Uuid,
    /// The agent's single-use answer to this terminal.
    pub challenge: Uuid,
    pub terminal: Uuid,
    pub operator: Uuid,
    pub connection: Connection,
    pub program: Program,
    pub run_as: RunAs,
    /// The account the agent named for `run_as`.
    pub identity: String,
    pub open_seconds: u32,
    pub issued_at: i64,
    pub expires_at: i64,
}

impl Claims {
    fn valid(&self) -> bool {
        let lifetime = self.expires_at.checked_sub(self.issued_at);
        !self.id.is_nil()
            && !self.challenge.is_nil()
            && !self.terminal.is_nil()
            && !self.operator.is_nil()
            && self.connection.valid()
            && identity_valid(&self.identity)
            && (1..=MAX_OPEN_SECONDS).contains(&self.open_seconds)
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
    terminal: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    operator: Vec<u8>,
    #[prost(bytes = "vec", tag = "6")]
    tenant: Vec<u8>,
    #[prost(bytes = "vec", tag = "7")]
    device: Vec<u8>,
    #[prost(bytes = "vec", tag = "8")]
    connection: Vec<u8>,
    #[prost(string, tag = "9")]
    program: String,
    #[prost(string, tag = "10")]
    run_as: String,
    #[prost(string, tag = "11")]
    identity: String,
    #[prost(uint32, tag = "12")]
    open_seconds: u32,
    #[prost(int64, tag = "13")]
    issued_at: i64,
    #[prost(int64, tag = "14")]
    expires_at: i64,
}

impl SigningKey {
    pub fn sign_terminal(&self, claims: &Claims) -> Result<SignedGrant, Error> {
        if !claims.valid() {
            return Err(Error::Invalid);
        }
        let payload = Wire {
            version: 1,
            id: claims.id.as_bytes().to_vec(),
            challenge: claims.challenge.as_bytes().to_vec(),
            terminal: claims.terminal.as_bytes().to_vec(),
            operator: claims.operator.as_bytes().to_vec(),
            tenant: claims.connection.tenant.as_bytes().to_vec(),
            device: claims.connection.device.as_bytes().to_vec(),
            connection: claims.connection.id.as_bytes().to_vec(),
            program: claims.program.name(),
            run_as: claims.run_as.as_str().into(),
            identity: claims.identity.clone(),
            open_seconds: claims.open_seconds,
            issued_at: claims.issued_at,
            expires_at: claims.expires_at,
        }
        .encode_to_vec();
        self.sign_payload(DOMAIN, payload)
    }
}

/// Reads a grant signed by `key`. The caller still compares it with its own terminal, connection
/// and challenge.
pub fn verify(key: &[u8; 32], grant: &SignedGrant) -> Result<Claims, Error> {
    verify_payload(key, DOMAIN, grant)?;
    let wire = Wire::decode(grant.payload.as_slice()).map_err(|_| Error::Invalid)?;
    if wire.version != 1 || wire.encode_to_vec() != grant.payload {
        return Err(Error::Invalid);
    }
    let claims = Claims {
        id: uuid(&wire.id)?,
        challenge: uuid(&wire.challenge)?,
        terminal: uuid(&wire.terminal)?,
        operator: uuid(&wire.operator)?,
        connection: Connection {
            tenant: uuid(&wire.tenant)?,
            device: uuid(&wire.device)?,
            id: uuid(&wire.connection)?,
        },
        program: Program::parse(&wire.program).ok_or(Error::Invalid)?,
        run_as: RunAs::parse(&wire.run_as).ok_or(Error::Invalid)?,
        identity: wire.identity,
        open_seconds: wire.open_seconds,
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
            terminal: Uuid::new_v4(),
            operator: Uuid::new_v4(),
            connection: Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            },
            program: Program::Shell(Language::Bash),
            run_as: RunAs::Service,
            identity: "midas-agent".into(),
            open_seconds: 3600,
            issued_at: 1_000,
            expires_at: 1_030,
        }
    }

    #[test]
    fn a_grant_round_trips_and_any_change_breaks_it() {
        let key = SigningKey::generate().unwrap();
        let claims = claims();
        let grant = key.sign_terminal(&claims).unwrap();
        assert_eq!(verify(&key.public_key(), &grant), Ok(claims));
        for index in 0..grant.payload.len() {
            let mut changed = grant.clone();
            changed.payload[index] ^= 1;
            assert_eq!(verify(&key.public_key(), &changed), Err(Error::Signature));
        }
        assert_eq!(
            crate::script::verify(&key.public_key(), &grant),
            Err(Error::Signature),
            "not a script grant"
        );
    }

    #[test]
    fn a_scope_is_part_of_the_grant() {
        let key = SigningKey::generate().unwrap();
        for letters in ["r", "rw", "s", "rws"] {
            let scope = Scope::parse(letters).unwrap();
            let claims = Claims {
                program: Program::Tools(scope),
                ..claims()
            };
            let grant = key.sign_terminal(&claims).unwrap();
            assert_eq!(
                verify(&key.public_key(), &grant).unwrap().program,
                claims.program
            );
        }
        let all = Program::Tools(Scope::ALL);
        assert!(all.covers(Program::Tools(Scope::parse("w").unwrap())));
        assert!(!all.covers(Program::Shell(Language::Bash)));
        assert!(!Program::Shell(Language::Bash).covers(all));
    }

    #[test]
    fn unbounded_or_empty_claims_are_not_signed() {
        let key = SigningKey::generate().unwrap();
        for change in [
            (|c: &mut Claims| c.expires_at = c.issued_at + 31) as fn(&mut Claims),
            |c| c.open_seconds = 0,
            |c| c.open_seconds = MAX_OPEN_SECONDS + 1,
            |c| c.identity = String::new(),
            |c| c.challenge = Uuid::nil(),
        ] {
            let mut changed = claims();
            change(&mut changed);
            assert_eq!(key.sign_terminal(&changed), Err(Error::Invalid));
        }
    }
}
