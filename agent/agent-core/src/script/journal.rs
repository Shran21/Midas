//! What this device did with each run, kept across connections and restarts. A run is written
//! down before its script starts and is never started again, so a repeated delivery cannot repeat
//! its effects; after an interruption the server asks here what became of it. Only the run's id
//! and its ending are kept, never a parameter, the text or the output.

use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use midas_protocol::script::{Ending, Phase, Refusal, State};
use uuid::Uuid;

use super::Exit;

/// Far longer than the server may still deliver a run.
const KEPT: Duration = Duration::from_secs(60 * 24 * 3600);
/// A full journal refuses new runs instead of forgetting old ones.
const MAX_RUNS: usize = 20_000;

pub struct Journal {
    directory: PathBuf,
    live: Mutex<HashSet<Uuid>>,
}

/// A run written down as started; it counts as running until this is dropped.
pub struct Entry {
    journal: Arc<Journal>,
    run: Uuid,
}

impl Journal {
    pub fn open(directory: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            live: Mutex::default(),
        })
    }

    #[cfg(test)]
    pub(super) fn remove_for_test(&self) {
        std::fs::remove_dir_all(&self.directory).unwrap();
    }

    fn path(&self, run: Uuid) -> PathBuf {
        self.directory.join(run.to_string())
    }

    /// Whether any script still runs, also one a former connection started.
    pub fn busy(&self) -> bool {
        !self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Writes the run down on the disk; fails when it was already there.
    pub fn begin(self: &Arc<Self>, run: Uuid) -> io::Result<Entry> {
        self.prune()?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path(run))?;
        file.sync_all()?;
        sync_directory(&self.directory)?;
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run);
        Ok(Entry {
            journal: self.clone(),
            run,
        })
    }

    fn prune(&self) -> io::Result<()> {
        let now = SystemTime::now();
        let mut kept = 0;
        for entry in std::fs::read_dir(&self.directory)? {
            let entry = entry?;
            let old = entry
                .metadata()?
                .modified()
                .ok()
                .and_then(|at| now.duration_since(at).ok())
                .is_some_and(|age| age > KEPT);
            if old {
                std::fs::remove_file(entry.path())?;
            } else {
                kept += 1;
            }
        }
        if kept >= MAX_RUNS {
            return Err(io::Error::other("the script journal is full"));
        }
        Ok(())
    }

    /// What this device knows of the run. An unreadable journal is an error, not "unknown":
    /// the server takes "unknown" as leave to deliver the run again.
    pub fn state(&self, run: Uuid) -> io::Result<State> {
        let mut state = State {
            run: run.as_bytes().to_vec(),
            ..State::default()
        };
        // Checked first: an entry leaves this set only after its ending is on the disk.
        let live = self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&run);
        if live {
            state.set_phase(Phase::Running);
            return Ok(state);
        }
        let text = match std::fs::read_to_string(self.path(run)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(state),
            Err(error) => return Err(error),
        };
        // Anything but a complete ending means the script started and its end is not known.
        state.set_phase(Phase::Interrupted);
        let Some(line) = text.strip_suffix('\n') else {
            return Ok(state);
        };
        match line.split(' ').collect::<Vec<_>>()[..] {
            ["ended", ending, code, truncated] => {
                let ending = ending
                    .parse::<i32>()
                    .ok()
                    .and_then(|n| Ending::try_from(n).ok());
                if let Some(ending) = ending {
                    state.set_phase(Phase::Ended);
                    state.set_ending(ending);
                    state.exit_code = code.parse().ok();
                    state.truncated = truncated == "true";
                }
            }
            ["refused", refusal] => {
                let refusal = refusal
                    .parse::<i32>()
                    .ok()
                    .and_then(|n| Refusal::try_from(n).ok());
                if let Some(refusal) = refusal {
                    state.set_phase(Phase::Refused);
                    state.set_refusal(refusal);
                }
            }
            _ => {}
        }
        Ok(state)
    }
}

impl Entry {
    fn close(self, line: &str) {
        let written = OpenOptions::new()
            .write(true)
            .open(self.journal.path(self.run))
            .and_then(|mut file| {
                file.write_all(line.as_bytes())?;
                file.sync_all()
            });
        if let Err(error) = written {
            tracing::error!(run = %self.run, %error, "script ending not written down");
        }
    }

    pub fn ended(self, exit: Exit, truncated: bool) {
        let code = exit.code.map_or("-".into(), |code| code.to_string());
        self.close(&format!(
            "ended {} {code} {truncated}\n",
            exit.ending as i32
        ));
    }

    /// The script never started; the run is still spent.
    pub fn refused(self, refusal: Refusal) {
        self.close(&format!("refused {}\n", refusal as i32));
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.journal
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.run);
    }
}

/// On Linux a new file survives a power loss only once its directory is on the disk too.
fn sync_directory(directory: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(directory)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_spent_once_and_its_ending_survives_a_restart() {
        let root = std::env::temp_dir().join(format!("midas-journal-{}", Uuid::new_v4()));
        let open = || Arc::new(Journal::open(root.clone()).unwrap());
        let journal = open();
        let phase = |journal: &Journal, run| journal.state(run).unwrap().phase();
        let [ended, refused, cut, torn] = [(); 4].map(|()| Uuid::new_v4());
        assert_eq!(phase(&journal, ended), Phase::Unknown);

        let entry = journal.begin(ended).unwrap();
        assert!(journal.busy());
        assert_eq!(phase(&journal, ended), Phase::Running);
        let exit = Exit {
            ending: Ending::Exited,
            code: Some(-7),
        };
        entry.ended(exit, true);
        assert!(!journal.busy());
        journal
            .begin(refused)
            .unwrap()
            .refused(Refusal::Interpreter);
        drop(journal.begin(cut).unwrap());
        std::fs::write(root.join(torn.to_string()), "ended 1").unwrap();

        let journal = open();
        for run in [ended, refused, cut, torn] {
            assert!(journal.begin(run).is_err(), "never a second time");
        }
        let state = journal.state(ended).unwrap();
        assert_eq!(
            (
                state.phase(),
                state.ending(),
                state.exit_code,
                state.truncated
            ),
            (Phase::Ended, Ending::Exited, Some(-7), true)
        );
        let state = journal.state(refused).unwrap();
        assert_eq!(
            (state.phase(), state.refusal()),
            (Phase::Refused, Refusal::Interpreter)
        );
        assert_eq!(phase(&journal, cut), Phase::Interrupted);
        assert_eq!(phase(&journal, torn), Phase::Interrupted);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(journal.begin(Uuid::new_v4()).is_err(), "no journal, no run");
    }
}
