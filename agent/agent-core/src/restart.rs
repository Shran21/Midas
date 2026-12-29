//! Restarts of this device. One starts only from a grant signed for this connection and the
//! agent's own single-use challenge. Signed-in users are warned first and may ask for later when
//! the grant allows it. A broken connection or a withdrawal during the notice stops it.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use midas_protocol::{
    Body, Welcome,
    restart::{Cancel, Challenge, Deliver, Prepare, Progress, Step},
    script::Phase,
};
use midas_remote_auth::{
    Connection, Error, SignedGrant,
    restart::{Claims, verify},
};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::script::journal::Journal;

const DELIVERY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Proceed,
    Postpone,
}

/// What restarts this platform.
pub trait Restarter: Send + Sync + 'static {
    /// Tells signed-in users and returns when the notice is over, when one of them decided, or
    /// soon after `stop` is set. Without signed-in users it returns at once.
    fn warn(&self, notice: Duration, may_postpone: bool, stop: &AtomicBool) -> Answer;
    /// Asks the operating system to restart now.
    fn restart(&self) -> io::Result<()>;
}

#[derive(Clone)]
pub struct Host {
    pub restarter: Arc<dyn Restarter>,
    pub journal: Arc<Journal>,
    pub tenant: Uuid,
    pub device: Uuid,
}

impl Host {
    pub fn connect(&self, welcome: &Welcome) -> Result<Option<Engine>, Error> {
        let Some(context) = &welcome.restarts else {
            return Ok(None);
        };
        let connection = Connection {
            tenant: self.tenant,
            device: self.device,
            id: id(&welcome.connection_id).ok_or(Error::Invalid)?,
        };
        if id(&context.tenant) != Some(self.tenant) || id(&context.device) != Some(self.device) {
            return Err(Error::Target);
        }
        let key = context
            .public_key
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid)?;
        Ok(Some(Engine::new(self.clone(), connection, key)))
    }
}

struct Pending {
    run: Uuid,
    challenge: Uuid,
    at: Instant,
}

/// The restart side of one server connection.
pub struct Engine {
    host: Host,
    connection: Connection,
    key: [u8; 32],
    pending: Option<Pending>,
    /// The restart in its notice period, with the switch that stops it.
    current: Option<(Uuid, Arc<AtomicBool>)>,
    out: mpsc::UnboundedSender<Body>,
    waiting: mpsc::UnboundedReceiver<Body>,
}

fn id(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok().filter(|id| !id.is_nil())
}

fn progress(run: Uuid, step: Step) -> Body {
    Body::RestartProgress(Progress {
        run: run.as_bytes().to_vec(),
        step: step as i32,
    })
}

impl Engine {
    pub fn new(host: Host, connection: Connection, key: [u8; 32]) -> Self {
        let (out, waiting) = mpsc::unbounded_channel();
        Self {
            host,
            connection,
            key,
            pending: None,
            current: None,
            out,
            waiting,
        }
    }

    pub async fn next(&mut self) -> Option<Body> {
        self.waiting.recv().await
    }

    pub fn receive(&mut self, message: Body, now: Instant) -> Option<Body> {
        match message {
            Body::RestartPrepare(message) => self.prepare(&message, now),
            Body::RestartDeliver(message) => self.deliver(&message, now),
            Body::RestartCancel(message) => {
                self.cancel(&message);
                None
            }
            _ => None,
        }
    }

    fn prepare(&mut self, message: &Prepare, now: Instant) -> Option<Body> {
        let run = id(&message.run)?;
        // A restart already carried out, or one that may have been, is never repeated.
        let fresh = self
            .host
            .journal
            .state(run)
            .is_ok_and(|state| state.phase() == Phase::Unknown);
        let challenge = if fresh && !self.host.journal.busy() {
            let challenge = Uuid::new_v4();
            self.pending = Some(Pending {
                run,
                challenge,
                at: now,
            });
            challenge.as_bytes().to_vec()
        } else {
            Vec::new()
        };
        Some(Body::RestartChallenge(Challenge {
            run: message.run.clone(),
            challenge,
        }))
    }

