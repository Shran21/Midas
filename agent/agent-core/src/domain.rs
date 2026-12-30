//! Joining a device to a domain. The device's side and the connector's both look first, which only
//! reads. Then the connector creates the computer in the directory and seals the package to the
//! device's own key, and the device takes it for its next restart. Each part needs a grant signed
//! for this very connection, join and challenge.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use midas_protocol::{
    Body, Welcome,
    directory::{domain_dn, within},
    domain::{
        Applied, Apply, Checked, Details, Outcome, Prepare, Provision, Provisioned, Ready, Units,
        Verified, valid_computer_name,
    },
    script::{Ending, Phase},
};
use midas_remote_auth::{
    Connection, Error, SignedGrant,
    join::{self, Claims, MAX_PACKAGE, Purpose, Recipient, package_digest, seal},
};
use tokio::{net::TcpStream, sync::mpsc, time::timeout};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    directory::Credentials,
    script::{Exit, journal::Journal},
};

/// Kerberos and SMB, which joining uses beside LDAP.
const PORTS: [u16; 3] = [88, 389, 445];
const REACH: Duration = Duration::from_secs(5);

/// What the platform tells; `Checked::clock_ahead` and the ports are added here.
pub struct Local {
    pub checked: Checked,
    /// The address of the domain controller that was found.
    pub controller: Option<std::net::IpAddr>,
}

/// A device that can be joined to a domain.
pub trait Target: Send + Sync + 'static {
    fn look(&self, domain: &str) -> Local;
    /// Takes the package for the next restart, on a device that is in no domain. An error is the
    /// platform's code.
    fn apply(&self, package: &[u8]) -> Result<(), u32>;
    /// What this device is a member of now, and whether the domain accepts it.
    fn verify(&self, domain: &str) -> Verified;
}

/// Creates computers in the directory with the rights of an account.
pub trait Provisioner: Send + Sync + 'static {
    fn provision(
        &self,
        account: &Credentials,
        details: &Details,
    ) -> Result<Zeroizing<Vec<u8>>, u32>;
}

/// The key of the join this device waits for; it outlives a connection but not the agent.
type Key = Arc<Mutex<Option<(Uuid, Recipient)>>>;

#[derive(Clone, Default)]
pub struct Host {
    /// Present when this device may be joined.
    pub target: Option<Arc<dyn Target>>,
    /// Where the joins this device has begun are written down.
    pub journal: Option<Arc<Journal>>,
    /// The account that creates computers; never the one that only reads the directory.
    pub account: Option<Credentials>,
    /// Present on a platform that can create them.
    pub provisioner: Option<Arc<dyn Provisioner>>,
    /// The tenant and device this agent is enrolled as.
    pub identity: Option<(Uuid, Uuid)>,
    pub key: Key,
}

impl Host {
    pub fn can_apply(&self) -> bool {
        self.target.is_some() && self.journal.is_some() && self.identity.is_some()
    }
    pub fn can_provision(&self) -> bool {
        self.account.is_some() && self.provisioner.is_some() && self.identity.is_some()
    }

    /// This connection and the key its grants are signed with; the server must name this device.
    fn grants(&self, welcome: &Welcome) -> Result<Option<(Connection, [u8; 32])>, Error> {
        let Some(context) = &welcome.domain else {
            return Ok(None);
        };
        let (tenant, device) = self.identity.ok_or(Error::Target)?;
        if id(&context.tenant) != Some(tenant) || id(&context.device) != Some(device) {
            return Err(Error::Target);
        }
        let connection = Connection {
            tenant,
            device,
            id: id(&welcome.connection_id).ok_or(Error::Invalid)?,
        };
        let key = context.public_key.as_slice();
        Ok(Some((
            connection,
            key.try_into().map_err(|_| Error::Invalid)?,
        )))
    }
}

