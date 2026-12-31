//! The agent side of the WebRTC connection. It answers the browser's offer, sends H.264 frames
//! over the negotiated payload type, carries data-channel messages both ways, and turns transport
//! statistics into samples for the adaptive controller. Media is DTLS-SRTP protected by str0m.

use std::{
    collections::VecDeque,
    io,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::Once,
    time::{Duration, Instant},
};

use str0m::{
    Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig,
    bwe::{Bitrate, BweKind},
    change::SdpOffer,
    channel::ChannelId,
    format::Codec,
    media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt},
    net::{Protocol, Receive},
};

use super::{
    adapt::Sample,
    codec::{self, Choice, Encoder, Offer},
    turn::{Allocation, Received},
};

/// Datagrams larger than this are not WebRTC traffic.
const DATAGRAM: usize = 2048;
const STATS_INTERVAL: Duration = Duration::from_millis(500);
/// Samples of one 20 ms Opus packet, and how far the count may be from the clock before the
/// sound counts as interrupted: nothing arrives while the device plays nothing.
const PACKET: u64 = 960;
const GAP: u64 = 3 * PACKET;

#[derive(Debug)]
pub enum PeerError {
    /// The offer is not valid SDP, or offers nothing this agent can answer.
    Offer,
    /// The offer has no video the agent may send.
    NoVideo,
    Socket(io::Error),
    Closed,
}

impl From<io::Error> for PeerError {
    fn from(error: io::Error) -> Self {
        Self::Socket(error)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PeerEvent {
    Connected,
    /// The browser lost a frame and needs a keyframe to recover.
    Keyframe,
    /// A data-channel message from the browser; untrusted input.
    Data(Vec<u8>),
    /// A message on the browser's `transfer` channel; untrusted input.
    Transfer(Vec<u8>),
    /// No usable H.264 format was negotiated; nothing can be sent.
    NoCodec,
    Closed,
}

pub(crate) fn crypto() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| str0m::crypto::from_feature_flags().install_process_default());
}

pub struct Answered {
    /// The SDP answer for the browser.
    pub answer: String,
    pub peer: Peer,
}

pub struct Peer {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    encoders: Vec<Encoder>,
    video: Option<(Mid, Pt)>,
    audio: Option<(Mid, Pt)>,
    /// The time of the next sound packet, in samples since the start.
    next_sound: u64,
    choice: Option<Choice>,
    channel: Option<ChannelId>,
    /// Clipboard and files, apart from input so bulk data never holds it up.
    transfer: Option<ChannelId>,
    sample: Sample,
    /// The last estimate str0m reported; it reports only changes.
    estimate: Option<u64>,
    /// The desired rate is lowered for a probe and still has to go back up.
    probing: bool,
    started: Instant,
    events: VecDeque<PeerEvent>,
    buffer: Vec<u8>,
    closed: bool,
    /// A relayed address on the TURN relay, for when no direct path works.
    relay: Option<Allocation>,
    /// Packets sent through the relay and directly since the last path report.
    sent_relayed: u32,
    sent_direct: u32,
}

/// Which path the connection's packets take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Direct,
    Relay,
}

/// Waits up to `wait` for a datagram. A Windows socket timeout rounds up to the 15.6 ms system
/// tick, far too coarse for pacing packets and bandwidth probes a few milliseconds apart; a
/// short sleep is precise there, so the non-blocking socket is polled between such sleeps.
#[cfg(windows)]
pub(super) fn receive_within(
    socket: &UdpSocket,
    buffer: &mut [u8],
    wait: Duration,
) -> io::Result<(usize, SocketAddr)> {
    const SLICE: Duration = Duration::from_millis(1);
    let until = Instant::now() + wait;
    loop {
        let result = socket.recv_from(buffer);
        let left = until.saturating_duration_since(Instant::now());
        match &result {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && !left.is_zero() => {
                std::thread::sleep(left.min(SLICE));
            }
            _ => return result,
        }
    }
}

