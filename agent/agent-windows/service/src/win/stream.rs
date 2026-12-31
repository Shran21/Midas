//! The capture worker's video stream: it captures the selected monitors, converts and encodes
//! them at the transport's settings, and splits each frame into link messages. A desktop change
//! or a request starts with a keyframe; an unchanged desktop sends nothing.

use std::{
    io,
    time::{Duration, Instant},
};

use midas_agent_core::media::{
    adapt::Settings,
    capture::{Frame, Selection},
    encoding::{self, Encoding, keep_attached, report},
    link::{Command, EncoderReport, monitors_message},
};

use super::{
    capture::Duplicator,
    encode::{
        SoftwareH264,
        hardware::{HardwareH264, candidates},
    },
};

enum Backend {
    Software(SoftwareH264),
    Hardware(HardwareH264),
}

impl encoding::Backend for Backend {
    fn open(size: (u32, u32), fps: u32, bitrate: u32, try_hardware: bool) -> io::Result<Self> {
        match try_hardware.then(|| hardware(size, fps, bitrate)).flatten() {
            Some(encoder) => Ok(Self::Hardware(encoder)),
            None => SoftwareH264::new(size.0, size.1, fps, bitrate).map(Self::Software),
        }
    }

    fn hardware(&self) -> bool {
        matches!(self, Self::Hardware(_))
    }

    fn encode(&mut self, nv12: &[u8], keyframe: bool) -> io::Result<Vec<u8>> {
        match self {
            Self::Software(encoder) => encoder.encode(nv12, keyframe).map(<[u8]>::to_vec),
            Self::Hardware(encoder) => encoder.encode(nv12, keyframe).map(<[u8]>::to_vec),
        }
    }

    fn set_bitrate(&mut self, bitrate: u32) -> io::Result<()> {
        match self {
            Self::Software(encoder) => encoder.set_bitrate(bitrate),
            Self::Hardware(encoder) => encoder.set_bitrate(bitrate),
        }
    }

    fn report(&self, software: Option<Duration>) -> EncoderReport {
        let millis = |latency: Duration| latency.as_millis().min(u128::from(u16::MAX - 1)) as u16;
        match self {
            Self::Software(_) => EncoderReport {
                hardware: false,
                vendor: String::new(),
                name: "Media Foundation H.264".into(),
                latency_ms: software.map(millis),
            },
            Self::Hardware(encoder) => EncoderReport {
                hardware: true,
                vendor: encoder.vendor.as_str().into(),
                name: encoder.name.clone(),
                latency_ms: encoder.latency().map(millis),
            },
        }
    }
}

/// The first hardware encoder that starts, if hardware may still be tried.
fn hardware(size: (u32, u32), fps: u32, bitrate: u32) -> Option<HardwareH264> {
    let found = candidates()
        .inspect_err(|error| tracing::debug!(%error, "no hardware encoders listed"))
        .ok()?;
    found.iter().find_map(|candidate| {
        HardwareH264::new(candidate, size.0, size.1, fps, bitrate)
            .inspect_err(|error| {
                tracing::info!(encoder = %candidate.name, %error, "hardware encoder did not start");
            })
            .ok()
    })
}

pub struct Stream {
    duplicator: Duplicator,
    encoding: Encoding<Backend>,
    /// The last captured desktop, re-encoded when the browser asks for a keyframe.
    last: Option<Frame>,
    generation: u64,
}

impl Stream {
    pub fn open(selection: &Selection, settings: Settings) -> io::Result<Self> {
        let duplicator = Duplicator::open(selection)?;
        let generation = duplicator.generation();
        Ok(Self {
            duplicator,
            encoding: Encoding::new(settings),
            last: None,
            generation,
        })
    }

    /// Opens the chosen monitor, or all of them once it is gone, with the report of the
    /// attached monitors for the technician.
    pub fn open_selected(
        selection: &mut Selection,
        settings: Settings,
    ) -> io::Result<(Self, Vec<u8>)> {
        let monitors = super::capture::monitors()?;
        keep_attached(selection, &monitors);
        let stream = Self::open(selection, settings)?;
        Ok((stream, monitors_message(&report(selection, &monitors))))
    }

    /// The captured area of the virtual desktop, for mapping input onto it.
    pub fn view(&self) -> midas_agent_core::media::capture::Rect {
        self.duplicator.view()
    }

    /// The captured view's size, before scaling.
    pub fn source(&self) -> (u32, u32) {
        let view = self.duplicator.view();
        (view.width, view.height)
    }

    pub fn command(&mut self, command: Command) -> io::Result<bool> {
        self.encoding.command(command)
    }