fn id(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok().filter(|id| !id.is_nil())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// An announced part of a join, waiting for its grant.
struct Prepared {
    join: Uuid,
    challenge: Uuid,
    apply: bool,
    at: Instant,
}

/// Works on one question at a time; the server does not ask another before it is answered.
pub(crate) struct Asked {
    host: Host,
    grants: Option<(Connection, [u8; 32])>,
    prepared: Option<Prepared>,
    answers: mpsc::Sender<Body>,
    waiting: mpsc::Receiver<Body>,
}

impl Asked {
    pub fn new(host: Host, welcome: &Welcome) -> Result<Self, Error> {
        let (answers, waiting) = mpsc::channel(4);
        Ok(Self {
            grants: host.grants(welcome)?,
            host,
            prepared: None,
            answers,
            waiting,
        })
    }

    pub async fn next(&mut self) -> Body {
        match self.waiting.recv().await {
            Some(body) => body,
            None => std::future::pending().await,
        }
    }

    /// Handles a message of the server; an answer that needs no work goes back at once.
    pub fn receive(&mut self, message: Body, now: Instant) -> Option<Body> {
        let answers = self.answers.clone();
        match message {
            Body::DomainCheck(asked) => {
                let target = self.host.target.clone()?;
                domain_dn(&asked.domain)?;
                tokio::spawn(async move {
                    let look = tokio::task::spawn_blocking(move || target.look(&asked.domain));
                    let Ok(Local {
                        mut checked,
                        controller,
                    }) = look.await
                    else {
                        return;
                    };
                    checked.run = asked.run;
                    if let Some(controller) = controller {
                        reach(controller, &mut checked).await;
                    }
                    let _ = answers.send(Body::DomainChecked(checked)).await;
                });
                None
            }
            Body::DomainUnits(asked) => {
                let account = self.host.account.clone()?;
                tokio::spawn(async move {
                    let found = units(&asked, &account).await;
                    let _ = answers.send(Body::DomainUnitsFound(found)).await;
                });
                None
            }
            Body::DomainVerify(asked) => {
                let target = self.host.target.clone()?;
                domain_dn(&asked.domain)?;
                tokio::task::spawn_blocking(move || {
                    let verified = Verified {
                        run: asked.run,
                        ..target.verify(&asked.domain)
                    };
                    let _ = answers.blocking_send(Body::DomainVerified(verified));
                });
                None
            }
            Body::DomainPrepare(message) => self.prepare(&message, now),
            Body::DomainProvision(message) => self.provision(message, now),
            Body::DomainApply(message) => self.apply(message, now),
            _ => None,
        }
    }

    fn prepare(&mut self, message: &Prepare, now: Instant) -> Option<Body> {
        let join = id(&message.run)?;
        self.grants?;
        let mut key = Vec::new();
        if message.apply {
            if !self.host.can_apply() {
                return None;
            }
            if let Some(known) = self.known(join)? {
                return Some(Body::DomainApplied(known));
            }
            let mut held = lock(&self.host.key);
            if held.as_ref().is_none_or(|(of, _)| *of != join) {
                *held = Some((join, Recipient::generate().ok()?));
            }
            key = held.as_ref()?.1.public_key().to_vec();
        } else if !self.host.can_provision() {
            return None;
        }
        let challenge = Uuid::new_v4();
        self.prepared = Some(Prepared {
            join,
            challenge,
            apply: message.apply,
            at: now,
        });
        Some(Body::DomainReady(Ready {
            run: message.run.clone(),
            challenge: challenge.as_bytes().to_vec(),
            key,
        }))
    }

    /// What this device wrote down about a join; `Some(None)` when it never began. An unreadable
    /// journal answers nothing, so nothing is delivered on its word.
    #[allow(clippy::option_option)]
    fn known(&self, join: Uuid) -> Option<Option<Applied>> {
        let state = match self.host.journal.as_ref()?.state(join) {
            Ok(state) => state,
            Err(error) => {
                tracing::error!(%join, %error, "domain journal not readable");
                return None;
            }
        };
        let (outcome, error) = match state.phase() {
            Phase::Unknown => return Some(None),
            // Its answer is still to come.
            Phase::Running => return None,
            Phase::Ended if state.exit_code == Some(0) => (Outcome::Done, 0),
            Phase::Ended => (
                Outcome::Failed,
                state.exit_code.unwrap_or_default().cast_unsigned(),
            ),
            Phase::Refused => (Outcome::Unreadable, 0),
            Phase::Interrupted => (Outcome::Interrupted, 0),
        };
        Some(Some(Applied {
            run: join.as_bytes().to_vec(),
            outcome: outcome as i32,
            error,
        }))
    }

    /// Checks a grant against the pending challenge, which the first attempt spends.
    fn granted(
        &mut self,
        purpose: Purpose,
        run: &[u8],
        grant: &[u8],
        details: Option<&Details>,
        now: Instant,
    ) -> Option<Claims> {
        let (connection, key) = self.grants?;
        let prepared = self.prepared.take()?;
        let details = details?;
        let claims = SignedGrant::decode_checked(grant)
            .and_then(|grant| join::verify(&key, purpose, &grant))
            .ok()?;
        // Measured on this device's own clock, so clocks need not agree.
        let lifetime = Duration::from_secs((claims.expires_at - claims.issued_at).max(0) as u64);
        let digest = join::Details {
            domain: &details.domain,
            unit: &details.unit,
            name: &details.name,
            reuse: details.reuse,
        }
        .digest();
        let fits = domain_dn(&details.domain).is_some_and(|domain| within(&details.unit, &domain))
            && valid_computer_name(&details.name);
        (id(run) == Some(prepared.join)
            && prepared.apply == (purpose == Purpose::Apply)
            && claims.join == prepared.join
            && claims.challenge == prepared.challenge
            && claims.connection == connection
            && claims.details == digest
            && fits
            && now.duration_since(prepared.at) < lifetime)
            .then_some(claims)
    }

    fn provision(&mut self, message: Provision, now: Instant) -> Option<Body> {
        let run = message.run;
        let claims = self.granted(
            Purpose::Provision,
            &run,
            &message.grant,
            message.details.as_ref(),
            now,
        );
        let refused = Provisioned {
            run: run.clone(),
            outcome: Outcome::Refused as i32,
            ..Default::default()
        };
        let (Some(claims), Some(details), Some(account), Some(provisioner)) = (
            claims,
            message.details,
            self.host.account.clone(),
            self.host.provisioner.clone(),
        ) else {
            tracing::warn!("creating a computer in the domain refused");
            return Some(Body::DomainProvisioned(refused));
        };
        tracing::info!(join = %claims.join, operator = %claims.operator, name = details.name, "creating a computer in the domain");
        let answers = self.answers.clone();
        tokio::task::spawn_blocking(move || {
            let made = provisioner.provision(&account, &details);
            let (outcome, error, sealed) = match made {
                Ok(package) => match seal(&claims.subject, &claims.binding(), &package) {
                    Ok(sealed) => (Outcome::Done, 0, sealed),
                    Err(_) => {
                        tracing::error!(
                            bytes = package.len(),
                            limit = MAX_PACKAGE,
                            "the domain package could not be sealed"
                        );
                        (Outcome::Unreadable, 0, Vec::new())
                    }
                },
                Err(error) => (Outcome::Failed, error, Vec::new()),
            };
            tracing::info!(join = %claims.join, ?outcome, error, "computer in the domain");
            let _ = answers.blocking_send(Body::DomainProvisioned(Provisioned {
                run,
                outcome: outcome as i32,
                error,
                sealed,
            }));
        });
        None
    }

    fn apply(&mut self, message: Apply, now: Instant) -> Option<Body> {
        let run = message.run;
        let answer = |outcome: Outcome| {
            Some(Body::DomainApplied(Applied {
                run: run.clone(),
                outcome: outcome as i32,
                error: 0,
            }))
        };
        let details = message.details.as_ref();
        let claims = self
            .granted(Purpose::Apply, &run, &message.grant, details, now)
            .filter(|claims| {
                claims.target == claims.connection.device
                    && claims.subject == package_digest(&message.sealed)
            });
        let (Some(claims), Some(target), Some(journal)) =
            (claims, self.host.target.clone(), self.host.journal.clone())
        else {
            tracing::warn!("joining a domain refused");
            return answer(Outcome::Refused);
        };
        let held = lock(&self.host.key).take_if(|(of, _)| *of == claims.join);
        let package = held.and_then(|(_, key)| key.open(&claims.binding(), &message.sealed).ok());
        let Some(package) = package.map(Zeroizing::new) else {
            tracing::error!(join = %claims.join, "the domain package could not be opened");
            return answer(Outcome::Unreadable);
        };
        // Written down first: a join that has begun is never begun again.
        let entry = match journal.begin(claims.join) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::error!(join = %claims.join, %error, "not joined: it could not be written down");
                return answer(Outcome::Refused);
            }
        };
        tracing::info!(join = %claims.join, operator = %claims.operator, "taking a domain package");
        let answers = self.answers.clone();
        tokio::task::spawn_blocking(move || {
            let (outcome, error) = match target.apply(&package) {
                Ok(()) => (Outcome::Done, 0),
                Err(error) => (Outcome::Failed, error),
            };
            entry.ended(
                Exit {
                    ending: Ending::Exited,
                    code: Some(error.cast_signed()),
                },
                false,
            );
            tracing::info!(join = %claims.join, ?outcome, error, "domain package");
            let _ = answers.blocking_send(Body::DomainApplied(Applied {
                run,
                outcome: outcome as i32,
                error,
            }));
        });
        None
    }
}

async fn units(asked: &Units, account: &Credentials) -> midas_protocol::domain::UnitsFound {
    let mut found = crate::directory::units(asked, account)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(error, "organizational unit not checked");
            midas_protocol::domain::UnitsFound {
                error: error.into(),
                ..Default::default()
            }
        });
    found.run = asked.run.clone();
    found
}

async fn reach(controller: std::net::IpAddr, checked: &mut Checked) {
    let tries = PORTS.map(|port| async move {
        let address = SocketAddr::new(controller, port);
        matches!(timeout(REACH, TcpStream::connect(address)).await, Ok(Ok(_))).then_some(port)
    });
    let open = futures_util::future::join_all(tries).await;
    checked.closed_ports = PORTS
        .into_iter()
        .filter(|port| !open.contains(&Some(*port)))
        .map(u32::from)
        .collect();
    let address = SocketAddr::new(controller, 389);
    checked.clock_ahead = crate::directory::clock_ahead(&format!("ldap://{address}")).await;
}

#[cfg(test)]
mod tests;