/// Waits up to `wait` for a datagram.
#[cfg(not(windows))]
pub(super) fn receive_within(
    socket: &UdpSocket,
    buffer: &mut [u8],
    wait: Duration,
) -> io::Result<(usize, SocketAddr)> {
    socket.set_read_timeout(Some(wait))?;
    socket.recv_from(buffer)
}

/// Browsers align sound with the picture only when both belong to one stream; each media line
/// comes with a stream name of its own here.
fn one_stream(sdp: String) -> String {
    let names: Vec<String> = sdp
        .lines()
        .filter_map(|line| line.strip_prefix("a=msid:")?.split(' ').next())
        .map(str::to_owned)
        .collect();
    let Some((first, others)) = names.split_first() else {
        return sdp;
    };
    others
        .iter()
        .filter(|name| name.len() > 8)
        .fold(sdp, |sdp, name| sdp.replace(name.as_str(), first))
}

/// Answers `offer` on `socket`, advertising one host candidate per address in `hosts`, and with
/// `relay` (allocated on the same socket) also the relayed and server-reflexive addresses.
pub fn answer(
    offer: &str,
    socket: UdpSocket,
    hosts: &[IpAddr],
    relay: Option<Allocation>,
    encoders: Vec<Encoder>,
    now: Instant,
) -> Result<Answered, PeerError> {
    crypto();
    // str0m reports media lines only once the connection is up, so check the offer itself.
    if !offer.lines().any(|line| line.starts_with("m=video ")) {
        return Err(if SdpOffer::from_sdp_string(offer).is_ok() {
            PeerError::NoVideo
        } else {
            PeerError::Offer
        });
    }
    let offer = SdpOffer::from_sdp_string(offer).map_err(|_| PeerError::Offer)?;
    let port = socket.local_addr()?.port();
    let local = socket.local_addr()?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .enable_bwe(Some(Bitrate::kbps(1_000)))
        .set_stats_interval(Some(STATS_INTERVAL))
        .build(now);
    for host in hosts {
        let candidate =
            Candidate::host(SocketAddr::new(*host, port), "udp").map_err(|_| PeerError::Offer)?;
        rtc.add_local_candidate(candidate).ok_or(PeerError::Offer)?;
    }
    if let Some(relay) = &relay {
        let relayed =
            Candidate::relayed(relay.relayed, local, "udp").map_err(|_| PeerError::Offer)?;
        rtc.add_local_candidate(relayed).ok_or(PeerError::Offer)?;
        if let Some(mapped) = relay.mapped.filter(|mapped| *mapped != local)
            && let Ok(reflexive) = Candidate::server_reflexive(mapped, local, "udp")
        {
            rtc.add_local_candidate(reflexive);
        }
    }
    let answer = rtc
        .sdp_api()
        .accept_offer(offer)
        .map_err(|_| PeerError::Offer)?;
    socket.set_nonblocking(cfg!(windows))?;
    let mut peer = Peer {
        rtc,
        socket,
        local,
        encoders,
        video: None,
        audio: None,
        next_sound: 0,
        choice: None,
        channel: None,
        transfer: None,
        sample: Sample::default(),
        estimate: None,
        probing: false,
        started: now,
        events: VecDeque::new(),
        buffer: vec![0; DATAGRAM],
        closed: false,
        relay,
        sent_relayed: 0,
        sent_direct: 0,
    };
    peer.pump()?;
    Ok(Answered {
        answer: one_stream(answer.to_sdp_string()),
        peer,
    })
}

impl Peer {
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The negotiated format and the encoder that must produce it, known once connected.
    pub fn choice(&self) -> Option<&Choice> {
        self.choice.as_ref()
    }

    /// Asks the estimator to look for more bandwidth than it has seen. str0m probes when the
    /// desired rate rises, and reads it only when its timer runs: lowered now, the rate goes
    /// back up with the next sample, or the two changes would cancel out unseen.
    pub fn probe(&mut self) {
        let Some(limits) = self.limits() else {
            return;
        };
        let lowered = self
            .estimate
            .unwrap_or(limits.min_bitrate)
            .clamp(limits.min_bitrate, limits.max_bitrate);
        self.desire(limits.min_bitrate, lowered);
        self.probing = true;
    }

