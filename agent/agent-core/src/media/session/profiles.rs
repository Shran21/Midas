//! Repeatable network profiles on the real transport: a CBR stand-in encoder sends what the
//! settings ask for, the browser stand-in's network is limited, lossy or slow by turns, and the
//! adaptation is measured. The profiles run in real time, up to a minute, so they are ignored by
//! default; CI runs them on purpose
//! (`cargo test -p midas-agent-core --features webrtc --lib -- --ignored network_profile`).

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::*;
use crate::media::{
    link::{Encoded, frame_messages},
    testing::{Browser, Impairment, connect, keyframe, software},
};

/// The browser on its own thread, like on another machine: neither side's timing waits for the
/// other's. It ends when the run drops its sender.
struct Remote {
    impair: mpsc::Sender<Impairment>,
    received: mpsc::Receiver<Received>,
    dropped: (u64, u64),
}

struct Received {
    frames: u64,
    messages: Vec<Vec<u8>>,
    dropped: (u64, u64),
}

impl Remote {
    fn start(mut browser: Browser) -> Self {
        let (impair, impairments) = mpsc::channel();
        let (sender, received) = mpsc::channel();
        thread::spawn(move || {
            loop {
                match impairments.try_recv() {
                    Ok(impairment) => browser.impair(impairment),
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
                browser.step();
                let update = Received {
                    frames: std::mem::take(&mut browser.frames).len() as u64,
                    messages: std::mem::take(&mut browser.messages),
                    dropped: browser.dropped,
                };
                if sender.send(update).is_err() {
                    return;
                }
            }
        });
        Self {
            impair,
            received,
            dropped: (0, 0),
        }
    }

    fn impair(&self, impairment: Impairment) {
        self.impair.send(impairment).unwrap();
    }
}

/// The controller's state, once a second.
#[derive(Clone, Debug)]
struct Report {
    at: Duration,
    target: u64,
    sent: u64,
    rtt: Option<u64>,
    degraded: bool,
    estimate: Option<u64>,
    jitter: Option<u64>,
    loss: Option<f64>,
}

struct Run {
    transport: Transport,
    browser: Remote,
    started: Instant,
    settings: Option<Settings>,
    next_frame: Instant,
    sequence: u32,
    keyframe: bool,
    reports: Vec<Report>,
    sampled: Duration,
    bytes: u64,
    /// When the browser last got statistics, and the longest time without any.
    heard: Duration,
    quiet: Duration,
    /// Frames sent and received, to see that nothing piles up.
    frames: (u64, u64),
}

impl Run {
    fn new() -> Self {
        let (browser, peer, _) = connect(software());
        let transport = Transport::new(peer, Profile::Motion, (1920, 1080), Instant::now());
        Self {
            transport,
            browser: Remote::start(browser),
            started: Instant::now(),
            settings: None,
            next_frame: Instant::now(),
            sequence: 0,
            keyframe: true,
            reports: Vec::new(),
            sampled: Duration::ZERO,
            bytes: 0,
            heard: Duration::ZERO,
            quiet: Duration::ZERO,
            frames: (0, 0),
        }
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// One frame of the size a constant-bitrate encoder makes at the current settings.
    fn frame(&mut self) {
        let Some(settings) = self.settings else {
            return;
        };
        let fps = settings.fps.max(1);
        let size = (settings.bitrate / 8 / u64::from(fps)).clamp(400, 60_000) as usize;
        let mut data = if self.keyframe {
            keyframe(self.sequence as u8)
        } else {
            vec![0, 0, 0, 1, 0x41, 0x9a]
        };
        data.resize(size.max(data.len()), 0x55);
        self.bytes += data.len() as u64;
        let (width, height) = self.transport.frame_size();
        let encoded = Encoded {
            sequence: self.sequence,
            captured: self.elapsed().as_micros() as u64,
            width: width as u16,
            height: height as u16,
            keyframe: std::mem::take(&mut self.keyframe),
            data,
        };
        for message in frame_messages(&encoded).unwrap() {
            self.transport.worker_message(&message).unwrap();
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.frames.0 += 1;
        self.next_frame += Duration::from_secs(1) / fps;
        // A late encoder does not catch up with a burst.
        self.next_frame = self.next_frame.max(Instant::now());
    }

    /// Runs the network as it is for `length`.
    fn run(&mut self, length: Duration) {
        let until = Instant::now() + length;
        while Instant::now() < until {
            if Instant::now() >= self.next_frame {
                self.frame();
            }
            self.transport
                .drive(Instant::now() + Duration::from_millis(2))
                .unwrap();
            while let Some(command) = self.transport.next_command() {
                match command {
                    Command::Settings(settings) => self.settings = Some(settings),
                    Command::Keyframe => self.keyframe = true,
                    _ => {}
                }
            }
            while self.transport.next_input().is_some() {}
            let mut messages = Vec::new();
            while let Ok(update) = self.browser.received.try_recv() {
                self.frames.1 += update.frames;
                self.browser.dropped = update.dropped;
                messages.extend(update.messages);
            }
            let now = self.elapsed();
            for message in messages {
                if serde_json::from_slice::<Value>(&message).is_ok_and(|m| m["type"] == "stats") {
                    self.quiet = self.quiet.max(now - self.heard);
                    self.heard = now;
                }
            }
            self.sample(now);
        }
    }

    /// Reads the controller itself: on a congested link the statistics the browser gets can
    /// arrive seconds late, and the profiles measure when the adaptation reacted.
    fn sample(&mut self, now: Duration) {
        let since = now - self.sampled;
        if since < Duration::from_secs(1) {
            return;
        }
        let network = self.transport.controller.network();
        let millis = |time: Duration| time.as_millis() as u64;
        self.reports.push(Report {
            at: now,
            target: self.transport.controller.current().bitrate,
            sent: (self.bytes as f64 * 8.0 / since.as_secs_f64()) as u64,
            rtt: network.rtt.map(millis),
            degraded: network.degraded,
            estimate: self.transport.controller.estimate(),
            jitter: network.jitter.map(millis),
            loss: network.loss.map(|loss| (loss * 1000.0).round() / 1000.0),
        });
        self.sampled = now;
        self.bytes = 0;
    }

    fn since(&self, from: Duration) -> impl Iterator<Item = &Report> {
        self.reports.iter().filter(move |report| report.at >= from)
    }

    /// Seconds from `from` until `check` first holds.
    fn reached(&self, from: Duration, check: impl Fn(&Report) -> bool) -> Option<f64> {
        self.since(from)
            .find(|report| check(report))
            .map(|report| (report.at - from).as_secs_f64())
    }

    /// How often the target turns from rising to falling or back between `from` and `to`.
    fn turns(&self, from: Duration, to: Duration) -> usize {
        let targets: Vec<u64> = self
            .since(from)
            .filter(|report| report.at < to)
            .map(|report| report.target)
            .collect();
        let steps: Vec<i8> = targets
            .windows(2)
            .filter_map(|pair| match pair[1].cmp(&pair[0]) {
                std::cmp::Ordering::Greater => Some(1),
                std::cmp::Ordering::Less => Some(-1),
                std::cmp::Ordering::Equal => None,
            })
            .collect();
        steps.windows(2).filter(|pair| pair[0] != pair[1]).count()
    }
}

/// These run in real time, also on shared and busy machines, where one slow moment can spoil a
/// run. Only a profile that fails twice in a row has failed.
fn fairly(profile: fn()) {
    if std::panic::catch_unwind(profile).is_err() {
        println!("the profile failed once and is tried again");
        profile();
    }
}

/// Below the starting rate, so the limit always bites.
const LIMIT: u64 = 600_000;

fn office() -> Impairment {
    Impairment {
        delay: Duration::from_millis(10),
        ..Impairment::NONE
    }
}

/// Prints the measurements, then checks that frames did not pile up: nearly all sent ones reach
/// the browser.
fn finish(run: &Run, summary: &str) {
    let (sent, received) = run.frames;
    println!(
        "{summary}; frames sent {sent}, received {received}; packets dropped {:?}; browser \
         without statistics for at most {:.1} s",
        run.browser.dropped,
        run.quiet.as_secs_f64()
    );
    for report in &run.reports {
        println!(
            "  {:>5.1} s target {:>7} sent {:>7} estimate {:?} rtt {:?} jitter {:?} loss {:?}{}",
            report.at.as_secs_f64(),
            report.target,
            report.sent,
            report.estimate,
            report.rtt,
            report.jitter,
            report.loss,
            if report.degraded { " DEGRADED" } else { "" }
        );
    }
    assert!(received * 100 >= sent * 85, "{received} of {sent} frames");
}

#[test]
#[ignore = "real-time network profile; run with --ignored"]
fn network_profile_bandwidth() {
    fairly(bandwidth);
}

fn bandwidth() {
    let mut run = Run::new();
    run.browser.impair(office());
    run.run(Duration::from_secs(8));
    let before = run.reports.iter().map(|r| r.target).max().unwrap();

    // A bandwidth limit: the target goes below it soon and stays calm.
    let limited = run.elapsed();
    run.browser.impair(Impairment {
        rate: Some(LIMIT),
        ..office()
    });
    run.run(Duration::from_secs(14));
    let down = run.reached(limited, |r| r.target <= LIMIT * 115 / 100);
    let steady = run.elapsed() - Duration::from_secs(5);
    let steady_max = run.since(steady).map(|r| r.target).max().unwrap();
    let turns = run.turns(steady, run.elapsed());

    // The limit goes away: the quality comes back.
    let released = run.elapsed();
    run.browser.impair(office());
    run.run(Duration::from_secs(30));
    let up = run.reached(released, |r| r.target >= LIMIT * 2);
    finish(
        &run,
        &format!(
            "bandwidth: before {before} b/s; {LIMIT} b/s limit: down in {down:?} s, steady max \
             {steady_max} b/s, {turns} turns; released: twice the limit in {up:?} s"
        ),
    );
    assert!(before >= LIMIT * 14 / 10, "started at {before} b/s");
    assert!(down.is_some_and(|s| s <= 10.0), "down in {down:?} s");
    assert!(steady_max <= LIMIT * 115 / 100, "steady {steady_max} b/s");
    assert!(turns <= 2, "{turns} turns while limited");
    assert!(up.is_some(), "no recovery within 30 s");
}

#[test]
#[ignore = "real-time network profile; run with --ignored"]
fn network_profile_loss() {
    fairly(loss);
}

fn loss() {
    let mut run = Run::new();
    run.browser.impair(office());
    run.run(Duration::from_secs(8));
    // Retransmission hides a few percent: heavy loss shows as a degraded network.
    let lossy = run.elapsed();
    run.browser.impair(Impairment {
        loss: 0.2,
        ..office()
    });
    run.run(Duration::from_secs(12));
    let degraded = run.reached(lossy, |r| r.degraded);
    let clean = run.elapsed();
    run.browser.impair(office());
    run.run(Duration::from_secs(12));
    let good = run
        .since(clean)
        .filter(|r| r.degraded)
        .last()
        .map_or(0.0, |r| (r.at - clean).as_secs_f64());
    finish(
        &run,
        &format!("20% loss: degraded in {degraded:?} s, last degraded {good} s after it ended"),
    );
    assert!(degraded.is_some(), "heavy loss never showed");
    assert!(good <= 9.0, "still degraded {good} s after the loss");
}

#[test]
#[ignore = "real-time network profile; run with --ignored"]
fn network_profile_delay() {
    fairly(delay);
}

fn delay() {
    let mut run = Run::new();
    run.browser.impair(office());
    run.run(Duration::from_secs(8));
    // A path change to 150 ms each way, like a far relay: the round trip follows it.
    let slow = run.elapsed();
    run.browser.impair(Impairment {
        delay: Duration::from_millis(150),
        jitter: Duration::from_millis(20),
        ..Impairment::NONE
    });
    run.run(Duration::from_secs(30));
    let rtts: Vec<u64> = run
        .since(slow + Duration::from_secs(6))
        .filter_map(|r| r.rtt)
        .collect();
    let settled = run
        .since(slow)
        .filter(|r| r.degraded)
        .last()
        .map_or(0.0, |r| (r.at - slow).as_secs_f64());
    let lowest = run.since(slow).map(|r| r.target).min().unwrap();
    let end = run.reports.last().unwrap().target;
    finish(
        &run,
        &format!(
            "150 ms path: rtt {:?}..{:?} ms, last degraded after {settled} s, lowest {lowest} \
             b/s, at the end {end} b/s",
            rtts.iter().min(),
            rtts.iter().max()
        ),
    );
    assert!(
        !rtts.is_empty() && rtts.iter().all(|rtt| (240..=500).contains(rtt)),
        "rtt {rtts:?}"
    );
    // A steady delay is the new path's own, not congestion: it stops cutting the quality.
    assert!(settled <= 16.0, "degraded for {settled} s");
    assert!(end > lowest, "no recovery on the slower path");
}
