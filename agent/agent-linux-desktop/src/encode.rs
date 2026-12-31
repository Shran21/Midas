//! H.264 from whatever encoder the system's GStreamer has. None is shipped with the agent, as on
//! Windows; which package brings one is the distribution's and its licence's matter.

use std::{io, time::Duration};

use gstreamer::{self as gst, prelude::*};
use gstreamer_app::{AppSink, AppSrc};
use midas_agent_core::media::{encoding::Backend, link::EncoderReport};

/// A frame that takes longer means a stuck encoder.
const PATIENCE: gst::ClockTime = gst::ClockTime::from_seconds(2);

struct Kind {
    element: &'static str,
    vendor: &'static str,
    hardware: bool,
    /// Low delay and one keyframe only on request, in the words of this element.
    settings: &'static str,
    /// The name of the bitrate and how many bits per second its unit is.
    bitrate: (&'static str, u32),
}

const KINDS: [Kind; 5] = [
    Kind {
        element: "nvh264enc",
        vendor: "nvidia",
        hardware: true,
        settings: "rc-mode=cbr zerolatency=true gop-size=-1",
        bitrate: ("bitrate", 1000),
    },
    Kind {
        element: "vah264enc",
        vendor: "",
        hardware: true,
        settings: "rate-control=cbr b-frames=0 ref-frames=1 key-int-max=1024",
        bitrate: ("bitrate", 1000),
    },
    Kind {
        element: "vah264lpenc",
        vendor: "",
        hardware: true,
        settings: "rate-control=cbr b-frames=0 ref-frames=1 key-int-max=1024",
        bitrate: ("bitrate", 1000),
    },
    Kind {
        element: "x264enc",
        vendor: "",
        hardware: false,
        settings: "tune=zerolatency speed-preset=veryfast key-int-max=100000 bframes=0",
        bitrate: ("bitrate", 1000),
    },
    Kind {
        element: "openh264enc",
        vendor: "",
        hardware: false,
        // Its way for screens sends a whole picture after every large change, whatever is set.
        settings: "usage-type=camera rate-control=bitrate complexity=low \
                   gop-size=100000 scene-change-detection=false",
        bitrate: ("bitrate", 1),
    },
];

fn failed(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

/// The system's encoders this program knows, best first.
fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS
        .iter()
        .filter(|kind| gst::ElementFactory::find(kind.element).is_some())
}

/// Whether anything here can make a picture browsers understand,
/// and, on Wayland, whether the picture can get here at all.
pub fn available(wayland: bool) -> bool {
    gst::init().is_ok()
        && kinds().next().is_some()
        && (!wayland || gst::ElementFactory::find("pipewiresrc").is_some())
}

pub struct Encoder {
    kind: &'static Kind,
    pipeline: gst::Pipeline,
    source: AppSrc,
    element: gst::Element,
    sink: AppSink,
    frame: u64,
    step: gst::ClockTime,
}

impl Encoder {
    fn start(kind: &'static Kind, size: (u32, u32), fps: u32, bitrate: u32) -> io::Result<Self> {
        let (width, height) = size;
        let (name, unit) = kind.bitrate;
        let rate = (bitrate / unit).max(1);
        let description = format!(
            "appsrc name=source is-live=true format=time block=false \
             caps=video/x-raw,format=NV12,width={width},height={height},framerate={fps}/1,\
             colorimetry=bt709 \
             ! videoconvert ! {element} name=encoder {settings} {name}={rate} \
             ! video/x-h264,profile=constrained-baseline \
             ! h264parse config-interval=-1 \
             ! video/x-h264,stream-format=byte-stream,alignment=au \
             ! appsink name=sink sync=false max-buffers=4",
            element = kind.element,
            settings = kind.settings,
        );
        let pipeline = gst::parse::launch(&description)
            .map_err(failed)?
            .downcast::<gst::Pipeline>()
            .map_err(|_| failed("not a pipeline"))?;
        let part = |name: &str| pipeline.by_name(name).ok_or_else(|| failed(name));
        let encoder = Self {
            kind,
            source: part("source")?.downcast().map_err(|_| failed("source"))?,
            element: part("encoder")?,
            sink: part("sink")?.downcast().map_err(|_| failed("sink"))?,
            pipeline,
            frame: 0,
            step: gst::ClockTime::SECOND / u64::from(fps.max(1)),
        };
        encoder
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(failed)?;
        Ok(encoder)
    }

