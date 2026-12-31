//! Decides which pictures of a session may be kept. Every picture waits before it is written, and
//! only the guard's repeated word that no sign-in surface is shown lets it through. When such a
//! surface appears, everything still waiting is thrown away, because it may have been visible
//! before it was recognised.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{
    link::Encoded,
    mp4::{Sample, TIMESCALE, Track, fragment, header},
};

/// How long a picture waits. Recognition has to happen well within this time.
pub const DELAY: Duration = Duration::from_secs(3);
/// Without the guard's word for this long, nothing is known about the screen.
pub const SILENCE: Duration = Duration::from_millis(1500);
/// Waiting pictures beyond this are thrown away with the rest, like after a sign-in surface.
const WAITING: usize = 64 * 1024 * 1024;
const FRAGMENT: Duration = Duration::from_secs(1);
/// A part ends after this, so that none is too large to watch.
pub const PART_BYTES: usize = 48 * 1024 * 1024;
/// A still screen sends nothing; a picture stays at most this long in one sample.
const LONGEST: Duration = Duration::from_secs(3600);

/// What has to be written, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// A new file; `after` is its place in the session.
    Begin {
        after: Duration,
        width: u16,
        height: u16,
    },
    Data(Vec<u8>),
    End {
        length: Duration,
    },
}

struct Part {
    track: Track,
    began: Instant,
    /// The picture shown last; it is written once its length is known.
    last: Option<(Instant, Vec<u8>)>,
    ready: Vec<Sample>,
    time: u64,
    sequence: u32,
    bytes: usize,
}

pub struct Recorder {
    started: Instant,
    waiting: VecDeque<(Instant, Encoded)>,
    held: usize,
    /// Since when the guard has been saying that nothing has to be left out, and its last word.
    clean: Option<(Instant, Instant)>,
    part: Option<Part>,
    /// Pictures count again only from one that stands by itself.
    broken: bool,
    out: Vec<Out>,
}

impl Recorder {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            waiting: VecDeque::new(),
            held: 0,
            clean: None,
            part: None,
            broken: true,
            out: Vec::new(),
        }
    }

    /// Whether pictures are being kept now, for the sign both sides see.
    pub fn recording(&self) -> bool {
        self.clean.is_some()
    }

    /// Whether the next picture has to stand by itself.
    pub fn needs_keyframe(&self) -> bool {
        self.broken && self.clean.is_some()
    }

    fn discard(&mut self) {
        self.waiting.clear();
        self.held = 0;
        self.broken = true;
        self.finish_part(None);
    }

    /// The guard's word about what the screen shows. Returns whether the state changed.
    pub fn guard(&mut self, clean: bool, now: Instant) -> bool {
        self.tick(now);
        let before = self.recording();
        if clean {
            let since = self.clean.map_or(now, |(since, _)| since);
            self.clean = Some((since, now));
        } else {
            self.pause();
        }
        before != self.recording()
    }

    /// Nothing may be kept from now on, nor what still waits.
    pub fn pause(&mut self) {
        self.clean = None;
        self.discard();
    }

    pub fn frame(&mut self, frame: Encoded, now: Instant) {
        self.tick(now);
        if self.clean.is_none() || (self.broken && !frame.keyframe) {
            return;
        }
        self.held += frame.data.len();
        if self.held > WAITING {
            self.discard();
            return;
        }
        self.broken = false;
        self.waiting.push_back((now, frame));
    }

    /// Lets pictures through whose time has come. Returns whether the state changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some((_, word)) = self.clean else {
            return false;
        };
        if now.saturating_duration_since(word) > SILENCE {
            self.pause();
            return true;
        }
        while self
            .waiting
            .front()
            // The guard has to have spoken after the picture's whole wait, not only before.
            .is_some_and(|(at, _)| word.saturating_duration_since(*at) >= DELAY)
        {
            if let Some((at, frame)) = self.waiting.pop_front() {
                self.held -= frame.data.len();
                self.keep(at, frame);
            }
        }
        false
    }

    fn keep(&mut self, at: Instant, frame: Encoded) {
        let changed = self.part.as_ref().is_some_and(|part| {
            (part.track.width, part.track.height) != (frame.width, frame.height)
                || (frame.keyframe && part.bytes >= PART_BYTES)
        });
        if changed {
            self.finish_part(Some(at));
        }
        if self.part.is_none() {
            let Some(track) = Track::of(&frame.data, frame.width, frame.height) else {
                return;
            };
            self.out.push(Out::Begin {
                after: at.saturating_duration_since(self.started),
                width: track.width,
                height: track.height,
            });
            self.out.push(Out::Data(header(&track)));
            self.part = Some(Part {
                track,
                began: at,
                last: None,
                ready: Vec::new(),
                time: 0,
                sequence: 1,
                bytes: 0,
            });
        }
        if let Some(part) = &mut self.part {
            part.show(at);
            part.last = Some((at, frame.data));
            let waited: u64 = part.ready.iter().map(|one| u64::from(one.duration)).sum();
            if waited >= FRAGMENT.as_secs() * u64::from(TIMESCALE) {
                self.out.extend(part.flush());
            }
        }
    }

    /// Ends the file; its last picture stays until `until`, or for a moment.
    fn finish_part(&mut self, until: Option<Instant>) {
        let Some(mut part) = self.part.take() else {
            return;
        };
        let last = part.last.as_ref().map_or(part.began, |(at, _)| *at);
        let end = until.unwrap_or(last + Duration::from_millis(100));
        part.show(end);
        self.out.extend(part.flush());
        self.out.push(Out::End {
            length: end.saturating_duration_since(part.began),
        });
    }

    /// The session is over. What still waits has not been judged and is not kept.
    pub fn finish(&mut self, now: Instant) {
        self.tick(now);
        self.discard();
    }

    pub fn take(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }
}

