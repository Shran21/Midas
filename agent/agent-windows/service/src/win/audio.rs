//! What the default output device plays, as Opus packets of 20 ms. Only the user's own session is
//! heard, never a microphone.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::mpsc;
use unsafe_libopus::{
    OPUS_APPLICATION_AUDIO, OPUS_SET_BITRATE_REQUEST, OPUS_SET_COMPLEXITY_REQUEST, OpusEncoder,
    opus_encode, opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};
use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
        IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM,
        WAVEFORMATEX, eConsole, eRender,
    },
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    },
};

const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
/// Samples of one packet, both channels together.
const PACKET: usize = RATE as usize / 50 * CHANNELS;
const BITRATE: i32 = 64_000;
/// Enough for speech and system sounds at a fraction of the highest setting's work.
const COMPLEXITY: i32 = 5;
const LONGEST: usize = 1275;
const LOOK: Duration = Duration::from_millis(10);
/// Without anything new for this long, a started packet is filled up with silence.
const PAUSE: Duration = Duration::from_millis(60);
/// After this many silent packets nothing is sent until something is heard again.
const QUIET: u32 = 25;
const DEVICE_CHECK: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(1);
/// What the device buffers for us, in units of 100 ns.
const BUFFER: i64 = 2_000_000;

fn failure(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
}

struct Opus(*mut OpusEncoder);

impl Opus {
    fn new() -> io::Result<Self> {
        let mut problem = 0;
        // SAFETY: valid constants; the result is checked before use.
        let encoder = unsafe {
            opus_encoder_create(
                RATE as i32,
                CHANNELS as i32,
                OPUS_APPLICATION_AUDIO,
                &mut problem,
            )
        };
        if encoder.is_null() || problem != 0 {
            return Err(io::Error::other(format!("Opus encoder: {problem}")));
        }
        let opus = Self(encoder);
        for (request, value) in [
            (OPUS_SET_BITRATE_REQUEST, BITRATE),
            (OPUS_SET_COMPLEXITY_REQUEST, COMPLEXITY),
        ] {
            // SAFETY: the encoder is alive and each of these requests takes one integer.
            if unsafe { opus_encoder_ctl!(opus.0, request, value) } != 0 {
                return Err(io::Error::other("Opus encoder setting"));
            }
        }
        Ok(opus)
    }

    fn encode(&mut self, samples: &[i16; PACKET]) -> Option<Vec<u8>> {
        let mut packet = vec![0u8; LONGEST];
        // SAFETY: the encoder is alive; the input holds one packet of both channels and the
        // output its stated length.
        let length = unsafe {
            opus_encode(
                self.0,
                samples.as_ptr(),
                (PACKET / CHANNELS) as i32,
                packet.as_mut_ptr(),
                LONGEST as i32,
            )
        };
        packet.truncate(usize::try_from(length).ok()?);
        (!packet.is_empty()).then_some(packet)
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        // SAFETY: created by `opus_encoder_create` and released only here.
        unsafe { opus_encoder_destroy(self.0) };
    }
}

/// Cuts samples into packets and leaves out long silence.
struct Packets {
    opus: Opus,
    waiting: Vec<i16>,
    silent: u32,
}

impl Packets {
    fn new() -> io::Result<Self> {
        Ok(Self {
            opus: Opus::new()?,
            waiting: Vec::with_capacity(2 * PACKET),
            silent: 0,
        })
    }

    fn push(&mut self, samples: &[i16]) -> Vec<Vec<u8>> {
        self.waiting.extend_from_slice(samples);
        let mut ready = Vec::new();
        while let Some(packet) = self.waiting.first_chunk::<PACKET>() {
            self.silent = match packet.iter().all(|sample| *sample == 0) {
                true => self.silent.saturating_add(1),
                false => 0,
            };
            if self.silent <= QUIET {
                ready.extend(self.opus.encode(packet));
            }
            self.waiting.drain(..PACKET);
        }
        ready
    }

    /// The end of what was played, when nothing follows it.
    fn finish(&mut self) -> Vec<Vec<u8>> {
        if self.waiting.is_empty() {
            return Vec::new();
        }
        self.push(&vec![0; PACKET - self.waiting.len()])
    }
}

struct Com;