    /// Waits up to one frame interval for a desktop change and returns the encoded frame's link
    /// messages, or `None` when nothing needs sending.
    pub fn next_frame(&mut self) -> io::Result<Option<Vec<Vec<u8>>>> {
        let captured = Instant::now();
        let image = self.duplicator.capture(self.encoding.interval())?.cloned();
        if self.duplicator.generation() != self.generation {
            self.generation = self.duplicator.generation();
            self.encoding.request_keyframe();
        }
        if image.is_some() && self.duplicator.fresh() {
            self.last = image;
        } else if !self.encoding.keyframe_pending() {
            return Ok(None);
        }
        match &self.last {
            Some(frame) => {
                let frame = frame.clone();
                self.encoding.encode(&frame, captured)
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use midas_agent_core::media::{
        adapt::{Limits, frame_size},
        capture::Monitor,
        link::{Assembler, Encoded, is_frame, read_encoder},
    };

    use super::*;

    fn desktop(shift: u8) -> Frame {
        let mut frame = Frame::blank(1280, 720);
        for (index, pixel) in frame.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let value = ((index % 1280) as u8).wrapping_add(shift);
            pixel.copy_from_slice(&[value, value / 2, 255 - value, 255]);
        }
        frame
    }

    fn assemble(messages: &[Vec<u8>]) -> Encoded {
        let mut assembler = Assembler::default();
        messages
            .iter()
            .filter(|message| is_frame(message))
            .find_map(|message| assembler.push(message).unwrap())
            .unwrap()
    }

    fn reports(messages: &[Vec<u8>]) -> Vec<EncoderReport> {
        messages.iter().filter_map(|m| read_encoder(m)).collect()
    }

    #[test]
    fn a_detached_monitor_gives_way_to_the_combined_view() {
        let monitor = |id: &str, x: i32, primary: bool| Monitor {
            id: id.into(),
            bounds: midas_agent_core::media::capture::Rect {
                x,
                y: 0,
                width: 1280,
                height: 1024,
            },
            primary,
            rotation: midas_agent_core::media::capture::Rotation::Identity,
        };
        let both = [monitor("A", 0, true), monitor("B", -1280, false)];
        let mut selection = Selection::Monitor("B".into());
        keep_attached(&mut selection, &both);
        let shown = report(&selection, &both);
        assert_eq!(shown.selected.as_deref(), Some("B"));
        assert_eq!(shown.list.len(), 2);
        assert!(shown.list[0].primary && !shown.list[1].primary);
        keep_attached(&mut selection, &both[..1]);
        assert_eq!(selection, Selection::Combined);
        assert_eq!(report(&selection, &both[..1]).selected, None);
    }

    #[test]
    fn the_encoder_in_use_is_reported_with_its_latency() {
        let settings = Settings {
            bitrate: 1_000_000,
            scale: 0.5,
            fps: 15,
        };
        let mut software = Encoding::<Backend>::software_only(settings);
        let first = match software.encode(&desktop(0), Instant::now()) {
            Ok(messages) => messages.unwrap(),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                println!("skipped: {error}");
                return;
            }
            Err(error) => panic!("encoding: {error}"),
        };
        let report = &reports(&first)[0];
        assert!(!report.hardware && report.vendor.is_empty());
        assert!(report.latency_ms.is_some());
        // Within the second nothing new is reported.
        let next = software
            .encode(&desktop(1), Instant::now())
            .unwrap()
            .unwrap();
        assert!(reports(&next).is_empty());
        // Where a hardware encoder exists it is used first and reported as such.
        let mut encoding = Encoding::<Backend>::new(settings);
        let mut seen = Vec::new();
        for shift in 0..10 {
            if let Some(messages) = encoding.encode(&desktop(shift), Instant::now()).unwrap() {
                seen.extend(reports(&messages));
            }
        }
        let report = seen.first().expect("a report");
        println!("encoder in use: {report:?}");
        if report.hardware {
            assert!(!report.vendor.is_empty());
            assert_eq!(encoding.limits(), Limits::HARDWARE);
        }
    }

    #[test]
    fn frames_follow_the_settings_and_keyframes_come_on_request() {
        let mut encoding = Encoding::<Backend>::software_only(Settings {
            bitrate: 1_000_000,
            scale: 0.5,
            fps: 15,
        });
        let first = match encoding.encode(&desktop(0), Instant::now()) {
            Ok(messages) => assemble(&messages.unwrap()),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                println!("skipped: {error}");
                return;
            }
            Err(error) => panic!("encoding: {error}"),
        };
        assert!(first.keyframe);
        assert_eq!((first.width, first.height), (640, 360));
        let next = assemble(
            &encoding
                .encode(&desktop(3), Instant::now())
                .unwrap()
                .unwrap(),
        );
        assert!(!next.keyframe && next.sequence == 1);
        assert!(encoding.command(Command::Keyframe).unwrap());
        let key = assemble(
            &encoding
                .encode(&desktop(5), Instant::now())
                .unwrap()
                .unwrap(),
        );
        assert!(key.keyframe);
        let larger = Settings {
            bitrate: 2_000_000,
            scale: 1.0,
            fps: 30,
        };
        assert!(encoding.command(Command::Settings(larger)).unwrap());
        let resized = assemble(
            &encoding
                .encode(&desktop(7), Instant::now())
                .unwrap()
                .unwrap(),
        );
        assert!(resized.keyframe, "a new size starts with a keyframe");
        assert_eq!((resized.width, resized.height), (1280, 720));
        assert_eq!(encoding.interval(), Duration::from_secs(1) / 30);
        assert!(!encoding.command(Command::Stop).unwrap());
    }

