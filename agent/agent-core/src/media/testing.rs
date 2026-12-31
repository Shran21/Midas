//! A browser stand-in for media tests: offers to receive video and opens a data channel.

use std::{
    collections::VecDeque,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

use str0m::{
    Candidate, Event, Input, Output, Rtc, RtcConfig,
    change::{SdpAnswer, SdpPendingOffer},
    channel::ChannelId,
    format::Codec,
    media::{Direction, MediaKind},
    net::{Protocol, Receive},
};

use super::{
    adapt::Limits,
    codec::{Encoder, Kind, Profile},
    peer::{Answered, Peer, PeerEvent, answer, crypto, receive_within},
};

const DATAGRAM: usize = 2048;

/// The network between the agent and the browser, as a test sets it. Delay, jitter and loss
/// apply both ways; the bandwidth limit applies to the agent's packets, behind a bounded buffer,
/// like the uplink of a busy office line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impairment {
    /// One-way delay.
    pub delay: Duration,
    /// Each packet's delay varies by up to this much either way.
    pub jitter: Duration,
    /// Fraction of packets lost, 0..1.
    pub loss: f64,
    /// Bits per second the agent's packets may use; `None` for no limit.
    pub rate: Option<u64>,
    /// How much queueing the bottleneck holds before it drops.
    pub buffer: Duration,
}

impl Impairment {
    pub const NONE: Self = Self {
        delay: Duration::ZERO,
        jitter: Duration::ZERO,
        loss: 0.0,
        rate: None,
        buffer: Duration::from_millis(150),
    };
}

/// A packet on its way, released at its time.
struct Delayed {
    at: Instant,
    contents: Vec<u8>,
    peer: SocketAddr,
}

fn insert(queue: &mut VecDeque<Delayed>, packet: Delayed) {
    let index = queue.partition_point(|queued| queued.at <= packet.at);
    queue.insert(index, packet);
}

/// A browser stand-in: offers to receive video and opens a data channel, over loopback UDP.
pub struct Browser {
    pub rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    pub frames: Vec<Vec<u8>>,
    /// Sound packets with their time in samples.
    pub sounds: Vec<(u64, Vec<u8>)>,
    pub messages: Vec<Vec<u8>>,
    /// What arrived on the `transfer` channel.
    pub transfers: Vec<Vec<u8>>,
    channel: Option<ChannelId>,
    transfer: Option<ChannelId>,
    pub open: bool,
    buffer: Vec<u8>,
    impairment: Impairment,
    inbound: VecDeque<Delayed>,
    outbound: VecDeque<Delayed>,
    /// When the bottleneck has sent everything queued so far.
    busy_until: Instant,
    /// The latest time given to `rtc`, which must not go back.
    clock: Instant,
    random: u64,
    /// Packets the impairment dropped, by direction: from the agent, to the agent.
    pub dropped: (u64, u64),
}

impl Browser {
    /// A browser whose only candidate is a host address on `ip`.
    pub fn offer_on(ip: IpAddr) -> (Self, String, SdpPendingOffer) {
        crypto();
        let socket = UdpSocket::bind((ip, 0)).unwrap();
        socket.set_nonblocking(cfg!(windows)).unwrap();
        let local = socket.local_addr().unwrap();
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").unwrap())
            .unwrap();
        let mut change = rtc.sdp_api();
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        let channel = change.add_channel("control".into());
        let transfer = change.add_channel("transfer".into());
        let (offer, pending) = change.apply().unwrap();
        let browser = Self {
            rtc,
            socket,
            local,
            frames: Vec::new(),
            sounds: Vec::new(),
            messages: Vec::new(),
            transfers: Vec::new(),
            channel: Some(channel),
            transfer: Some(transfer),
            open: false,
            buffer: vec![0; DATAGRAM],
            impairment: Impairment::NONE,
            inbound: VecDeque::new(),
            outbound: VecDeque::new(),
            busy_until: Instant::now(),
            clock: Instant::now(),
            random: 0x9e37_79b9_7f4a_7c15,
            dropped: (0, 0),
        };
        (browser, offer.to_sdp_string(), pending)
    }