    fn desire(&mut self, minimum: u64, desired: u64) {
        self.rtc
            .bwe()
            .set_bitrate(Bitrate::bps(minimum), Bitrate::bps(desired));
    }

    /// The limits of the encoder the negotiation chose.
    pub fn limits(&self) -> Option<super::adapt::Limits> {
        self.choice
            .as_ref()
            .map(|choice| self.encoders[choice.encoder].limits)
    }

    /// Measurements since the last call. An unchanged estimate is reported again while the
    /// browser's feedback still arrives; without feedback the estimate is missing, which is what
    /// makes it stale for the controller.
    pub fn take_sample(&mut self) -> Sample {
        if std::mem::take(&mut self.probing)
            && let Some(limits) = self.limits()
        {
            self.desire(limits.min_bitrate, limits.max_bitrate);
        }
        let mut sample = std::mem::take(&mut self.sample);
        let feedback = sample.rtt.is_some() || sample.loss.is_some();
        if sample.estimate.is_none() && feedback {
            sample.estimate = self.estimate;
        }
        sample
    }

    pub fn next_event(&mut self) -> Option<PeerEvent> {
        self.events.pop_front()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    fn choose(&mut self, mid: Mid) {
        let Some(writer) = self.rtc.writer(mid) else {
            return;
        };
        let offers: Vec<_> = writer
            .payload_params()
            .filter(|params| params.spec().codec == Codec::H264)
            .filter_map(|params| {
                let format = params.spec().format;
                Some(Offer {
                    payload_type: *params.pt(),
                    profile_level_id: format.profile_level_id?,
                    packetization_mode: format.packetization_mode.unwrap_or(0),
                })
            })
            .collect();
        self.choice = codec::choose(&offers, &self.encoders);
        match &self.choice {
            Some(choice) => self.video = Some((mid, Pt::from(choice.offer.payload_type))),
            None => {
                self.video = Some((mid, Pt::from(0)));
                self.events.push_back(PeerEvent::NoCodec);
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Connected => {
                if let Some(limits) = self.limits() {
                    self.rtc.bwe().set_bitrate(
                        Bitrate::bps(limits.min_bitrate),
                        Bitrate::bps(limits.max_bitrate),
                    );
                }
                self.events.push_back(PeerEvent::Connected);
            }
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => self.close(),
            Event::MediaAdded(added)
                if added.kind == MediaKind::Video
                    && matches!(added.direction, Direction::SendOnly | Direction::SendRecv) =>
            {
                self.choose(added.mid)
            }
            Event::MediaAdded(added)
                if added.kind == MediaKind::Audio
                    && matches!(added.direction, Direction::SendOnly | Direction::SendRecv) =>
            {
                self.audio = self.rtc.writer(added.mid).and_then(|writer| {
                    let opus = writer
                        .payload_params()
                        .find(|params| params.spec().codec == Codec::Opus)?;
                    Some((added.mid, opus.pt()))
                });
            }
            Event::ChannelOpen(id, label) if label == "transfer" => self.transfer = Some(id),
            Event::ChannelOpen(id, _) => self.channel = Some(id),
            Event::ChannelClose(id) if Some(id) == self.channel => self.close(),
            Event::ChannelClose(id) if Some(id) == self.transfer => self.transfer = None,
            Event::ChannelData(data) if Some(data.id) == self.transfer => {
                self.events.push_back(PeerEvent::Transfer(data.data));
            }
            Event::ChannelData(data) => self.events.push_back(PeerEvent::Data(data.data)),
            Event::KeyframeRequest(_) => self.events.push_back(PeerEvent::Keyframe),
            Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                self.estimate = Some(estimate.as_u64());
                self.sample.estimate = self.estimate;
            }
            Event::PeerStats(stats) => {
                if let Some(loss) = stats.egress_loss_fraction {
                    self.sample.loss = Some(f64::from(loss));
                }
                self.sample.rtt = stats.rtt.or(self.sample.rtt);
            }
            Event::MediaEgressStats(stats) => {
                if let Some(loss) = stats.loss {
                    self.sample.loss = Some(f64::from(loss));
                }
                self.sample.rtt = stats.rtt.or(self.sample.rtt);
                if let Some(remote) = stats.remote {
                    self.sample.jitter =
                        Some(Duration::from_secs_f64(f64::from(remote.jitter) / 90_000.0));
                }
            }
            _ => {}
        }
    }

    /// Handles everything str0m wants to do now and returns when it next needs time.
    fn pump(&mut self) -> Result<Instant, PeerError> {
        loop {
            if !self.rtc.is_alive() {
                self.close();
                return Err(PeerError::Closed);
            }
            match self.rtc.poll_output() {
                Ok(Output::Timeout(at)) => return Ok(at),
                Ok(Output::Transmit(transmit)) => match &mut self.relay {
                    Some(relay) if transmit.source == relay.relayed => {
                        self.sent_relayed = self.sent_relayed.saturating_add(1);
                        let server = relay.server();
                        for message in
                            relay.send(transmit.destination, &transmit.contents, Instant::now())
                        {
                            let _ = self.socket.send_to(&message, server);
                        }
                    }
                    _ => {
                        self.sent_direct = self.sent_direct.saturating_add(1);
                        let _ = self
                            .socket
                            .send_to(&transmit.contents, transmit.destination);
                    }
                },
                Ok(Output::Event(event)) => self.event(event),
                Err(_) => {
                    self.close();
                    return Err(PeerError::Closed);
                }
            }
        }
    }

    /// Runs the connection until `deadline` or until it needs the caller (an event or a frame).
    pub fn drive(&mut self, deadline: Instant) -> Result<(), PeerError> {
        if self.closed {
            return Err(PeerError::Closed);
        }
        loop {
            let mut wake = self.pump()?.min(deadline);
            if let Some(relay) = &mut self.relay {
                let server = relay.server();
                for message in relay.due(Instant::now()) {
                    let _ = self.socket.send_to(&message, server);
                }
                wake = wake.min(relay.next_due());
            }
            let wait = wake.saturating_duration_since(Instant::now());
            // Relayed data is unwrapped into its own buffer and keeps the peer as its source.
            let mut relayed = None;
            let input = if wait.is_zero() {
                Input::Timeout(Instant::now())
            } else {
                match receive_within(&self.socket, &mut self.buffer, wait) {
                    Ok((length, source))
                        if self
                            .relay
                            .as_ref()
                            .is_some_and(|relay| relay.server() == source) =>
                    {
                        let Some(relay) = self.relay.as_mut() else {
                            continue;
                        };
                        let (received, replies) =
                            relay.receive(source, &self.buffer[..length], Instant::now());
                        for message in replies {
                            let _ = self.socket.send_to(&message, source);
                        }
                        let Received::Data(peer, payload) = received else {
                            continue;
                        };
                        relayed = Some((peer, relay.relayed, payload));
                        Input::Timeout(Instant::now())
                    }
                    Ok((length, source)) => match self.buffer[..length].try_into() {
                        Ok(contents) => Input::Receive(
                            Instant::now(),
                            Receive {
                                proto: Protocol::Udp,
                                source,
                                destination: self.local,
                                contents,
                            },
                        ),
                        Err(_) => continue,
                    },
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        Input::Timeout(Instant::now())
                    }
                    // Windows reports an ICMP port-unreachable on the next read; keep going.
                    Err(error) if error.kind() == io::ErrorKind::ConnectionReset => continue,
                    Err(error) => return Err(error.into()),
                }
            };
            let input = match &relayed {
                Some((peer, destination, payload)) => match payload.as_slice().try_into() {
                    Ok(contents) => Input::Receive(
                        Instant::now(),
                        Receive {
                            proto: Protocol::Udp,
                            source: *peer,
                            destination: *destination,
                            contents,
                        },
                    ),
                    Err(_) => continue,
                },
                None => input,
            };
            if self.rtc.handle_input(input).is_err() {
                self.close();
                return Err(PeerError::Closed);
            }
            if !self.events.is_empty() || Instant::now() >= deadline {
                return Ok(());
            }
        }
    }