    fn deliver(&mut self, message: &Deliver, now: Instant) -> Option<Body> {
        let run = id(&message.run)?;
        let pending = self.pending.take_if(|pending| pending.run == run)?;
        let claims =
            SignedGrant::decode_checked(&message.grant).and_then(|grant| verify(&self.key, &grant));
        let accepted = claims.ok().filter(|claims| {
            claims.run == run
                && claims.challenge == pending.challenge
                && claims.connection == self.connection
                && now.duration_since(pending.at) < DELIVERY
        });
        let Some(claims) = accepted else {
            tracing::warn!(%run, "restart refused");
            return Some(progress(run, Step::Refused));
        };
        let stop = Arc::new(AtomicBool::new(false));
        if let Some((_, former)) = self.current.replace((run, stop.clone())) {
            former.store(true, Ordering::Release);
        }
        let (host, out) = (self.host.clone(), self.out.clone());
        std::thread::spawn(move || {
            let step = execute(&host, &claims, &stop, &out);
            tracing::info!(%run, ?step, "restart settled on this device");
            let _ = out.send(progress(run, step));
        });
        None
    }

    fn cancel(&mut self, message: &Cancel) {
        let Some(run) = id(&message.run) else {
            return;
        };
        self.pending.take_if(|pending| pending.run == run);
        if let Some((current, stop)) = &self.current
            && *current == run
        {
            stop.store(true, Ordering::Release);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some((_, stop)) = &self.current {
            stop.store(true, Ordering::Release);
        }
    }
}

/// Runs one accepted restart and returns the last step reported.
fn execute(
    host: &Host,
    claims: &Claims,
    stop: &AtomicBool,
    out: &mpsc::UnboundedSender<Body>,
) -> Step {
    let _ = out.send(progress(claims.run, Step::Warning));
    let notice = Duration::from_secs(claims.warning_seconds.into());
    let answer = host.restarter.warn(notice, claims.may_postpone, stop);
    if stop.load(Ordering::Acquire) {
        return Step::Cancelled;
    }
    if answer == Answer::Postpone && claims.may_postpone {
        return Step::Postponed;
    }
    // Written down first: should the device go down right away, the run counts as carried out.
    let entry = match host.journal.begin(claims.run) {
        Ok(entry) => entry,
        Err(error) => {
            tracing::error!(%error, "no restart: it could not be written down");
            return Step::Failed;
        }
    };
    let _ = out.send(progress(claims.run, Step::Restarting));
    match host.restarter.restart() {
        Ok(()) => Step::Restarting,
        Err(error) => {
            tracing::error!(%error, "the operating system did not accept the restart");
            entry.refused(midas_protocol::script::Refusal::Failed);
            Step::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use midas_remote_auth::SigningKey;
    use prost::Message;

    use super::*;

    struct Fake {
        answer: Answer,
        restarts: Mutex<usize>,
        /// Waits for the stop switch instead of ending the notice.
        waits: bool,
        fails: bool,
    }

    impl Restarter for Fake {
        fn warn(&self, _: Duration, _: bool, stop: &AtomicBool) -> Answer {
            while self.waits && !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.answer
        }
        fn restart(&self) -> io::Result<()> {
            *self.restarts.lock().unwrap() += 1;
            if self.fails {
                return Err(io::Error::other("denied"));
            }
            Ok(())
        }
    }

    struct Trial {
        key: SigningKey,
        fake: Arc<Fake>,
        engine: Engine,
        run: Uuid,
    }

    impl Trial {
        fn new(answer: Answer, waits: bool, fails: bool) -> Self {
            let key = SigningKey::generate().unwrap();
            let connection = Connection {
                tenant: Uuid::new_v4(),
                device: Uuid::new_v4(),
                id: Uuid::new_v4(),
            };
            let fake = Arc::new(Fake {
                answer,
                restarts: Mutex::default(),
                waits,
                fails,
            });
            let directory = std::env::temp_dir().join(format!("midas-restart-{}", Uuid::new_v4()));
            let host = Host {
                restarter: fake.clone(),
                journal: Arc::new(Journal::open(directory).unwrap()),
                tenant: connection.tenant,
                device: connection.device,
            };
            Self {
                engine: Engine::new(host, connection, key.public_key()),
                key,
                fake,
                run: Uuid::new_v4(),
            }
        }

        fn prepare(&mut self) -> Option<Uuid> {
            let prepare = Prepare {
                run: self.run.as_bytes().to_vec(),
            };
            let message = Body::RestartPrepare(prepare);
            let Some(Body::RestartChallenge(answer)) = self.engine.receive(message, Instant::now())
            else {
                panic!("an answer");
            };
            id(&answer.challenge)
        }

        fn claims(&self, challenge: Uuid, may_postpone: bool) -> Claims {
            Claims {
                id: Uuid::new_v4(),
                challenge,
                run: self.run,
                operator: Uuid::new_v4(),
                connection: self.engine.connection,
                warning_seconds: 60,
                may_postpone,
                issued_at: 100,
                expires_at: 130,
            }
        }

        fn deliver(&mut self, claims: &Claims, now: Instant) -> Option<Step> {
            let message = Body::RestartDeliver(Deliver {
                run: self.run.as_bytes().to_vec(),
                grant: self.key.sign_restart(claims).unwrap().encode_to_vec(),
            });
            self.engine.receive(message, now).map(step)
        }

        async fn steps(&mut self, count: usize) -> Vec<Step> {
            let mut steps = Vec::new();
            for _ in 0..count {
                steps.push(step(self.engine.next().await.unwrap()));
            }
            steps
        }

        fn restarts(&self) -> usize {
            *self.fake.restarts.lock().unwrap()
        }
    }

    fn step(body: Body) -> Step {
        match body {
            Body::RestartProgress(progress) => progress.step(),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_granted_restart_happens_once() {
        let mut trial = Trial::new(Answer::Proceed, false, false);
        let challenge = trial.prepare().unwrap();
        let claims = trial.claims(challenge, false);
        assert_eq!(trial.deliver(&claims, Instant::now()), None);
        assert_eq!(
            trial.steps(3).await,
            [Step::Warning, Step::Restarting, Step::Restarting]
        );
        assert_eq!(trial.prepare(), None, "never again under this id");
        assert_eq!(trial.deliver(&claims, Instant::now()), None);
        assert_eq!(trial.restarts(), 1);
    }

    #[tokio::test]
    async fn a_user_may_postpone_only_when_the_grant_allows_it() {
        for (allowed, last, restarts) in [(true, Step::Postponed, 0), (false, Step::Restarting, 1)]
        {
            let mut trial = Trial::new(Answer::Postpone, false, false);
            let challenge = trial.prepare().unwrap();
            let claims = trial.claims(challenge, allowed);
            trial.deliver(&claims, Instant::now());
            assert_eq!(trial.steps(2).await[1], last);
            assert_eq!(trial.restarts(), restarts);
            assert_eq!(
                trial.prepare().is_some(),
                allowed,
                "postponed may come again"
            );
        }
    }

    #[tokio::test]
    async fn a_withdrawn_foreign_or_late_restart_does_not_happen() {
        let mut trial = Trial::new(Answer::Proceed, true, false);
        let challenge = trial.prepare().unwrap();
        let claims = trial.claims(challenge, false);
        trial.deliver(&claims, Instant::now());
        let cancel = Cancel {
            run: trial.run.as_bytes().to_vec(),
        };
        trial
            .engine
            .receive(Body::RestartCancel(cancel), Instant::now());
        assert_eq!(trial.steps(2).await, [Step::Warning, Step::Cancelled]);

        type Change = fn(&mut Claims);
        let changes: [Change; 3] = [
            |claims| claims.challenge = Uuid::new_v4(),
            |claims| claims.connection.id = Uuid::new_v4(),
            |claims| claims.connection.device = Uuid::new_v4(),
        ];
        for change in changes {
            let challenge = trial.prepare().unwrap();
            let mut claims = trial.claims(challenge, false);
            change(&mut claims);
            assert_eq!(trial.deliver(&claims, Instant::now()), Some(Step::Refused));
        }
        let challenge = trial.prepare().unwrap();
        let claims = trial.claims(challenge, false);
        let late = Instant::now() + DELIVERY;
        assert_eq!(trial.deliver(&claims, late), Some(Step::Refused));
        assert_eq!(trial.restarts(), 0);
    }

    #[tokio::test]
    async fn a_refusal_of_the_system_is_reported() {
        let mut trial = Trial::new(Answer::Proceed, false, true);
        let challenge = trial.prepare().unwrap();
        let claims = trial.claims(challenge, false);
        trial.deliver(&claims, Instant::now());
        assert_eq!(trial.steps(3).await[2], Step::Failed);
    }
}