    /// Why the pipeline stopped, in the element's own words.
    fn reason(&self) -> io::Error {
        let message = self
            .pipeline
            .bus()
            .and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]));
        match message.as_ref().map(|message| message.view()) {
            Some(gst::MessageView::Error(error)) => failed(error.error()),
            _ => io::ErrorKind::TimedOut.into(),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Backend for Encoder {
    fn open(size: (u32, u32), fps: u32, bitrate: u32, hardware: bool) -> io::Result<Self> {
        gst::init().map_err(failed)?;
        let black = vec![0; midas_agent_core::media::frame::nv12_len(size.0, size.1)];
        for kind in kinds().filter(|kind| hardware || !kind.hardware) {
            // Only a first picture shows whether the device and its driver really work.
            let tried = Self::start(kind, size, fps, bitrate)
                .and_then(|mut encoder| encoder.encode(&black, true).map(|_| encoder));
            match tried {
                Ok(encoder) => return Ok(encoder),
                Err(error) => eprintln!("{} does not work here: {error}", kind.element),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the system has no H.264 encoder for GStreamer",
        ))
    }

    fn encode(&mut self, nv12: &[u8], keyframe: bool) -> io::Result<Vec<u8>> {
        if keyframe && self.frame > 0 {
            let event = gstreamer_video::UpstreamForceKeyUnitEvent::builder()
                .all_headers(true)
                .build();
            self.element.send_event(event);
        }
        let mut buffer = gst::Buffer::from_slice(nv12.to_vec());
        let entry = buffer.get_mut().ok_or_else(|| failed("buffer"))?;
        entry.set_pts(self.step * self.frame);
        entry.set_duration(self.step);
        self.frame += 1;
        self.source.push_buffer(buffer).map_err(|_| self.reason())?;
        let sample = self
            .sink
            .try_pull_sample(PATIENCE)
            .ok_or_else(|| self.reason())?;
        let buffer = sample.buffer().ok_or_else(|| failed("no picture"))?;
        let map = buffer.map_readable().map_err(failed)?;
        Ok(map.as_slice().to_vec())
    }

    fn set_bitrate(&mut self, bitrate: u32) -> io::Result<()> {
        let (name, unit) = self.kind.bitrate;
        let rate = (bitrate / unit).max(1);
        self.element.set_property_from_str(name, &rate.to_string());
        Ok(())
    }

    fn hardware(&self) -> bool {
        self.kind.hardware
    }

    fn report(&self, software: Option<Duration>) -> EncoderReport {
        let millis = |latency: Duration| latency.as_millis().min(u128::from(u16::MAX - 1)) as u16;
        EncoderReport {
            hardware: self.kind.hardware,
            vendor: self.kind.vendor.into(),
            name: format!("GStreamer {}", self.kind.element),
            latency_ms: software.map(millis),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first bytes of each part: 5 is a picture of its own, 7 and 8 what decoders need first.
    fn parts(stream: &[u8]) -> Vec<u8> {
        stream
            .windows(4)
            .filter(|bytes| bytes[..3] == [0, 0, 1])
            .map(|bytes| bytes[3] & 0x1f)
            .collect()
    }

    #[test]
    fn every_software_encoder_here_makes_what_browsers_read() {
        gst::init().unwrap();
        let expected = std::env::var_os("MIDAS_TEST_X11").is_some();
        let found: Vec<_> = kinds().filter(|kind| !kind.hardware).collect();
        assert!(!expected || !found.is_empty(), "CI has an encoder");
        for kind in found {
            let mut encoder = Encoder::start(kind, (320, 240), 30, 500_000).unwrap();
            let picture = |shade: u8| {
                let mut nv12 = vec![128; 320 * 240 * 3 / 2];
                nv12[..320 * 240].fill(shade);
                nv12
            };
            let first = parts(&encoder.encode(&picture(40), true).unwrap());
            assert!(
                [7, 8, 5].iter().all(|part| first.contains(part)),
                "{first:?}"
            );
            let next = parts(&encoder.encode(&picture(60), false).unwrap());
            assert!(!next.contains(&5), "{}: {next:?}", kind.element);
            encoder.set_bitrate(300_000).unwrap();
            let asked = parts(&encoder.encode(&picture(80), true).unwrap());
            assert!(
                asked.contains(&5) && asked.contains(&7),
                "{}: {asked:?}",
                kind.element
            );
        }
    }
}