    /// Sends one Annex B frame captured at `captured`. Frames before the connection is up, or
    /// without a negotiated format, are dropped, as a live picture never waits.
    pub fn send_frame(&mut self, frame: &[u8], captured: Instant) -> Result<bool, PeerError> {
        let (Some((mid, pt)), Some(_)) = (self.video, &self.choice) else {
            return Ok(false);
        };
        let Some(writer) = self.rtc.writer(mid) else {
            return Ok(false);
        };
        let micros = captured.saturating_duration_since(self.started).as_micros() as u64;
        let time = MediaTime::new(micros * 9 / 100, Frequency::NINETY_KHZ);
        let sent = writer.write(pt, captured, time, frame.to_vec()).is_ok();
        self.pump()?;
        Ok(sent)
    }

    /// Sends one Opus packet that was captured at `captured`. Packets follow each other by their
    /// length, so uneven delivery is not heard; after a pause the clock counts again. Picture
    /// and sound are stamped by the same clock, which is what the browser aligns them by.
    pub fn send_sound(&mut self, packet: &[u8], captured: Instant) -> Result<bool, PeerError> {
        let Some((mid, pt)) = self.audio else {
            return Ok(false);
        };
        let Some(writer) = self.rtc.writer(mid) else {
            return Ok(false);
        };
        let clock = captured.saturating_duration_since(self.started).as_micros() as u64 * 48 / 1000;
        if self.next_sound.abs_diff(clock) > GAP {
            self.next_sound = clock.max(self.next_sound);
        }
        let time = MediaTime::new(self.next_sound, Frequency::FORTY_EIGHT_KHZ);
        self.next_sound += PACKET;
        let sent = writer.write(pt, captured, time, packet.to_vec()).is_ok();
        self.pump()?;
        Ok(sent)
    }