impl Part {
    /// The last picture was shown until `until`.
    fn show(&mut self, until: Instant) {
        let Some((at, data)) = self.last.take() else {
            return;
        };
        let length = until.saturating_duration_since(at).min(LONGEST);
        let duration = (length.as_micros() * u128::from(TIMESCALE) / 1_000_000).max(1) as u32;
        if let Some(sample) = Sample::new(&data, duration) {
            self.bytes += sample.size();
            self.ready.push(sample);
        }
    }

    fn flush(&mut self) -> Option<Out> {
        if self.ready.is_empty() {
            return None;
        }
        let data = fragment(self.sequence, self.time, &self.ready);
        self.time += self
            .ready
            .iter()
            .map(|one| u64::from(one.duration))
            .sum::<u64>();
        self.sequence += 1;
        self.ready.clear();
        Some(Out::Data(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::testing::keyframe;

    const STEP: Duration = Duration::from_millis(100);

    fn picture(mark: u8, key: bool) -> Encoded {
        let data = if key {
            keyframe(mark)
        } else {
            vec![0, 0, 0, 1, 0x41, 0xee, mark, 0xee]
        };
        Encoded {
            sequence: u32::from(mark),
            captured: 0,
            width: 640,
            height: 360,
            keyframe: key,
            data,
        }
    }

    /// Whether a later picture with this mark was written.
    fn wrote(out: &[Out], mark: u8) -> bool {
        out.iter().any(|one| {
            matches!(one, Out::Data(data) if data.windows(3).any(|part| part == [0xee, mark, 0xee]))
        })
    }

    fn count(out: &[Out], wanted: fn(&Out) -> bool) -> usize {
        out.iter().filter(|one| wanted(one)).count()
    }

    #[test]
    fn what_was_on_the_screen_before_recognition_is_not_kept() {
        let start = Instant::now();
        let at = |step: u32| start + STEP * step;
        let mut recorder = Recorder::new(start);
        assert!(recorder.guard(true, start));
        for step in 0..100u8 {
            recorder.frame(picture(step, step == 0), at(step.into()));
            recorder.guard(true, at(step.into()));
        }
        // Seconds 0 to 10 passed; a prompt is recognised now.
        assert!(recorder.guard(false, at(100)));
        assert!(!recorder.recording());
        let out = recorder.take();
        assert!(wrote(&out, 60));
        for mark in 71..100 {
            assert!(!wrote(&out, mark), "picture {mark} was within the wait");
        }
        assert_eq!(count(&out, |one| matches!(one, Out::End { .. })), 1);

        // While the prompt shows nothing is taken, and afterwards only from a whole picture.
        recorder.frame(picture(101, true), at(101));
        assert!(recorder.guard(true, at(120)));
        assert!(recorder.needs_keyframe());
        recorder.frame(picture(121, false), at(121));
        recorder.frame(picture(122, true), at(122));
        assert!(!recorder.needs_keyframe());
        recorder.frame(picture(123, false), at(123));
        for step in 124..170 {
            recorder.guard(true, at(step));
        }
        recorder.finish(at(170));
        let out = recorder.take();
        assert!(!wrote(&out, 121) && wrote(&out, 123));
        assert!(matches!(out[0], Out::Begin { after, .. } if after == STEP * 122));
        assert_eq!(count(&out, |one| matches!(one, Out::End { .. })), 1);
    }

    #[test]
    fn a_silent_guard_pauses_and_loses_what_waits() {
        let start = Instant::now();
        let mut recorder = Recorder::new(start);
        recorder.frame(picture(1, true), start);
        recorder.guard(true, start);
        recorder.frame(picture(2, true), start + STEP);
        assert!(!recorder.tick(start + SILENCE));
        assert!(recorder.tick(start + SILENCE + STEP));
        assert!(!recorder.recording());
        // Its word now cannot vouch for the time it was silent.
        recorder.guard(true, start + DELAY * 2);
        for step in 1..50 {
            recorder.guard(true, start + DELAY * 2 + STEP * step);
        }
        recorder.finish(start + DELAY * 4);
        assert!(recorder.take().is_empty());
    }

    #[test]
    fn another_size_starts_another_file_and_the_end_is_not_kept_unjudged() {
        let start = Instant::now();
        let mut recorder = Recorder::new(start);
        recorder.guard(true, start);
        recorder.frame(picture(1, true), start);
        recorder.frame(
            Encoded {
                width: 1280,
                height: 720,
                ..picture(2, true)
            },
            start + STEP * 10,
        );
        for step in 0..45 {
            recorder.guard(true, start + STEP * step);
        }
        recorder.frame(picture(3, false), start + STEP * 45);
        recorder.finish(start + STEP * 46);
        let out = recorder.take();
        let sizes: Vec<_> = out
            .iter()
            .filter_map(|one| match one {
                Out::Begin { width, after, .. } => Some((*width, *after)),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [(640, Duration::ZERO), (1280, STEP * 10)]);
        assert!(out.contains(&Out::End { length: STEP * 10 }));
        assert!(!wrote(&out, 3));
    }
}
