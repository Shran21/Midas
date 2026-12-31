//! The transport side of one support session: it joins the browser connection, the adaptive
//! controller and the frames the capture worker sends. Browser messages are untrusted; only the
//! strictly parsed commands below pass, and input goes on to the worker for the lease check there.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::json;

pub use super::link::Input;
use super::transfer::{self, Ledger, Message, Report};
use super::{
    adapt::{Controller, Limits, Profile, Settings, frame_size},
    link::{
        Assembler, Command, Desktop, Encoded, EncoderReport, LinkError, Monitors, is_monitors,
        is_sound, monitor_name_valid, read_desktop, read_encoder, read_monitors, read_recording,
        read_sas_result, read_sound, read_transfer_reply,
    },
    peer::{Peer, PeerError, PeerEvent},
};
use midas_remote_auth::Transfer as Rights;

const ADAPT_EVERY: Duration = Duration::from_millis(500);
const STATS_EVERY: Duration = Duration::from_secs(1);
/// Input events queued for the worker; more than this means the worker is stuck.
const INPUT_QUEUE: usize = 256;
/// Input never waits longer than this for the browser to see a new desktop.
const ROUND_TRIP_LIMIT: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Control {
    Keyframe,
    Profile {
        profile: String,
    },
    /// Ctrl+Alt+Del: the transport side decides whether it may be sent.
    Sas,
    /// Shows one monitor, or all of them without an `id`.
    Monitor {
        id: Option<String>,
    },
    /// Turns the sound on or off; off until the technician asks.
    Sound {
        on: bool,
    },
}

/// Browser messages above this size are dropped unread.
const MESSAGE_LIMIT: usize = 4096;
/// Commands waiting for the worker; transfer messages beyond this are dropped, which breaks
/// off a transfer from a browser that ignores its window.
const COMMAND_QUEUE: usize = 1024;

/// Whether browser input may pass. After a switch to or from the secure desktop, what is still on
/// its way was meant for the old one, so an Enter typed into a document never answers a UAC prompt.
#[derive(Clone, Copy, Debug)]
enum Gate {
    Open,
    /// The browser has not been sent a picture of the new desktop yet.
    Unseen,
    /// It was sent one; input sent after seeing it arrives a round trip later.
    Until(Instant),
}

pub struct Transport {
    peer: Peer,
    controller: Controller,
    limits: Limits,
    source: (u32, u32),
    assembler: Assembler,
    commands: VecDeque<Command>,
    inputs: VecDeque<Input>,
    gate: Gate,
    sent: Option<Settings>,
    last_adapt: Instant,
    last_stats: Instant,
    frame: Option<(u16, u16)>,
    bytes: u64,
    frames: u32,
    stopped: bool,
    desktop: Desktop,
    /// What the grant allows besides picture and input.
    transfer: Rights,
    ledger: Ledger,
    /// The technician listens; without that no sound leaves, whatever the worker sends.
    listening: bool,
    /// Whether the session is being recorded now, once anything is known about it.
    recording: Option<bool>,
    /// The encoder the current source reports, which also sets the limits.
    encoder: Option<EncoderReport>,
    /// The last reported monitors, until the browser has them.
    monitors: Option<Monitors>,
    last_probe: Instant,
}

impl Transport {
    /// `source` is the captured desktop size; the worker scales it as the settings say.
    pub fn new(peer: Peer, profile: Profile, source: (u32, u32), now: Instant) -> Self {
        let limits = peer.limits().unwrap_or(Limits::SOFTWARE);
        let controller = Controller::new(profile, limits, now);
        let mut transport = Self {
            peer,
            controller,
            limits,
            source,
            assembler: Assembler::default(),
            commands: VecDeque::new(),
            inputs: VecDeque::new(),
            gate: Gate::Open,
            sent: None,
            last_adapt: now,
            last_stats: now,
            frame: None,
            bytes: 0,
            frames: 0,
            stopped: false,
            desktop: Desktop::User,
            transfer: Rights::NONE,
            ledger: Ledger::default(),
            listening: false,
            recording: None,
            encoder: None,
            monitors: None,
            last_probe: now,
        };
        transport.settings();
        transport
    }