impl Com {
    fn enter() -> io::Result<Self> {
        // SAFETY: balanced by the drop on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(failure)?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the matching initialization succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

struct Device {
    id: Vec<u16>,
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

fn default_device(devices: &IMMDeviceEnumerator) -> io::Result<(IMMDevice, Vec<u16>)> {
    // SAFETY: a plain query; the returned text is copied before it is released.
    unsafe {
        let device = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(failure)?;
        let id = device.GetId().map_err(failure)?;
        let text = id.as_wide().to_vec();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, text))
    }
}

impl Device {
    fn open(devices: &IMMDeviceEnumerator) -> io::Result<Self> {
        let (device, id) = default_device(devices)?;
        let align = (CHANNELS * size_of::<i16>()) as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(align),
            nBlockAlign: align,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: the format outlives the call; Windows converts from the device's own format.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(failure)?;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    BUFFER,
                    0,
                    &format,
                    None,
                )
                .map_err(failure)?;
            let capture = client.GetService().map_err(failure)?;
            client.Start().map_err(failure)?;
            Ok(Self {
                id,
                client,
                capture,
            })
        }
    }

    /// Everything played since the last call.
    fn read(&self) -> io::Result<Vec<i16>> {
        let mut samples = Vec::new();
        loop {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            // SAFETY: the outputs are valid; the buffer stays ours until it is released, and it
            // holds `frames` frames of the format asked for.
            unsafe {
                if self.capture.GetNextPacketSize().map_err(failure)? == 0 {
                    return Ok(samples);
                }
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .map_err(failure)?;
                let count = frames as usize * CHANNELS;
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    samples.resize(samples.len() + count, 0);
                } else {
                    samples.extend_from_slice(std::slice::from_raw_parts(data.cast(), count));
                }
                self.capture.ReleaseBuffer(frames).map_err(failure)?;
            }
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: stops our own stream.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Follows the default output until `stop`; a device that goes away is replaced by the next one.
fn run(stop: &AtomicBool, out: &mpsc::Sender<Vec<u8>>) -> io::Result<()> {
    let _com = Com::enter()?;
    // SAFETY: creates the documented enumerator.
    let devices: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(failure)?;
    let mut packets = Packets::new()?;
    let mut device: Option<Device> = None;
    let (mut tried, mut checked, mut heard) = (None::<Instant>, Instant::now(), Instant::now());
    while !stop.load(Ordering::Acquire) {
        let Some(open) = &device else {
            if tried.is_none_or(|at| at.elapsed() >= RETRY) {
                tried = Some(Instant::now());
                match Device::open(&devices) {
                    Ok(opened) => {
                        device = Some(opened);
                        checked = Instant::now();
                        continue;
                    }
                    Err(error) => tracing::debug!(%error, "no sound device"),
                }
            }
            std::thread::sleep(LOOK);
            continue;
        };
        let samples = match open.read() {
            Ok(samples) => samples,
            Err(error) => {
                tracing::debug!(%error, "the sound device went away");
                device = None;
                continue;
            }
        };
        let ready = if !samples.is_empty() {
            heard = Instant::now();
            packets.push(&samples)
        } else if heard.elapsed() >= PAUSE {
            packets.finish()
        } else {
            Vec::new()
        };
        for packet in ready {
            // Late sound is worth less than none.
            if let Err(mpsc::error::TrySendError::Closed(_)) = out.try_send(packet) {
                return Ok(());
            }
        }
        if checked.elapsed() >= DEVICE_CHECK {
            checked = Instant::now();
            if default_device(&devices).is_ok_and(|(_, id)| id != open.id) {
                device = None;
                tried = None;
                continue;
            }
        }
        std::thread::sleep(LOOK);
    }
    Ok(())
}

/// Listens until it is dropped.
pub struct Listening(Arc<AtomicBool>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub fn listen(out: mpsc::Sender<Vec<u8>>) -> Listening {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        if let Err(error) = run(&stopped, &out) {
            tracing::warn!(%error, "no sound");
        }
    });
    Listening(stop)
}

#[cfg(test)]
mod tests {
    use unsafe_libopus::{opus_decode, opus_decoder_create, opus_decoder_destroy};

    use super::*;

    fn tone(samples: usize) -> Vec<i16> {
        (0..samples / CHANNELS)
            .flat_map(|at| {
                let turn = at as f64 * 440.0 / f64::from(RATE) * std::f64::consts::TAU;
                [(turn.sin() * 12_000.0) as i16; CHANNELS]
            })
            .collect()
    }

    fn decode(packets: &[Vec<u8>]) -> Vec<i16> {
        let mut problem = 0;
        let mut samples = Vec::new();
        // SAFETY: the decoder is checked, used with buffers of the stated size, and released.
        unsafe {
            let decoder = opus_decoder_create(RATE as i32, CHANNELS as i32, &mut problem);
            assert!(!decoder.is_null() && problem == 0);
            for packet in packets {
                let mut out = [0i16; PACKET];
                let frames = opus_decode(
                    &mut *decoder,
                    packet.as_ptr(),
                    packet.len() as i32,
                    out.as_mut_ptr(),
                    (PACKET / CHANNELS) as i32,
                    0,
                );
                assert_eq!(frames as usize, PACKET / CHANNELS);
                samples.extend_from_slice(&out);
            }
            opus_decoder_destroy(decoder);
        }
        samples
    }

    #[test]
    fn a_tone_survives_and_long_silence_is_not_sent() {
        let mut packets = Packets::new().unwrap();
        // Delivered in uneven pieces, as devices do.
        let played = tone(50 * PACKET);
        let sent: Vec<_> = played
            .chunks(882)
            .flat_map(|piece| packets.push(piece))
            .collect();
        assert_eq!(sent.len(), 50);
        let bytes: usize = sent.iter().map(Vec::len).sum();
        assert!(bytes < 16_000, "{bytes} bytes for one second");
        let heard = decode(&sent);
        let left: Vec<i16> = heard.iter().step_by(CHANNELS).copied().collect();
        // 440 Hz crosses zero upwards 440 times a second.
        let settled = &left[left.len() / 2..];
        let crossings = settled
            .windows(2)
            .filter(|pair| pair[0] < 0 && pair[1] >= 0)
            .count();
        assert!(
            (215..=225).contains(&crossings),
            "{crossings} in half a second"
        );
        assert!(settled.iter().any(|sample| *sample > 9_000));

        let quiet = packets.push(&vec![0; 100 * PACKET]);
        assert_eq!(quiet.len(), QUIET as usize);
        assert_eq!(packets.push(&tone(PACKET)).len(), 1);
        assert!(packets.push(&tone(PACKET / 2)).is_empty());
        assert_eq!(packets.finish().len(), 1, "the end is not kept back");
        assert!(packets.finish().is_empty());
    }

    /// Computers without a sound device, such as those of the CI, only show that this is no
    /// failure and that the thread stops.
    #[test]
    fn listening_stops_when_it_is_dropped() {
        let (sender, mut packets) = mpsc::channel(16);
        let listening = listen(sender);
        std::thread::sleep(Duration::from_millis(300));
        drop(listening);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match packets.try_recv() {
                Err(mpsc::error::TryRecvError::Disconnected) => break,
                _ => assert!(Instant::now() < until, "the thread goes on"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
