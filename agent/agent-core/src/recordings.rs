//! Recordings wait in the agent's protected folder until the session is over and the server has
//! taken them. A recording cut off by a power failure is still offered, as far as it got.

use std::{
    fs, io,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{media::recording::Out, quiet::Quiet};
use midas_protocol::{
    Body,
    recording::{self as wire, PIECE},
};
use tokio::sync::mpsc;

/// The most one session may keep, and all that wait together.
const ONE: u64 = 1024 * 1024 * 1024;
const TOGETHER: u64 = 4 * ONE;
pub const PARTS: usize = 500;
const LIST: &str = "recording.json";

/// One film of a recording; a pause or another screen size starts the next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Its place in the session, in milliseconds.
    pub after: u64,
    /// Unknown when the recording was cut off.
    pub length: Option<u64>,
    pub width: u16,
    pub height: u16,
    pub bytes: u64,
    pub sha256: Option<[u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    /// The request of the session.
    pub id: Uuid,
    /// Unix seconds.
    pub started: u64,
    pub parts: Vec<Part>,
    pub done: bool,
}

fn name(part: usize) -> String {
    format!("{part:03}.mp4")
}

fn folder(root: &Path, id: Uuid) -> PathBuf {
    root.join(id.to_string())
}

fn size(folder: &Path) -> u64 {
    fs::read_dir(folder).map_or(0, |entries| {
        entries
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .map(|about| about.len())
            .sum()
    })
}

/// Writes one session's recording.
pub struct Writer {
    folder: PathBuf,
    recording: Recording,
    open: Option<(fs::File, Sha256)>,
    written: u64,
    limit: u64,
}

impl Writer {
    /// `root` is a folder only administrators can open.
    pub fn create(root: &Path, id: Uuid) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let waiting: u64 = fs::read_dir(root)?
            .flatten()
            .map(|entry| size(&entry.path()))
            .sum();
        let folder = folder(root, id);
        fs::create_dir(&folder)?;
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let writer = Self {
            folder,
            recording: Recording {
                id,
                started,
                parts: Vec::new(),
                done: false,
            },
            open: None,
            written: 0,
            limit: ONE.min(TOGETHER.saturating_sub(waiting)),
        };
        writer.list()?;
        Ok(writer)
    }

    fn list(&self) -> io::Result<()> {
        let new = self.folder.join("recording.new");
        let mut file = fs::File::create(&new)?;
        file.write_all(&serde_json::to_vec(&self.recording)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(new, self.folder.join(LIST))
    }

    /// An error means that nothing more can be kept.
    pub fn write(&mut self, out: Out) -> io::Result<()> {
        match out {
            Out::Begin {
                after,
                width,
                height,
            } => {
                let part = self.recording.parts.len();
                if part >= PARTS {
                    return Err(io::Error::other("too many parts"));
                }
                let file = fs::File::create_new(self.folder.join(name(part)))?;
                self.open = Some((file, Sha256::new()));
                self.recording.parts.push(Part {
                    after: after.as_millis() as u64,
                    length: None,
                    width,
                    height,
                    bytes: 0,
                    sha256: None,
                });
                self.list()
            }
            Out::Data(data) => {
                self.written += data.len() as u64;
                if self.written > self.limit {
                    return Err(io::Error::other("no more room for recordings"));
                }
                let (Some((file, hash)), Some(part)) =
                    (&mut self.open, self.recording.parts.last_mut())
                else {
                    return Ok(());
                };
                file.write_all(&data)?;
                hash.update(&data);
                part.bytes += data.len() as u64;
                Ok(())
            }
            Out::End { length } => {
                let (Some((file, hash)), Some(part)) =
                    (self.open.take(), self.recording.parts.last_mut())
                else {
                    return Ok(());
                };
                file.sync_all()?;
                part.length = Some(length.as_millis() as u64);
                part.sha256 = Some(hash.finalize().into());
                self.list()
            }
        }
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.recording.done = true;
        self.list()
    }
}

/// The recordings that wait for the server. `running` is the session of now, if any.
pub fn waiting(root: &Path, running: Option<Uuid>) -> Vec<Recording> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<Recording> = entries
        .flatten()
        .filter_map(|entry| {
            let id = Uuid::parse_str(entry.file_name().to_str()?).ok()?;
            if Some(id) == running {
                return None;
            }
            let mut recording: Recording =
                serde_json::from_slice(&fs::read(entry.path().join(LIST)).ok()?).ok()?;
            if recording.id != id || recording.parts.len() > PARTS {
                return None;
            }
            for (index, part) in recording.parts.iter_mut().enumerate() {
                if part.sha256.is_none() {
                    // Cut off: what reached the disk is what there is.
                    let data = fs::read(entry.path().join(name(index))).ok()?;
                    part.bytes = data.len() as u64;
                    part.sha256 = Some(Sha256::digest(&data).into());
                }
            }
            Some(recording)
        })
        .collect();
    found.sort_by_key(|recording| recording.started);
    found
}

/// A piece of a part, at most `limit` bytes.
pub fn read(root: &Path, id: Uuid, part: usize, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(folder(root, id).join(name(part)))?;
    file.seek(SeekFrom::Start(offset))?;
    let mut data = Vec::new();
    file.take(limit as u64).read_to_end(&mut data)?;
    Ok(data)
}

