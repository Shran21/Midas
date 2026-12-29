use std::sync::Mutex;

use midas_protocol::script::{Parameter, Phase, State as RunState, pieces};
use midas_remote_auth::SigningKey;
use prost::Message;

use super::*;

type Ran = (String, Vec<(String, String)>);

/// Records what reached execution, and answers as the test asks.
#[derive(Default)]
struct Fake {
    ran: Mutex<Vec<Ran>>,
    output: usize,
    /// Runs until it is told to stop.
    endless: bool,
}

impl Runner for Fake {
    fn identity(&self) -> String {
        "SYSTEM".into()
    }
    fn run(
        &self,
        job: &Job,
        stop: &AtomicBool,
        event: &(dyn Fn(Event<'_>) + Sync),
    ) -> Result<Exit, Refusal> {
        self.ran
            .lock()
            .unwrap()
            .push((job.body.clone(), job.parameters.clone()));
        event(Event::Started);
        event(Event::Output {
            error: false,
            data: &vec![b'x'; self.output],
        });
        if self.endless {
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            return Ok(Exit {
                ending: Ending::Cancelled,
                code: None,
            });
        }
        Ok(Exit {
            ending: Ending::Exited,
            code: Some(3),
        })
    }
}

struct Server {
    key: SigningKey,
    connection: Connection,
    fake: Arc<Fake>,
    journal: Arc<Journal>,
    engine: Engine,
    body: String,
    parameters: Vec<(String, String)>,
}

impl Server {
    fn new(fake: Fake) -> Self {
        let key = SigningKey::generate().unwrap();
        let connection = Connection {
            tenant: Uuid::new_v4(),
            device: Uuid::new_v4(),
            id: Uuid::new_v4(),
        };
        let fake = Arc::new(fake);
        let directory = std::env::temp_dir().join(format!("midas-runs-{}", Uuid::new_v4()));
        let journal = Arc::new(Journal::open(directory).unwrap());
        let engine =
            Engine::new(fake.clone(), journal.clone(), connection, key.public_key()).unwrap();
        Self {
            key,
            connection,
            fake,
            journal,
            engine,
            body: "Get-Date".into(),
            parameters: vec![("Days".into(), "7".into())],
        }
    }

    fn challenge(&mut self, run: Uuid, now: Instant) -> Uuid {
        let prepare = Prepare {
            run: run.as_bytes().to_vec(),
        };
        let Some(Body::ScriptChallenge(answer)) = self.engine.prepare(&prepare, now) else {
            panic!("a challenge");
        };
        assert_eq!(answer.identity, "SYSTEM");
        Uuid::from_slice(&answer.challenge).expect("the agent is free")
    }

    fn claims(&self, run: Uuid, challenge: Uuid) -> Claims {
        Claims {
            id: Uuid::new_v4(),
            challenge,
            run,
            operator: Uuid::new_v4(),
            connection: self.connection,
            language: Language::Powershell51,
            content: content_digest(Language::Powershell51, &self.body),
            parameters: parameters_digest(&self.parameters),
            identity: "SYSTEM".into(),
            timeout_seconds: 60,
            issued_at: 100,
            expires_at: 130,
        }
    }

    /// Delivers everything; returns the refusal, or `None` once the script was started.
    fn send(&mut self, claims: &Claims, now: Instant) -> Option<Refusal> {
        let grant = self.key.sign_script(claims).unwrap();
        self.send_signed(claims.run, grant.encode_to_vec(), now)
    }

    fn send_signed(&mut self, run: Uuid, grant: Vec<u8>, now: Instant) -> Option<Refusal> {
        let run = run.as_bytes().to_vec();
        let deliver = Deliver {
            run: run.clone(),
            grant,
            parameters: self
                .parameters
                .iter()
                .map(|(name, value)| Parameter {
                    name: name.clone(),
                    value: value.clone(),
                })
                .collect(),
            size: self.body.len() as u32,
        };
        let mut answer = self.engine.deliver(deliver, now);
        for piece in pieces(&run, &self.body) {
            answer = answer.or(self.engine.piece(piece, now));
        }
        answer.map(|body| match body {
            Body::ScriptStarted(started) => started.refusal(),
            other => panic!("{other:?}"),
        })
    }

    async fn finish(&mut self) -> (usize, Ended) {
        let mut output = 0;
        loop {
            match self.engine.next().await.unwrap() {
                Body::ScriptStarted(started) => assert_eq!(started.refusal(), Refusal::None),
                Body::ScriptOutput(part) => output += part.data.len(),
                Body::ScriptEnded(ended) => return (output, ended),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The same device on a new connection.
    fn reconnect(&mut self) {
        self.connection.id = Uuid::new_v4();
        self.engine = Engine::new(
            self.fake.clone(),
            self.journal.clone(),
            self.connection,
            self.key.public_key(),
        )
        .unwrap();
    }

    fn state(&mut self, run: Uuid, now: Instant) -> RunState {
        let query = Query {
            run: run.as_bytes().to_vec(),
        };
        match self.engine.receive(Body::ScriptQuery(query), now) {
            Some(Body::ScriptState(state)) => state,
            other => panic!("{other:?}"),
        }
    }

    fn runs(&self) -> usize {
        self.fake.ran.lock().unwrap().len()
    }
}

#[tokio::test]
async fn a_granted_script_runs_with_its_parameters_and_reports_its_end() {
    let mut server = Server::new(Fake {
        output: 100,
        ..Fake::default()
    });
    server.body = "# ő\n".repeat(12_000);
    let (run, now) = (Uuid::new_v4(), Instant::now());
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    let (output, ended) = server.finish().await;
    assert_eq!(
        (output, ended.exit_code, ended.truncated),
        (100, Some(3), false)
    );
    assert_eq!(ended.ending(), Ending::Exited);
    assert_eq!(
        server.fake.ran.lock().unwrap()[0],
        (server.body.clone(), server.parameters.clone())
    );
    // The agent is free again, and the spent grant starts nothing.
    assert_eq!(server.send(&claims, now), None);
    server.challenge(Uuid::new_v4(), now);
    assert_eq!(server.runs(), 1);
}

#[test]
fn changed_foreign_expired_and_replayed_runs_are_refused() {
    let now = Instant::now();
    type Change = fn(&mut Server, &mut Claims);
    let cases: [(&str, Change); 9] = [
        ("changed text", |server, _| server.body.push(' ')),
        ("changed parameter", |server, _| {
            server.parameters[0].1 = "8".into();
        }),
        ("other language", |_, claims| {
            claims.language = Language::Cmd
        }),
        ("other customer", |_, claims| {
            claims.connection.tenant = Uuid::new_v4();
        }),
        ("other device", |_, claims| {
            claims.connection.device = Uuid::new_v4();
        }),
        ("earlier connection", |_, claims| {
            claims.connection.id = Uuid::new_v4();
        }),
        ("other challenge", |_, claims| {
            claims.challenge = Uuid::new_v4();
        }),
        ("other account", |_, claims| {
            claims.identity = "admin".into()
        }),
        ("other key", |server, _| {
            server.key = SigningKey::generate().unwrap();
        }),
    ];
    for (name, change) in cases {
        let mut server = Server::new(Fake::default());
        let run = Uuid::new_v4();
        let challenge = server.challenge(run, now);
        let mut claims = server.claims(run, challenge);
        change(&mut server, &mut claims);
        assert_eq!(server.send(&claims, now), Some(Refusal::Grant), "{name}");
        assert_eq!(server.runs(), 0, "{name}");
    }

    let mut server = Server::new(Fake::default());
    let run = Uuid::new_v4();
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    let late = now + Duration::from_secs(30);
    assert_eq!(server.send(&claims, late), Some(Refusal::Expired));
    // The same grant again, against a new challenge for the same run.
    let grant = server.key.sign_script(&claims).unwrap().encode_to_vec();
    server.challenge(run, now);
    assert_eq!(server.send_signed(run, grant, now), Some(Refusal::Grant));
    assert_eq!(server.runs(), 0);
}

#[tokio::test]
async fn output_beyond_the_limit_is_dropped_and_reported() {
    let mut server = Server::new(Fake {
        output: MAX_OUTPUT + 1,
        ..Fake::default()
    });
    let (run, now) = (Uuid::new_v4(), Instant::now());
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    let (output, ended) = server.finish().await;
    assert_eq!((output, ended.truncated), (MAX_OUTPUT, true));
}

#[tokio::test]
async fn one_script_runs_at_a_time_and_ends_on_request_or_with_the_connection() {
    let endless = || Fake {
        endless: true,
        ..Fake::default()
    };
    let mut server = Server::new(endless());
    let (run, now) = (Uuid::new_v4(), Instant::now());
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    let other = Prepare {
        run: Uuid::new_v4().as_bytes().to_vec(),
    };
    let Some(Body::ScriptChallenge(busy)) = server.engine.prepare(&other, now) else {
        panic!("an answer");
    };
    assert!(busy.challenge.is_empty(), "one at a time");
    server.engine.cancel(&Cancel { run: other.run });
    server.engine.cancel(&Cancel {
        run: run.as_bytes().to_vec(),
    });
    let (_, ended) = server.finish().await;
    assert_eq!((ended.ending(), ended.exit_code), (Ending::Cancelled, None));

    let mut server = Server::new(endless());
    let run = Uuid::new_v4();
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    let fake = server.fake.clone();
    drop(server.engine);
    // The thread holds the runner only while the script runs.
    for _ in 0..500 {
        if Arc::strong_count(&fake) == 2 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the script outlived its connection");
}

#[tokio::test]
async fn a_repeated_delivery_reports_the_run_instead_of_starting_it_again() {
    let mut server = Server::new(Fake::default());
    let (run, now) = (Uuid::new_v4(), Instant::now());
    assert_eq!(server.state(run, now).phase(), Phase::Unknown);
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    server.finish().await;
    server.reconnect();
    let prepare = Body::ScriptPrepare(Prepare {
        run: run.as_bytes().to_vec(),
    });
    let Some(Body::ScriptState(state)) = server.engine.receive(prepare, now) else {
        panic!("a state, not a challenge");
    };
    assert_eq!(
        (state.phase(), state.ending(), state.exit_code),
        (Phase::Ended, Ending::Exited, Some(3))
    );
    assert_eq!(server.runs(), 1);
}

#[tokio::test]
async fn a_run_cut_off_by_the_connection_is_known_afterwards() {
    let mut server = Server::new(Fake {
        endless: true,
        ..Fake::default()
    });
    let (run, now) = (Uuid::new_v4(), Instant::now());
    let challenge = server.challenge(run, now);
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    while server.runs() == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(server.state(run, now).phase(), Phase::Running);
    server.reconnect();
    for _ in 0..500 {
        let state = server.state(run, now);
        if state.phase() == Phase::Ended {
            assert_eq!(state.ending(), Ending::Cancelled);
            // The device is free for another run again.
            server.challenge(Uuid::new_v4(), now);
            return;
        }
        assert_eq!(state.phase(), Phase::Running);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the cut run never ended");
}

#[tokio::test]
async fn nothing_starts_without_a_journal() {
    let mut server = Server::new(Fake::default());
    let (run, now) = (Uuid::new_v4(), Instant::now());
    let challenge = server.challenge(run, now);
    server.journal.remove_for_test();
    let claims = server.claims(run, challenge);
    assert_eq!(server.send(&claims, now), None);
    let Some(Body::ScriptStarted(answer)) = server.engine.next().await else {
        panic!("an answer");
    };
    assert_eq!((answer.refusal(), server.runs()), (Refusal::Failed, 0));
}
