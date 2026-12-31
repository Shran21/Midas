//! Records a session in the SYSTEM companion, from what the user's own worker sends. Pictures of
//! the privileged worker, which shows the secure desktop, never come here.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    time::Instant,
};

use midas_agent_core::{
    media::{
        link::{Assembler, is_frame, read_guard},
        recording::{Out, Recorder},
    },
    recordings::Writer,
};
use uuid::Uuid;

/// What the service tells the user: nothing is recorded, it is, or it pauses.
pub const NONE: u8 = 0;
pub const ON: u8 = 1;
pub const PAUSED: u8 = 2;

pub struct Keeper {
    recorder: Recorder,
    assembler: Assembler,
    out: Option<mpsc::Sender<Out>>,
    writing: Option<std::thread::JoinHandle<()>>,
    /// The disk took no more; the session goes on without a recording.
    failed: Arc<AtomicBool>,
    state: Arc<AtomicU8>,
}

impl Keeper {
    pub fn start(root: &Path, id: Uuid, state: Arc<AtomicU8>) -> std::io::Result<Self> {
        let mut writer = Writer::create(root, id)?;
        let (out, pieces) = mpsc::channel::<Out>();
        let failed = Arc::new(AtomicBool::new(false));
        let gave_up = failed.clone();
        let writing = std::thread::spawn(move || {
            for piece in pieces {
                if let Err(error) = writer.write(piece) {
                    tracing::warn!(%error, "the recording ends early");
                    gave_up.store(true, Ordering::Release);
                    break;
                }
            }
            if let Err(error) = writer.finish() {
                tracing::warn!(%error, "the recording could not be closed");
            }
        });
        state.store(PAUSED, Ordering::Release);
        Ok(Self {
            recorder: Recorder::new(Instant::now()),
            assembler: Assembler::default(),
            out: Some(out),
            writing: Some(writing),
            failed,
            state,
        })
    }

    fn pass(&mut self) {
        let pieces = self.recorder.take();
        if let Some(out) = &self.out {
            for piece in pieces {
                let _ = out.send(piece);
            }
        }
        let on = self.recording();
        self.state
            .store(if on { ON } else { PAUSED }, Ordering::Release);
    }

    pub fn recording(&self) -> bool {
        self.recorder.recording() && !self.failed.load(Ordering::Acquire)
    }

    /// Whether pictures wait for one that stands by itself.
    pub fn needs_keyframe(&self) -> bool {
        self.recorder.needs_keyframe()
    }

    /// The guard's word, when `message` is one. `ordinary` is false while the companion itself
    /// knows of a desktop or window that the user's worker cannot look into.
    pub fn guard(&mut self, message: &[u8], ordinary: bool) -> bool {
        let Some(clean) = read_guard(message) else {
            return false;
        };
        self.recorder.guard(clean && ordinary, Instant::now());
        self.pass();
        true
    }

    pub fn pause(&mut self) {
        self.recorder.pause();
        self.pass();
    }

    pub fn frame(&mut self, message: &[u8]) {
        if !is_frame(message) || self.failed.load(Ordering::Acquire) {
            return;
        }
        // The transport judges broken frames; here they are only left out.
        if let Ok(Some(frame)) = self.assembler.push(message) {
            self.recorder.frame(frame, Instant::now());
            self.pass();
        }
    }

    pub fn tick(&mut self) {
        self.recorder.tick(Instant::now());
        self.pass();
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.recorder.finish(Instant::now());
        self.pass();
        self.out = None;
        self.state.store(NONE, Ordering::Release);
        if let Some(writing) = self.writing.take() {
            let _ = writing.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use midas_agent_core::{
        media::{
            link::{Encoded, frame_messages, guard_message},
            testing::keyframe,
        },
        recordings::waiting,
    };

    use super::*;

    #[test]
    fn a_session_is_kept_only_while_the_guard_and_the_companion_agree() {
        let root = std::env::temp_dir().join(format!("midas-keeper-{}", Uuid::new_v4()));
        let (id, state) = (Uuid::new_v4(), Arc::new(AtomicU8::new(NONE)));
        let mut keeper = Keeper::start(&root, id, state.clone()).unwrap();
        assert_eq!(state.load(Ordering::Acquire), PAUSED);
        let picture = frame_messages(&Encoded {
            sequence: 0,
            captured: 0,
            width: 640,
            height: 360,
            keyframe: true,
            data: keyframe(1),
        })
        .unwrap();
        // A window the user's worker cannot look into is in front.
        assert!(keeper.guard(&guard_message(true), false));
        assert!(!keeper.recording());
        assert!(keeper.guard(&guard_message(true), true));
        assert!(keeper.recording() && keeper.needs_keyframe());
        assert_eq!(state.load(Ordering::Acquire), ON);
        assert!(!keeper.guard(&picture[0], true), "a picture is no word");
        keeper.frame(&picture[0]);
        assert!(!keeper.needs_keyframe());
        for _ in 0..14 {
            std::thread::sleep(Duration::from_millis(250));
            keeper.guard(&guard_message(true), true);
        }
        keeper.pause();
        assert_eq!(state.load(Ordering::Acquire), PAUSED);
        drop(keeper);
        assert_eq!(state.load(Ordering::Acquire), NONE);
        let found = waiting(&root, None);
        assert_eq!(found.len(), 1);
        assert!(found[0].done && found[0].id == id);
        assert_eq!(found[0].parts.len(), 1);
        assert!(found[0].parts[0].bytes > 500);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