    /// Changes the network from now on; packets already on their way keep their timing.
    pub fn impair(&mut self, impairment: Impairment) {
        self.impairment = impairment;
    }

    /// A uniform value in 0..1 from a fixed seed, so a run repeats exactly.
    fn chance(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 11) as f64 / (1u64 << 53) as f64
    }

    fn delay(&mut self) -> Duration {
        let jitter = self.impairment.jitter.as_secs_f64() * (2.0 * self.chance() - 1.0);
        Duration::from_secs_f64((self.impairment.delay.as_secs_f64() + jitter).max(0.0))
    }

    /// Takes in a packet from the agent through the bottleneck and the delay.
    fn arrive(&mut self, contents: Vec<u8>, peer: SocketAddr) {
        let now = Instant::now();
        if self.impairment == Impairment::NONE {
            self.receive(contents, peer, now);
            return;
        }
        if self.chance() < self.impairment.loss {
            self.dropped.0 += 1;
            return;
        }
        let mut leaves = now;
        if let Some(rate) = self.impairment.rate {
            let start = self.busy_until.max(now);
            if start.saturating_duration_since(now) > self.impairment.buffer {
                self.dropped.0 += 1;
                return;
            }
            self.busy_until =
                start + Duration::from_secs_f64(contents.len() as f64 * 8.0 / rate as f64);
            leaves = self.busy_until;
        }
        // A single path keeps the order: jitter stretches the gaps, it does not reorder.
        let at = (leaves + self.delay()).max(self.inbound.back().map_or(now, |last| last.at));
        insert(&mut self.inbound, Delayed { at, contents, peer });
    }

    fn receive(&mut self, contents: Vec<u8>, source: SocketAddr, at: Instant) {
        let Ok(contents) = contents.as_slice().try_into() else {
            return;
        };
        self.clock = at;
        let input = Input::Receive(
            at,
            Receive {
                proto: Protocol::Udp,
                source,
                destination: self.local,
                contents,
            },
        );
        self.rtc.handle_input(input).unwrap();
    }

    /// Delivers and sends what is due now.
    fn release(&mut self) {
        let now = Instant::now();
        while self.inbound.front().is_some_and(|packet| packet.at <= now) {
            let packet = self.inbound.pop_front().expect("just seen");
            // The time the network delivered it, not when this loop got to it: the bandwidth
            // estimate is made of these gaps.
            self.receive(packet.contents, packet.peer, packet.at.max(self.clock));
        }
        while self.outbound.front().is_some_and(|packet| packet.at <= now) {
            let packet = self.outbound.pop_front().expect("just seen");
            let _ = self.socket.send_to(&packet.contents, packet.peer);
        }
    }

    fn next_release(&self) -> Option<Instant> {
        [self.inbound.front(), self.outbound.front()]
            .into_iter()
            .flatten()
            .map(|packet| packet.at)
            .min()
    }

    fn transmit(&mut self, contents: Vec<u8>, destination: SocketAddr) {
        if self.impairment == Impairment::NONE {
            let _ = self.socket.send_to(&contents, destination);
            return;
        }
        if self.chance() < self.impairment.loss {
            self.dropped.1 += 1;
            return;
        }
        let now = Instant::now();
        let at = (now + self.delay()).max(self.outbound.back().map_or(now, |last| last.at));
        insert(
            &mut self.outbound,
            Delayed {
                at,
                contents,
                peer: destination,
            },
        );
    }

    fn pump(&mut self) -> Instant {
        loop {
            match self.rtc.poll_output().unwrap() {
                Output::Timeout(at) => return at,
                Output::Transmit(t) => {
                    let contents = t.contents.to_vec();
                    self.transmit(contents, t.destination);
                }
                Output::Event(Event::MediaData(data))
                    if data.params.spec().codec == Codec::Opus =>
                {
                    self.sounds.push((data.time.numer(), data.data.to_vec()));
                }
                Output::Event(Event::MediaData(data)) => self.frames.push(data.data.to_vec()),
                Output::Event(Event::ChannelOpen(..)) => self.open = true,
                Output::Event(Event::ChannelData(data)) if Some(data.id) == self.transfer => {
                    self.transfers.push(data.data);
                }
                Output::Event(Event::ChannelData(data)) => self.messages.push(data.data),
                Output::Event(_) => {}
            }
        }
    }

    fn timeout(&mut self) {
        self.clock = Instant::now();
        self.rtc.handle_input(Input::Timeout(self.clock)).unwrap();
    }

    /// Handles every datagram that arrives within a few milliseconds, like a browser would.
    pub fn step(&mut self) {
        let until = Instant::now() + Duration::from_millis(5);
        loop {
            self.release();
            let mut wake = self.pump().min(until);
            if let Some(next) = self.next_release() {
                wake = wake.min(next);
            }
            let wait = wake.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                self.timeout();
                if Instant::now() >= until {
                    self.release();
                    self.pump();
                    return;
                }
                continue;
            }
            match receive_within(&self.socket, &mut self.buffer, wait) {
                Ok((length, source)) => {
                    let contents = self.buffer[..length].to_vec();
                    self.arrive(contents, source);
                }
                Err(_) => self.timeout(),
            }
        }
    }

    pub fn send_transfer(&mut self, message: &[u8]) -> bool {
        let Some(mut channel) = self.transfer.and_then(|id| self.rtc.channel(id)) else {
            return false;
        };
        channel.write(false, message).unwrap_or(false)
    }

    pub fn send(&mut self, message: &[u8]) -> bool {
        let Some(mut channel) = self.channel.and_then(|id| self.rtc.channel(id)) else {
            return false;
        };
        channel.write(false, message).unwrap_or(false)
    }
}

