use midas_protocol::terminal::{Close, Taken};
use midas_remote_auth::{SigningKey, script::Language, terminal::Claims};
use prost::Message;

use super::*;

const TIME: Duration = Duration::from_secs(20);

/// Repeats what is typed; `exit` ends it with code 3 and `flood` prints without end.
#[derive(Default)]
struct Echo {
    finished: Arc<AtomicBool>,
    exit: Arc<Mutex<Option<i32>>>,
}
struct Output(blocking::Receiver<Vec<u8>>, Vec<u8>, Arc<AtomicBool>);
struct Input(blocking::Sender<Vec<u8>>, Arc<Mutex<Option<i32>>>);
struct Held(Arc<AtomicBool>, Arc<Mutex<Option<i32>>>);

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.1.is_empty() {
            match self.0.recv_timeout(Duration::from_millis(5)) {
                Ok(data) if data == b"flood" => {
                    self.1 = vec![b'x'; 2 * WINDOW];
                }
                Ok(data) => self.1 = data,
                Err(_) if self.2.load(Ordering::Acquire) => return Ok(0),
                Err(_) => {}
            }
        }
        let length = buffer.len().min(self.1.len());
        buffer[..length].copy_from_slice(&self.1[..length]);
        self.1.drain(..length);
        Ok(length)
    }
}
impl Write for Input {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data == b"exit" {
            *lock(&self.1) = Some(3);
        } else {
            let _ = self.0.send(data.to_vec());
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Control for Held {
    fn resize(&self, _: Size) -> io::Result<()> {
        Ok(())
    }
    fn exited(&mut self) -> io::Result<Option<Option<i32>>> {
        Ok(lock(&self.1).map(Some))
    }
    fn finish(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
impl Consoles for Echo {
    fn offers(&self) -> Vec<Offer> {
        vec![Offer {
            program: Program::Shell(Language::Bash),
            run_as: RunAs::Service,
            identity: "midas".into(),
        }]
    }
    fn open(&self, _: &Offer, _: Size) -> Result<Console, Refusal> {
        let (sender, receiver) = blocking::channel();
        Ok(Console {
            output: Box::new(Output(receiver, Vec::new(), self.finished.clone())),
            input: Box::new(Input(sender, self.exit.clone())),
            control: Box::new(Held(self.finished.clone(), self.exit.clone())),
        })
    }
}

struct Trial {
    engine: Engine,
    key: SigningKey,
    connection: Connection,
    terminal: Uuid,
    finished: Arc<AtomicBool>,
}

fn trial(idle: Duration) -> Trial {
    let key = SigningKey::generate().unwrap();
    let connection = Connection {
        tenant: Uuid::new_v4(),
        device: Uuid::new_v4(),
        id: Uuid::new_v4(),
    };
    let echo = Echo::default();
    Trial {
        finished: echo.finished.clone(),
        engine: Engine::new(Arc::new(echo), connection, key.public_key(), idle),
        key,
        connection,
        terminal: Uuid::new_v4(),
    }
}

impl Trial {
    fn name(&self) -> Vec<u8> {
        self.terminal.as_bytes().to_vec()
    }
    fn prepare(&mut self) -> Challenge {
        let message = Body::TerminalPrepare(Prepare {
            terminal: self.name(),
            tools: false,
        });
        match self.engine.receive(message, Instant::now()) {
            Some(Body::TerminalChallenge(challenge)) => challenge,
            other => panic!("{other:?}"),
        }
    }
    fn claims(&self, challenge: &Challenge) -> Claims {
        Claims {
            id: Uuid::new_v4(),
            challenge: Uuid::from_slice(&challenge.challenge).unwrap(),
            terminal: self.terminal,
            operator: Uuid::new_v4(),
            connection: self.connection,
            program: Program::Shell(Language::Bash),
            run_as: RunAs::Service,
            identity: "midas".into(),
            open_seconds: 60,
            issued_at: 1_000,
            expires_at: 1_030,
        }
    }
    fn open(&mut self, claims: &Claims, now: Instant) -> Option<Body> {
        let message = Body::TerminalOpen(Open {
            terminal: self.name(),
            grant: self.key.sign_terminal(claims).unwrap().encode_to_vec(),
            columns: 80,
            rows: 25,
        });
        self.engine.receive(message, now)
    }
    fn start(&mut self) {
        let challenge = self.prepare();
        let claims = self.claims(&challenge);
        assert_eq!(self.open(&claims, Instant::now()), None);
        assert!(matches!(self.next(), Body::TerminalOpened(m) if m.refusal == 0));
    }
    fn next(&mut self) -> Body {
        let until = Instant::now() + TIME;
        while Instant::now() < until {
            if let Ok(message) = self.engine.waiting.try_recv() {
                return message;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing arrived");
    }
    fn send(&mut self, text: &str) {
        let message = Body::TerminalInput(Data {
            terminal: self.name(),
            data: text.as_bytes().to_vec(),
        });
        assert_eq!(self.engine.receive(message, Instant::now()), None);
    }
    fn end(&mut self) -> Ended {
        loop {
            if let Body::TerminalEnded(ended) = self.next() {
                return ended;
            }
        }
    }
}

#[test]
fn what_is_typed_comes_back_and_the_exit_code_ends_it() {
    let mut trial = trial(IDLE);
    trial.start();
    trial.send("árvíz");
    assert!(matches!(trial.next(), Body::TerminalOutput(m) if m.data == "árvíz".as_bytes()));
    // One terminal at a time.
    assert!(trial.prepare().challenge.is_empty());
    trial.send("exit");
    let ended = trial.end();
    assert_eq!((ended.ending(), ended.exit_code), (Ending::Exited, Some(3)));
    assert!(trial.finished.load(Ordering::Acquire));
    assert!(!trial.prepare().challenge.is_empty());
}

#[test]
fn only_the_grant_for_this_terminal_opens_it_and_only_once() {
    let changes: [fn(&mut Claims); 6] = [
        |c| c.terminal = Uuid::new_v4(),
        |c| c.challenge = Uuid::new_v4(),
        |c| c.connection.device = Uuid::new_v4(),
        |c| c.connection.tenant = Uuid::new_v4(),
        |c| c.connection.id = Uuid::new_v4(),
        |c| c.identity = "root".into(),
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut trial = trial(IDLE);
        let challenge = trial.prepare();
        let good = trial.claims(&challenge);
        let mut claims = good.clone();
        change(&mut claims);
        let expected = if index == 5 {
            Refusal::Unavailable
        } else {
            Refusal::Grant
        };
        let answer = trial.open(&claims, Instant::now());
        assert!(
            matches!(&answer, Some(Body::TerminalOpened(m)) if m.refusal() == expected),
            "{index}: {answer:?}"
        );
        assert_eq!(trial.open(&good, Instant::now()), None, "spent");
        assert!(matches!(trial.engine.state, State::Idle));
    }
    let mut trial = trial(IDLE);
    let challenge = trial.prepare();
    let claims = trial.claims(&challenge);
    let answer = trial.open(&claims, Instant::now() + Duration::from_secs(31));
    assert!(matches!(answer, Some(Body::TerminalOpened(m)) if m.refusal() == Refusal::Expired));
}

#[test]
fn closing_ends_it_even_while_output_waits_for_the_browser() {
    let mut trial = trial(IDLE);
    trial.start();
    trial.send("flood");
    let mut received = 0;
    while received < WINDOW {
        if let Body::TerminalOutput(output) = trial.next() {
            received += output.data.len();
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(trial.engine.waiting.try_recv().is_err(), "past the window");
    let taken = Body::TerminalTaken(Taken {
        terminal: trial.name(),
        bytes: PIECE as u32,
    });
    trial.engine.receive(taken, Instant::now());
    assert!(matches!(trial.next(), Body::TerminalOutput(_)));
    let close = Body::TerminalClose(Close {
        terminal: trial.name(),
    });
    trial.engine.receive(close, Instant::now());
    assert_eq!(trial.end().ending(), Ending::Closed);
}

#[test]
fn an_unattended_terminal_closes_and_a_broken_connection_ends_it() {
    let mut idle = trial(Duration::from_millis(200));
    idle.start();
    assert_eq!(idle.end().ending(), Ending::Idle);

    let mut broken = trial(IDLE);
    broken.start();
    let finished = broken.finished.clone();
    drop(broken);
    let until = Instant::now() + TIME;
    while !finished.load(Ordering::Acquire) {
        assert!(Instant::now() < until, "the shell outlived its connection");
        std::thread::sleep(Duration::from_millis(5));
    }
}
