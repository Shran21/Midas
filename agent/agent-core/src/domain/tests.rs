//! A made-up device and directory; no computer is joined to anything here.

use midas_protocol::remote::Context;
use midas_remote_auth::SigningKey;
use prost::Message;

use super::*;

const PACKAGE: &[u8] = b"a computer account and its password";

#[derive(Default)]
struct Computer {
    taken: Mutex<Vec<Vec<u8>>>,
    error: Mutex<u32>,
}
impl Target for Computer {
    fn look(&self, _: &str) -> Local {
        unreachable!()
    }
    fn apply(&self, package: &[u8]) -> Result<(), u32> {
        lock(&self.taken).push(package.to_vec());
        match *lock(&self.error) {
            0 => Ok(()),
            error => Err(error),
        }
    }
    fn verify(&self, domain: &str) -> Verified {
        Verified {
            domain: domain.into(),
            trusted: true,
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Directory(Mutex<Vec<String>>);
impl Provisioner for Directory {
    fn provision(
        &self,
        account: &Credentials,
        details: &Details,
    ) -> Result<Zeroizing<Vec<u8>>, u32> {
        lock(&self.0).push(format!("{} as {}", details.name, account.user));
        if details.name == "TAKEN" {
            return Err(2224);
        }
        Ok(PACKAGE.to_vec().into())
    }
}

/// One agent with a connection to the test's server.
struct Side {
    asked: Asked,
    key: SigningKey,
    connection: Connection,
}

impl Side {
    fn new(host: &Host) -> Self {
        let (tenant, device) = host.identity.unwrap();
        let key = SigningKey::generate().unwrap();
        let connection = Connection {
            tenant,
            device,
            id: Uuid::new_v4(),
        };
        let welcome = Welcome {
            connection_id: connection.id.as_bytes().to_vec(),
            domain: Some(Context {
                tenant: tenant.as_bytes().to_vec(),
                device: device.as_bytes().to_vec(),
                public_key: key.public_key().to_vec(),
            }),
            ..Default::default()
        };
        Self {
            asked: Asked::new(host.clone(), &welcome).unwrap(),
            key,
            connection,
        }
    }
    fn prepare(&mut self, join: Uuid, apply: bool) -> Option<Body> {
        let message = Prepare {
            run: join.as_bytes().to_vec(),
            apply,
        };
        self.asked
            .receive(Body::DomainPrepare(message), Instant::now())
    }
    fn ready(&mut self, join: Uuid, apply: bool) -> Ready {
        match self.prepare(join, apply) {
            Some(Body::DomainReady(ready)) => ready,
            other => panic!("{other:?}"),
        }
    }
    fn claims(&self, ready: &Ready, target: Uuid, details: &Details, subject: [u8; 32]) -> Claims {
        Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::from_slice(&ready.challenge).unwrap(),
            join: Uuid::from_slice(&ready.run).unwrap(),
            operator: Uuid::new_v4(),
            connection: self.connection,
            target,
            details: join::Details {
                domain: &details.domain,
                unit: &details.unit,
                name: &details.name,
                reuse: details.reuse,
            }
            .digest(),
            subject,
            issued_at: 1_000,
            expires_at: 1_030,
        }
    }
    fn sign(&self, purpose: Purpose, claims: &Claims) -> Vec<u8> {
        self.key.sign_join(purpose, claims).unwrap().encode_to_vec()
    }
    async fn answer(&mut self, message: Body) -> Body {
        match self.asked.receive(message, Instant::now()) {
            Some(answer) => answer,
            None => timeout(Duration::from_secs(10), self.asked.next())
                .await
                .unwrap(),
        }
    }
}

fn details(name: &str) -> Details {
    Details {
        domain: "corp.example".into(),
        unit: "OU=Workstations,DC=corp,DC=example".into(),
        name: name.into(),
        reuse: false,
    }
}

struct Trial {
    root: std::path::PathBuf,
    computer: Arc<Computer>,
    directory: Arc<Directory>,
    device: Host,
    connector: Host,
}

impl Trial {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("midas-domain-{}", Uuid::new_v4()));
        let tenant = Uuid::new_v4();
        let computer = Arc::new(Computer::default());
        let directory = Arc::new(Directory::default());
        let device = Host {
            target: Some(computer.clone()),
            journal: Some(Arc::new(Journal::open(root.clone()).unwrap())),
            identity: Some((tenant, Uuid::new_v4())),
            ..Default::default()
        };
        let connector = Host {
            account: Some(Credentials {
                user: "svc-join@corp.example".into(),
                password: "secret".to_owned().into(),
            }),
            provisioner: Some(directory.clone()),
            identity: Some((tenant, Uuid::new_v4())),
            ..Default::default()
        };
        Self {
            root,
            computer,
            directory,
            device,
            connector,
        }
    }
    /// The connector's sealed package for a key.
    async fn package(&self, join: Uuid, details: &Details, key: [u8; 32]) -> Provisioned {
        let mut side = Side::new(&self.connector);
        let ready = side.ready(join, false);
        assert!(ready.key.is_empty());
        let claims = side.claims(&ready, self.device.identity.unwrap().1, details, key);
        let message = Provision {
            run: ready.run,
            grant: side.sign(Purpose::Provision, &claims),
            details: Some(details.clone()),
        };
        match side.answer(Body::DomainProvision(message)).await {
            Body::DomainProvisioned(made) => made,
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn apply_message(side: &Side, claims: &Claims, details: &Details, sealed: &[u8]) -> Body {
    Body::DomainApply(Apply {
        run: claims.join.as_bytes().to_vec(),
        grant: side.sign(Purpose::Apply, claims),
        details: Some(details.clone()),
        sealed: sealed.to_vec(),
    })
}

fn applied(body: Body) -> (Outcome, u32) {
    match body {
        Body::DomainApplied(applied) => (applied.outcome(), applied.error),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_package_goes_from_the_connector_to_the_device_and_is_taken_once() {
    let trial = Trial::new();
    let details = details("PC-01");
    let join = Uuid::new_v4();
    let mut first = Side::new(&trial.device);
    let ready = first.ready(join, true);
    let key: [u8; 32] = ready.key.clone().try_into().unwrap();
    let made = trial.package(join, &details, key).await;
    assert_eq!(made.outcome(), Outcome::Done);
    assert!(
        !made
            .sealed
            .windows(PACKAGE.len())
            .any(|part| part == PACKAGE)
    );
    assert_eq!(
        *lock(&trial.directory.0),
        ["PC-01 as svc-join@corp.example"]
    );

    // The device came back on another connection; its key is still the same.
    let mut second = Side::new(&trial.device);
    let again = second.ready(join, true);
    assert_eq!(again.key, ready.key);
    assert_ne!(again.challenge, ready.challenge);
    let device = trial.device.identity.unwrap().1;
    let subject = package_digest(&made.sealed);
    let claims = second.claims(&again, device, &details, subject);
    let message = apply_message(&second, &claims, &details, &made.sealed);
    assert_eq!(
        applied(second.answer(message.clone()).await),
        (Outcome::Done, 0)
    );
    assert_eq!(*lock(&trial.computer.taken), [PACKAGE]);

    // Neither a repeated delivery nor a new announcement does it again.
    assert_eq!(applied(second.answer(message).await).0, Outcome::Refused);
    let known = Side::new(&trial.device).prepare(join, true).unwrap();
    assert_eq!(applied(known), (Outcome::Done, 0));
    assert_eq!(lock(&trial.computer.taken).len(), 1);
}

#[tokio::test]
async fn grants_and_packages_for_anything_else_are_refused() {
    let trial = Trial::new();
    let details = details("PC-01");
    let device = trial.device.identity.unwrap().1;
    type Change = fn(&mut Claims);
    let changes: [Change; 6] = [
        |c| c.challenge = Uuid::new_v4(),
        |c| c.join = Uuid::new_v4(),
        |c| c.target = Uuid::new_v4(),
        |c| c.connection.id = Uuid::new_v4(),
        |c| c.details = [1; 32],
        |c| c.subject = [1; 32],
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let join = Uuid::new_v4();
        let mut side = Side::new(&trial.device);
        let ready = side.ready(join, true);
        let key = ready.key.clone().try_into().unwrap();
        let made = trial.package(join, &details, key).await;
        let subject = package_digest(&made.sealed);
        let mut claims = side.claims(&ready, device, &details, subject);
        change(&mut claims);
        let mut message = apply_message(&side, &claims, &details, &made.sealed);
        if let Body::DomainApply(message) = &mut message {
            message.run = join.as_bytes().to_vec();
        }
        let answer = applied(side.answer(message).await);
        assert_eq!(answer.0, Outcome::Refused, "{index}");
    }
    // A grant for the other purpose, and a package sealed to somebody else.
    let join = Uuid::new_v4();
    let mut side = Side::new(&trial.device);
    let ready = side.ready(join, true);
    let foreign = Recipient::generate().unwrap().public_key();
    let made = trial.package(join, &details, foreign).await;
    let subject = package_digest(&made.sealed);
    let claims = side.claims(&ready, device, &details, subject);
    let mut message = apply_message(&side, &claims, &details, &made.sealed);
    let good = message.clone();
    if let Body::DomainApply(message) = &mut message {
        message.grant = side.sign(Purpose::Provision, &claims);
    }
    assert_eq!(applied(side.answer(message).await).0, Outcome::Refused);
    // The refused attempt has spent the challenge.
    assert_eq!(applied(side.answer(good).await).0, Outcome::Refused);
    let ready = side.ready(join, true);
    let claims = side.claims(&ready, device, &details, subject);
    let message = apply_message(&side, &claims, &details, &made.sealed);
    assert_eq!(applied(side.answer(message).await).0, Outcome::Unreadable);
    assert!(lock(&trial.computer.taken).is_empty());
}

#[tokio::test]
async fn failures_carry_the_windows_code_and_an_interrupted_join_stays_unknown() {
    let trial = Trial::new();
    let taken = details("TAKEN");
    let made = trial.package(Uuid::new_v4(), &taken, [9; 32]).await;
    assert_eq!((made.outcome(), made.error), (Outcome::Failed, 2224));
    assert!(made.sealed.is_empty());

    *lock(&trial.computer.error) = 2691;
    let details = details("PC-01");
    let join = Uuid::new_v4();
    let mut side = Side::new(&trial.device);
    let ready = side.ready(join, true);
    let key = ready.key.clone().try_into().unwrap();
    let made = trial.package(join, &details, key).await;
    let device = trial.device.identity.unwrap().1;
    let subject = package_digest(&made.sealed);
    let claims = side.claims(&ready, device, &details, subject);
    let message = apply_message(&side, &claims, &details, &made.sealed);
    assert_eq!(applied(side.answer(message).await), (Outcome::Failed, 2691));
    let known = Side::new(&trial.device).prepare(join, true).unwrap();
    assert_eq!(applied(known), (Outcome::Failed, 2691));

    // The agent stopped in the middle: only its beginning is written down.
    let cut = Uuid::new_v4();
    drop(trial.device.journal.as_ref().unwrap().begin(cut).unwrap());
    let known = side.prepare(cut, true).unwrap();
    assert_eq!(applied(known), (Outcome::Interrupted, 0));
}

#[tokio::test]
async fn a_device_tells_what_it_is_a_member_of() {
    let trial = Trial::new();
    let ask = |domain: &str| {
        Body::DomainVerify(midas_protocol::domain::Verify {
            run: vec![3; 16],
            domain: domain.into(),
        })
    };
    let mut device = Side::new(&trial.device);
    let Body::DomainVerified(verified) = device.answer(ask("corp.example")).await else {
        panic!()
    };
    assert_eq!(
        (verified.run, verified.domain.as_str(), verified.trusted),
        (vec![3; 16], "corp.example", true)
    );
    let now = Instant::now();
    assert!(device.asked.receive(ask("not a domain"), now).is_none());
    let mut connector = Side::new(&trial.connector);
    assert!(connector.asked.receive(ask("corp.example"), now).is_none());
}

#[test]
fn only_what_a_side_can_do_is_answered() {
    let trial = Trial::new();
    assert!(
        Side::new(&trial.device)
            .prepare(Uuid::new_v4(), false)
            .is_none()
    );
    assert!(
        Side::new(&trial.connector)
            .prepare(Uuid::new_v4(), true)
            .is_none()
    );
    assert!(!trial.connector.can_apply() && !trial.device.can_provision());
}