    #[test]
    fn the_real_desktop_streams_where_it_can_be_duplicated() {
        let settings = Settings {
            bitrate: 1_000_000,
            scale: 0.5,
            fps: 15,
        };
        let mut stream = match Stream::open(&Selection::Combined, settings) {
            Ok(stream) => stream,
            Err(error) => {
                println!("skipped: no desktop to capture: {error}");
                return;
            }
        };
        match (0..30).find_map(|_| stream.next_frame().transpose()) {
            Some(Ok(messages)) => {
                let frame = assemble(&messages);
                assert!(frame.keyframe);
                let (width, height) = frame_size(stream.source(), 0.5, Limits::SOFTWARE);
                assert_eq!(
                    (u32::from(frame.width), u32::from(frame.height)),
                    (width, height)
                );
            }
            Some(Err(error)) if error.kind() == io::ErrorKind::Unsupported => {
                println!("skipped: {error}");
            }
            Some(Err(error)) => panic!("stream: {error}"),
            None => println!("skipped: the desktop cannot be duplicated in this session"),
        }
    }
}

#[cfg(test)]
mod recorded {
    use std::time::{Duration, Instant};

    use midas_agent_core::media::{
        adapt::Settings,
        capture::Frame,
        encoding::Encoding,
        link::Assembler,
        recording::{Out, Recorder},
    };
    use windows::{
        Win32::Media::MediaFoundation::{
            MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
            MFCreateSourceReaderFromURL, MFSTARTUP_LITE, MFStartup,
        },
        core::HSTRING,
    };

    use super::Backend;

    /// Windows' own reader opens the file and finds every picture at its time.
    #[test]
    fn a_recording_is_a_film_windows_can_read() {
        let mut encoding = Encoding::<Backend>::software_only(Settings {
            bitrate: 1_000_000,
            scale: 0.5,
            fps: 10,
        });
        let start = Instant::now();
        let step = Duration::from_millis(100);
        let mut recorder = Recorder::new(start);
        recorder.guard(true, start);
        let mut assembler = Assembler::default();
        for round in 0..80u32 {
            let at = start + step * round;
            recorder.guard(true, at);
            if round >= 50 {
                continue;
            }
            let mut frame = Frame {
                width: 1280,
                height: 720,
                bgra: vec![40; 1280 * 720 * 4],
            };
            let from = (round as usize * 20 % 700) * 1280 * 4;
            frame.bgra[from..from + 10 * 1280 * 4].fill(220);
            let messages = match encoding.encode(&frame, at) {
                Ok(messages) => messages.unwrap_or_default(),
                Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
                    println!("skipped: {error}");
                    return;
                }
                Err(error) => panic!("encoding: {error}"),
            };
            for message in messages {
                if midas_agent_core::media::link::is_frame(&message)
                    && let Some(picture) = assembler.push(&message).unwrap()
                {
                    recorder.frame(picture, at);
                }
            }
        }
        recorder.finish(start + step * 80);
        let mut bytes = Vec::new();
        for out in recorder.take() {
            if let Out::Data(data) = out {
                bytes.extend(data);
            }
        }
        let folder = std::env::temp_dir().join(format!("midas-film-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("part.mp4");
        std::fs::write(&file, &bytes).unwrap();
        let mut times = Vec::new();
        // SAFETY: documented calls with valid outputs; the reader is released before the file.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(file.as_os_str()), None).unwrap();
            loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                reader
                    .ReadSample(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut time),
                        Some(&mut sample),
                    )
                    .unwrap();
                if sample.is_some() {
                    times.push(time);
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
        if let Some(keep) = std::env::var_os("MIDAS_TEST_KEEP_FILM") {
            std::fs::copy(&file, keep).unwrap();
        }
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(times.len(), 50);
        let second = times[10] - times[0];
        assert!(
            (9_900_000..=10_100_000).contains(&second),
            "{second} for a second"
        );
    }
}