pub fn software() -> Vec<Encoder> {
    vec![Encoder {
        name: "software".into(),
        kind: Kind::Software,
        profiles: vec![Profile::ConstrainedBaseline, Profile::Baseline],
        limits: Limits::SOFTWARE,
    }]
}

/// A minimal Annex B keyframe: SPS, PPS and an IDR slice with filler payload.
pub fn keyframe(seed: u8) -> Vec<u8> {
    let mut frame = vec![0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0x8c, 0x8d, 0x40];
    frame.extend([0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
    frame.extend([0, 0, 0, 1, 0x65, 0x88, 0x84]);
    frame.extend((0..3000u32).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) | 1));
    frame
}

pub fn connect(encoders: Vec<Encoder>) -> (Browser, Peer, Vec<PeerEvent>) {
    let localhost = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let socket = UdpSocket::bind((localhost, 0)).unwrap();
    connect_with(encoders, localhost, socket, &[localhost], None)
}

/// Connects a browser on `browser` to an agent answering on `socket` with `hosts` and `relay`.
pub fn connect_with(
    encoders: Vec<Encoder>,
    browser: IpAddr,
    socket: UdpSocket,
    hosts: &[IpAddr],
    relay: Option<super::turn::Allocation>,
) -> (Browser, Peer, Vec<PeerEvent>) {
    let (mut browser, offer, pending) = Browser::offer_on(browser);
    let Answered { answer, mut peer } =
        answer(&offer, socket, hosts, relay, encoders, Instant::now()).unwrap();
    browser
        .rtc
        .sdp_api()
        .accept_answer(pending, SdpAnswer::from_sdp_string(&answer).unwrap())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while !(events.contains(&PeerEvent::Connected) && browser.open && peer.choice().is_some()
        || events.contains(&PeerEvent::NoCodec))
    {
        assert!(Instant::now() < deadline, "no connection: {events:?}");
        browser.step();
        peer.drive(Instant::now() + Duration::from_millis(5))
            .unwrap();
        while let Some(event) = peer.next_event() {
            events.push(event);
        }
    }
    (browser, peer, events)
}