/// The server has it, or does not want it.
pub fn remove(root: &Path, id: Uuid) -> io::Result<()> {
    fs::remove_dir_all(folder(root, id))
}

/// Hands what waits to the server, one recording at a time and never while somebody is helped.
#[derive(Clone)]
pub struct Waiting {
    pub root: PathBuf,
    pub quiet: Quiet,
}

pub(crate) struct Upload {
    waiting: Waiting,
    out: mpsc::Sender<Body>,
    /// The recording the server was told of last; it stays until the server settles it.
    offered: Option<Uuid>,
    /// Asked for while somebody was being helped.
    postponed: Option<wire::Want>,
}

impl Recording {
    fn offer(&self) -> Body {
        Body::RecordingOffer(wire::Offer {
            recording: self.id.as_bytes().to_vec(),
            parts: self
                .parts
                .iter()
                .map(|part| wire::Part {
                    after: part.after,
                    length: part.length,
                    width: part.width.into(),
                    height: part.height.into(),
                    bytes: part.bytes,
                    sha256: part.sha256.unwrap_or_default().to_vec(),
                })
                .collect(),
            done: self.done,
        })
    }
}

impl Upload {
    pub fn new(waiting: Waiting, out: mpsc::Sender<Body>) -> Self {
        Self {
            waiting,
            out,
            offered: None,
            postponed: None,
        }
    }

    /// Goes on with what was put off, or offers the next recording.
    pub fn tick(&mut self) {
        if self.waiting.quiet.busy() {
            return;
        }
        if let Some(want) = self.postponed.take() {
            return self.wanted(want);
        }
        if self.offered.is_some() {
            return;
        }
        // Looking is cheap; reading what was cut off may not be, so it does not happen here.
        let (root, out) = (self.waiting.root.clone(), self.out.clone());
        if fs::read_dir(&root).is_ok_and(|mut entries| entries.next().is_some()) {
            tokio::task::spawn_blocking(move || {
                if let Some(first) = waiting(&root, None).first() {
                    let _ = out.blocking_send(first.offer());
                }
            });
        }
    }

    pub fn wanted(&mut self, want: wire::Want) {
        let Ok(id) = Uuid::from_slice(&want.recording) else {
            return;
        };
        self.offered = Some(id);
        if self.waiting.quiet.busy() {
            self.postponed = Some(want);
            return;
        }
        let (root, out) = (self.waiting.root.clone(), self.out.clone());
        tokio::task::spawn_blocking(move || {
            match read(&root, id, want.part as usize, want.offset, PIECE) {
                Ok(data) => {
                    let _ = out.blocking_send(Body::RecordingPiece(wire::Piece {
                        recording: want.recording,
                        part: want.part,
                        offset: want.offset,
                        data,
                    }));
                }
                Err(error) => tracing::warn!(%error, "a recording could not be read"),
            }
        });
    }

    pub fn settled(&mut self, settled: &wire::Settled) {
        let Ok(id) = Uuid::from_slice(&settled.recording) else {
            return;
        };
        self.offered = None;
        self.postponed = None;
        if let Err(error) = remove(&self.waiting.root, id) {
            tracing::warn!(%error, "a recording could not be removed");
        }
        self.tick();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_recording_waits_whole_or_cut_off_until_it_is_removed() {
        let root = std::env::temp_dir().join(format!("midas-recordings-{}", Uuid::new_v4()));
        let begin = |after| Out::Begin {
            after: Duration::from_secs(after),
            width: 640,
            height: 360,
        };
        let end = Out::End {
            length: Duration::from_secs(9),
        };
        let (whole, cut) = (Uuid::new_v4(), Uuid::new_v4());
        let mut writer = Writer::create(&root, whole).unwrap();
        for out in [
            begin(1),
            Out::Data(b"film".to_vec()),
            Out::Data(b" one".to_vec()),
            end,
        ] {
            writer.write(out).unwrap();
        }
        writer.finish().unwrap();
        let mut writer = Writer::create(&root, cut).unwrap();
        writer.write(begin(2)).unwrap();
        writer.write(Out::Data(b"half".to_vec())).unwrap();
        drop(writer);
        assert!(Writer::create(&root, cut).is_err(), "never written twice");
        fs::create_dir(root.join("something else")).unwrap();

        assert_eq!(waiting(&root, Some(cut)).len(), 1);
        let found = waiting(&root, None);
        assert_eq!(found.len(), 2);
        let first = found.iter().find(|one| one.id == whole).unwrap();
        assert!(first.done);
        assert_eq!(first.parts[0].length, Some(9000));
        assert_eq!(
            first.parts[0].sha256,
            Some(Sha256::digest(b"film one").into())
        );
        assert_eq!(read(&root, whole, 0, 5, 2).unwrap(), b"on");
        let second = found.iter().find(|one| one.id == cut).unwrap();
        assert!(!second.done);
        assert_eq!((second.parts[0].bytes, second.parts[0].length), (4, None));
        remove(&root, whole).unwrap();
        assert_eq!(waiting(&root, None).len(), 1);

        let mut writer = Writer::create(&root, Uuid::new_v4()).unwrap();
        writer.limit = 3;
        writer.write(begin(0)).unwrap();
        assert!(writer.write(Out::Data(b"more".to_vec())).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