    /// Uses the limits of the encoder the browser negotiation chose.
    pub fn set_limits(&mut self, limits: Limits, now: Instant) {
        self.limits = limits;
        let profile = self.controller.profile();
        self.controller = Controller::new(profile, limits, now);
        self.settings();
    }

    fn settings(&mut self) {
        let current = self.controller.current();
        if self.sent != Some(current) {
            self.sent = Some(current);
            self.commands.push_back(Command::Settings(current));
        }
    }

    /// The frame size the current settings produce for the captured desktop.
    pub fn frame_size(&self) -> (u32, u32) {
        frame_size(self.source, self.controller.current().scale, self.limits)
    }

    pub fn next_command(&mut self) -> Option<Command> {
        self.commands.pop_front()
    }

    pub fn next_input(&mut self) -> Option<Input> {
        self.inputs.pop_front()
    }

    /// Clipboard and file transfer as the grant allows; nothing without it.
    pub fn allow_transfer(&mut self, rights: Rights) {
        self.transfer = rights;
    }

    /// The next finished transfer for the audit.
    pub fn next_report(&mut self) -> Option<Report> {
        self.ledger.take()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Ends the session: the worker stops capturing and the browser connection closes.
    pub fn stop(&mut self) {
        if !self.stopped {
            self.stopped = true;
            self.commands.push_back(Command::Stop);
            self.peer.close();
            self.ledger.close();
        }
    }

    /// The desktop the privileged component last reported.
    pub fn desktop(&self) -> Desktop {
        self.desktop
    }

    /// Frames come from the privileged component only while the secure desktop is shown. On a
    /// change of source the unfinished frame of the old one is dropped and a keyframe requested.
    fn set_desktop(&mut self, desktop: Desktop) {
        let switched = (self.desktop == Desktop::Secure) != (desktop == Desktop::Secure);
        self.desktop = desktop;
        if switched {
            self.assembler = Assembler::default();
            self.inputs.clear();
            self.gate = Gate::Unseen;
            // Marks where the old desktop's input ends for whoever routes the commands.
            self.commands.push_back(Command::Release);
            self.commands.push_back(Command::Keyframe);
        }
    }

    /// A message from the capture worker or a desktop report from the privileged component; a
    /// malformed one ends the session. The companion passes only the current source's frames.
    pub fn worker_message(&mut self, message: &[u8]) -> Result<(), LinkError> {
        if self.stopped {
            return Ok(());
        }
        if let Some(sent) = read_sas_result(message) {
            let answer = json!({
                "type": "sas",
                "result": if sent { "sent" } else { "unavailable" },
            });
            let _ = self.peer.send_data(answer.to_string().as_bytes());
            return Ok(());
        }
        if let Some(on) = read_recording(message) {
            self.recording = Some(on);
            return Ok(());
        }
        if let Some(desktop) = read_desktop(message) {
            self.set_desktop(desktop);
            return Ok(());
        }
        if is_monitors(message) {
            let Some(monitors) = read_monitors(message) else {
                self.stop();
                return Err(LinkError::Invalid);
            };
            self.monitors = Some(monitors);
            self.announce_monitors();
            return Ok(());
        }
        if let Some(report) = read_encoder(message) {
            // A hardware encoder keeps up with more pixels and frames; the limits follow it.
            if self
                .encoder
                .as_ref()
                .is_none_or(|known| known.hardware != report.hardware)
            {
                let limits = if report.hardware {
                    Limits::HARDWARE
                } else {
                    Limits::SOFTWARE
                };
                self.set_limits(limits, Instant::now());
            }
            self.encoder = Some(report);
            return Ok(());
        }
        if let Some(reply) = read_transfer_reply(message) {
            let Some(reply) = transfer::read_reply(reply, self.transfer) else {
                self.stop();
                return Err(LinkError::Invalid);
            };
            if let Message::Control(control) = &reply {
                self.ledger.reply(control);
            }
            let binary = matches!(reply, Message::Data(_));
            let _ = self
                .peer
                .send_transfer(&transfer::reply_message(&reply), binary);
            return Ok(());
        }
        if is_sound(message) {
            let Some(packet) = read_sound(message) else {
                self.stop();
                return Err(LinkError::Invalid);
            };
            if self.listening && self.transfer.audio {
                let _ = self.peer.send_sound(packet, Instant::now());
            }
            return Ok(());
        }
        let frame = match self.assembler.push(message) {
            Ok(frame) => frame,
            Err(error) => {
                self.stop();
                return Err(error);
            }
        };
        if let Some(Encoded {
            data,
            width,
            height,
            ..
        }) = frame
            && self.peer.send_frame(&data, Instant::now()).unwrap_or(false)
        {
            if matches!(self.gate, Gate::Unseen) {
                let round_trip = self.controller.network().rtt.unwrap_or_default();
                self.gate = Gate::Until(Instant::now() + round_trip.min(ROUND_TRIP_LIMIT));
            }
            self.frame = Some((width, height));
            self.bytes += data.len() as u64;
            self.frames += 1;
        }
        Ok(())
    }

    /// The worker reports its monitors when capture starts, maybe before the browser listens;
    /// the report then waits for the next statistics.
    fn announce_monitors(&mut self) {
        let Some(monitors) = &self.monitors else {
            return;
        };
        let message = json!({
            "type": "monitors",
            "selected": monitors.selected,
            "list": monitors.list,
        });
        if self
            .peer
            .send_data(message.to_string().as_bytes())
            .unwrap_or(false)
        {
            self.monitors = None;
        }
    }

    fn transfer_message(&mut self, data: &[u8]) {
        let Some(request) = transfer::read_request(data, self.transfer) else {
            return;
        };
        if self.commands.len() >= COMMAND_QUEUE {
            return;
        }
        if let Message::Control(control) = &request {
            self.ledger.request(control);
        }
        self.commands
            .push_back(Command::Transfer(transfer::request_message(&request)));
    }

    fn input_allowed(&mut self, now: Instant) -> bool {
        match self.gate {
            Gate::Unseen => return false,
            Gate::Until(at) if now < at => return false,
            Gate::Until(_) => self.gate = Gate::Open,
            Gate::Open => {}
        }
        true
    }

    fn browser_message(&mut self, data: &[u8], now: Instant) {
        if data.len() > MESSAGE_LIMIT {
            return;
        }
        if let Ok(input) = serde_json::from_slice::<Input>(data) {
            if input.valid() && self.input_allowed(now) && self.inputs.len() < INPUT_QUEUE {
                self.inputs.push_back(input);
            }
            return;
        }
        match serde_json::from_slice::<Control>(data) {
            Ok(Control::Keyframe) => self.commands.push_back(Command::Keyframe),
            Ok(Control::Sas) => self.commands.push_back(Command::Sas),
            Ok(Control::Monitor { id }) => {
                if id.as_deref().is_none_or(monitor_name_valid) {
                    self.commands.push_back(Command::Monitor(id));
                }
            }
            Ok(Control::Sound { on }) => {
                if self.transfer.audio && self.listening != on {
                    self.listening = on;
                    self.commands.push_back(Command::Listen(on));
                }
            }
            Ok(Control::Profile { profile }) => {
                let profile = match profile.as_str() {
                    "text" => Profile::Text,
                    "motion" => Profile::Motion,
                    _ => return,
                };
                if self.controller.set_profile(profile, now).is_some() {
                    self.settings();
                }
            }
            Err(_) => {}
        }
    }

    fn report(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_stats).as_secs_f64();
        self.last_stats = now;
        let current = self.controller.current();
        let network = self.controller.network();
        let (width, height) = self.frame.unwrap_or((0, 0));
        let stats = json!({
            "type": "stats",
            "auto": true,
            "profile": match self.controller.profile() {
                Profile::Text => "text",
                Profile::Motion => "motion",
            },
            "width": width,
            "height": height,
            "target_bitrate": current.bitrate,
            "estimate_bitrate": self.controller.estimate(),
            "target_fps": current.fps,
            "sent_bitrate": (self.bytes as f64 * 8.0 / elapsed.max(0.001)).round(),
            "sent_fps": (f64::from(self.frames) / elapsed.max(0.001) * 10.0).round() / 10.0,
            "rtt_ms": network.rtt.map(|rtt| rtt.as_millis().min(60_000) as u64),
            "loss": network.loss.map(|loss| (loss * 1000.0).round() / 1000.0),
            "jitter_ms": network.jitter.map(|jitter| jitter.as_millis().min(60_000) as u64),
            "network": if network.degraded { "degraded" } else { "good" },
            "path": match self.peer.take_path() {
                Some(super::peer::Path::Relay) => Some("relay"),
                Some(super::peer::Path::Direct) => Some("direct"),
                None => None,
            },
            "desktop": match self.desktop {
                Desktop::User => "user",
                Desktop::Elevated => "elevated",
                Desktop::Secure => "secure",
            },
            "recording": self.recording,
            "encoder": self.encoder.as_ref().map(|encoder| json!({
                "name": encoder.name,
                "hardware": encoder.hardware,
                "vendor": encoder.vendor,
                "latency_ms": encoder.latency_ms,
            })),
        });
        self.bytes = 0;
        self.frames = 0;
        let _ = self.peer.send_data(stats.to_string().as_bytes());
        self.announce_monitors();
    }

