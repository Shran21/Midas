//! Encodes captured frames at the settings of the transport, whatever encoder the system has, and
//! splits them into link messages.

use std::{
    io,
    time::{Duration, Instant},
};

use super::{
    adapt::{Limits, Settings, frame_size},
    capture::{Frame, Monitor, Selection},
    frame::{Bgra, bgra_to_nv12},
    link::{
        Command, Encoded, EncoderReport, MonitorInfo, Monitors, encoder_message, frame_messages,
    },
};

/// How often the encoder in use and its latency are reported.
const REPORT_EVERY: Duration = Duration::from_secs(1);

/// An H.264 encoder of the system for one size and rate.
pub trait Backend: Sized {
    /// Tries a hardware encoder first where that is allowed.
    fn open(size: (u32, u32), fps: u32, bitrate: u32, hardware: bool) -> io::Result<Self>;
    /// Nothing while the encoder still buffers.
    fn encode(&mut self, nv12: &[u8], keyframe: bool) -> io::Result<Vec<u8>>;
    fn set_bitrate(&mut self, bitrate: u32) -> io::Result<()>;
    fn hardware(&self) -> bool;
    /// `software` is how long the last frame took a software encoder.
    fn report(&self, software: Option<Duration>) -> EncoderReport;
}

struct Encoder<B> {
    backend: B,
    size: (u32, u32),
    fps: u32,
}

/// Encoding at the transport's settings; the encoder is rebuilt only for a new size or rate.
pub struct Encoding<B> {
    limits: Limits,
    settings: Settings,
    encoder: Option<Encoder<B>>,
    keyframe: bool,
    nv12: Vec<u8>,
    sequence: u32,
    started: Instant,
    /// Hardware is tried until it fails once; the software encoder serves the rest.
    try_hardware: bool,
    reported: Option<Instant>,
    software_latency: Option<Duration>,
}

fn bitrate(settings: Settings) -> u32 {
    settings.bitrate.min(u64::from(u32::MAX)) as u32
}

impl<B: Backend> Encoding<B> {
    pub fn new(settings: Settings) -> Self {
        Self {
            limits: Limits::SOFTWARE,
            settings,
            encoder: None,
            keyframe: true,
            nv12: Vec::new(),
            sequence: 0,
            started: Instant::now(),
            try_hardware: true,
            reported: None,
            software_latency: None,
        }
    }

    /// Software only, as after a hardware failure.
    pub fn software_only(settings: Settings) -> Self {
        Self {
            try_hardware: false,
            ..Self::new(settings)
        }
    }

    /// Applies a transport command; returns false on stop.
    pub fn command(&mut self, command: Command) -> io::Result<bool> {
        match command {
            Command::Stop => return Ok(false),
            Command::Keyframe => self.keyframe = true,
            // Input is executed beside the stream, not by the encoder.
            Command::Input(_)
            | Command::Release
            | Command::Sas
            | Command::Transfer(_)
            | Command::Listen(_)
            | Command::Watch
            // A new selection opens a new stream.
            | Command::Monitor(_) => {}
            Command::Settings(settings) => {
                let changed = settings.bitrate != self.settings.bitrate;
                self.settings = settings;
                if changed && let Some(current) = &mut self.encoder {
                    current.backend.set_bitrate(bitrate(settings))?;
                }
            }
        }
        Ok(true)
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(1) / self.settings.fps.max(1)
    }

    pub fn request_keyframe(&mut self) {
        self.keyframe = true;
    }

    pub fn keyframe_pending(&self) -> bool {
        self.keyframe
    }

    /// Encodes `frame` and returns its link messages, or `None` while the encoder buffers.
    pub fn encode(&mut self, frame: &Frame, captured: Instant) -> io::Result<Option<Vec<Vec<u8>>>> {
        let size = frame_size(
            (frame.width, frame.height),
            self.settings.scale,
            self.limits,
        );
        let fps = self.settings.fps;
        if self
            .encoder
            .as_ref()
            .is_none_or(|current| current.size != size || current.fps != fps)
        {
            // The old encoder goes first: a hardware one may hold the device the next needs.
            self.encoder = None;
            let rate = bitrate(self.settings);
            let backend = B::open(size, fps, rate, self.try_hardware)?;
            self.limits = if backend.hardware() {
                Limits::HARDWARE
            } else {
                Limits::SOFTWARE
            };
            self.encoder = Some(Encoder { backend, size, fps });
            self.keyframe = true;
            self.reported = None;
        }
        bgra_to_nv12(
            Bgra {
                data: &frame.bgra,
                width: frame.width,
                height: frame.height,
                stride: frame.width as usize * 4,
            },
            size.0,
            size.1,
            &mut self.nv12,
        )
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        let keyframe = std::mem::take(&mut self.keyframe);
        let encoder = self.encoder.as_mut().expect("encoder just set");
        let started = Instant::now();
        let data = match encoder.backend.encode(&self.nv12, keyframe) {
            Ok(data) => data,
            // A failing hardware encoder is replaced by the software one with the next frame.
            Err(error) if encoder.backend.hardware() => {
                tracing::warn!(%error, "hardware encoder failed; the software encoder takes over");
                self.try_hardware = false;
                self.encoder = None;
                self.limits = Limits::SOFTWARE;
                self.keyframe = true;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if !encoder.backend.hardware() {
            self.software_latency = Some(started.elapsed());
        }
        let report = self
            .reported
            .is_none_or(|at| at.elapsed() >= REPORT_EVERY)
            .then(|| encoder_message(&encoder.backend.report(self.software_latency)));
        if report.is_some() {
            self.reported = Some(Instant::now());
        }
        if data.is_empty() {
            self.keyframe |= keyframe;
            return Ok(report.map(|report| vec![report]));
        }
        let encoded = Encoded {
            sequence: self.sequence,
            captured: captured.saturating_duration_since(self.started).as_micros() as u64,
            width: size.0 as u16,
            height: size.1 as u16,
            keyframe,
            data,
        };
        self.sequence = self.sequence.wrapping_add(1);
        Ok(frame_messages(&encoded).map(|mut messages| {
            messages.extend(report);
            messages
        }))
    }
}

/// A monitor that is no longer attached gives way to the combined view.
pub fn keep_attached(selection: &mut Selection, monitors: &[Monitor]) {
    if let Selection::Monitor(id) = selection
        && !monitors.iter().any(|monitor| &monitor.id == id)
    {
        *selection = Selection::Combined;
    }
}

pub fn report(selection: &Selection, monitors: &[Monitor]) -> Monitors {
    Monitors {
        selected: match selection {
            Selection::Monitor(id) => Some(id.clone()),
            Selection::Combined => None,
        },
        list: monitors
            .iter()
            .map(|monitor| MonitorInfo {
                id: monitor.id.clone(),
                width: monitor.bounds.width,
                height: monitor.bounds.height,
                primary: monitor.primary,
            })
            .collect(),
    }
}