    /// Sends a data-channel message to the browser once the channel is open.
    pub fn send_data(&mut self, message: &[u8]) -> Result<bool, PeerError> {
        let Some(mut channel) = self.channel.and_then(|id| self.rtc.channel(id)) else {
            return Ok(false);
        };
        let sent = channel.write(false, message).unwrap_or(false);
        self.pump()?;
        Ok(sent)
    }

    /// Sends on the browser's `transfer` channel; file data goes as binary, the rest as text.
    pub fn send_transfer(&mut self, message: &[u8], binary: bool) -> Result<bool, PeerError> {
        let Some(mut channel) = self.transfer.and_then(|id| self.rtc.channel(id)) else {
            return Ok(false);
        };
        let sent = channel.write(binary, message).unwrap_or(false);
        self.pump()?;
        Ok(sent)
    }

    /// The path most packets took since the last call; `None` before anything was sent.
    pub fn take_path(&mut self) -> Option<Path> {
        let (relayed, direct) = (self.sent_relayed, self.sent_direct);
        self.sent_relayed = 0;
        self.sent_direct = 0;
        match (relayed, direct) {
            (0, 0) => None,
            (relayed, direct) if relayed > direct => Some(Path::Relay),
            _ => Some(Path::Direct),
        }
    }

    pub fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.rtc.disconnect();
            self.events.push_back(PeerEvent::Closed);
            // The relayed address goes back at once rather than when the relay times it out.
            if let Some(relay) = &mut self.relay {
                let release = relay.release(Instant::now());
                let _ = self.socket.send_to(&release, relay.server());
            }
        }
    }
}

#[cfg(test)]
mod tests;