    /// Runs the browser connection until `deadline`; adapts and reports on schedule.
    pub fn drive(&mut self, deadline: Instant) -> Result<(), PeerError> {
        if self.stopped {
            return Err(PeerError::Closed);
        }
        let result = self.peer.drive(deadline);
        let now = Instant::now();
        while let Some(event) = self.peer.next_event() {
            match event {
                PeerEvent::Connected => {
                    let reported = self
                        .encoder
                        .as_ref()
                        .filter(|encoder| encoder.hardware)
                        .map(|_| Limits::HARDWARE);
                    if let Some(limits) = reported.or_else(|| self.peer.limits()) {
                        self.set_limits(limits, now);
                    }
                    self.commands.push_back(Command::Keyframe);
                }
                PeerEvent::Keyframe => self.commands.push_back(Command::Keyframe),
                PeerEvent::Data(data) => self.browser_message(&data, now),
                PeerEvent::Transfer(data) => self.transfer_message(&data),
                PeerEvent::NoCodec | PeerEvent::Closed => self.stop(),
            }
        }
        if now.saturating_duration_since(self.last_adapt) >= ADAPT_EVERY {
            self.last_adapt = now;
            let mut sample = self.peer.take_sample();
            sample.queued_frames = 0;
            if self.controller.update(now, sample).is_some() {
                self.settings();
            }
            if self
                .controller
                .probe_every(now)
                .is_some_and(|every| now.saturating_duration_since(self.last_probe) >= every)
            {
                self.last_probe = now;
                self.peer.probe();
                self.controller.probed(now);
            }
        }
        if now.saturating_duration_since(self.last_stats) >= STATS_EVERY {
            self.report(now);
        }
        if result.is_err() {
            self.stop();
        }
        result
    }

    /// The worker could not keep up: the next adaptation lowers the frame rate first.
    pub fn backlog(&mut self, queued: usize, now: Instant) {
        let sample = super::adapt::Sample {
            queued_frames: queued,
            ..self.peer.take_sample()
        };
        if self.controller.update(now, sample).is_some() {
            self.settings();
        }
    }
}

#[cfg(test)]
mod profiles;
#[cfg(test)]
mod tests;
