//! Running a checked script as a process: its text goes into a private directory that is removed
//! afterwards, its parameters into the environment, and everything it started ends with it.

use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use midas_protocol::script::{Ending, Refusal};

use super::{Event, Exit, Job};

const POLL: Duration = Duration::from_millis(20);
/// After the script itself ended, a program it left behind may hold its output open this long.
const DRAIN: Duration = Duration::from_secs(2);
/// A program that was just ended still holds its working directory for a moment on Windows.
const RELEASE: Duration = Duration::from_secs(5);
const BLOCK: usize = 16 * 1024;

/// Every process the script started, itself included.
pub trait Tree: Send + Sync {
    fn kill(&self);
}

/// How a platform runs one language.
pub struct Shell {
    /// Extension of the script's file, without the dot.
    pub extension: &'static str,
    /// Written before the text, such as a byte order mark.
    pub prefix: &'static [u8],
    /// The command that runs the file at the given path.
    pub command: Box<dyn Fn(&Path) -> Command + Send + Sync>,
}

/// The environment name of a parameter.
pub fn variable(name: &str) -> String {
    format!("MIDAS_PARAM_{name}")
}

/// A run's own directory, removed with everything in it when the run ends.
struct Workplace(PathBuf);

impl Workplace {
    fn new(root: &Path, job: &Job) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let path = root.join(job.run.to_string());
        // Fails when it exists: a run never shares a directory.
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Workplace {
    fn drop(&mut self) {
        let until = Instant::now() + RELEASE;
        while let Err(error) = std::fs::remove_dir_all(&self.0) {
            if error.kind() == io::ErrorKind::NotFound {
                return;
            }
            if Instant::now() >= until {
                tracing::warn!(%error, "script directory not removed");
                return;
            }
            std::thread::sleep(POLL);
        }
    }
}

/// Removes what an agent that stopped in the middle of a run left behind.
pub fn sweep(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

pub fn run(
    root: &Path,
    shell: &Shell,
    spawn: &dyn Fn(Command) -> io::Result<(Child, Box<dyn Tree>)>,
    job: &Job,
    stop: &AtomicBool,
    event: &(dyn Fn(Event<'_>) + Sync),
) -> Result<Exit, Refusal> {
    let failed = |error: io::Error| {
        tracing::warn!(%error, "script could not be started");
        Refusal::Failed
    };
    let workplace = Workplace::new(root, job).map_err(failed)?;
    let file = workplace.0.join(format!("script.{}", shell.extension));
    std::fs::write(&file, [shell.prefix, job.body.as_bytes()].concat()).map_err(failed)?;
    let mut command = (shell.command)(&file);
    command
        .current_dir(&workplace.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in &job.parameters {
        command.env(variable(name), value);
    }
    let started = Instant::now();
    let (mut child, tree) = spawn(command).map_err(failed)?;
    event(Event::Started);
    let output = child.stdout.take();
    let errors = child.stderr.take();
    let open = AtomicBool::new(true);
    let exit = std::thread::scope(|scope| {
        let output = scope.spawn(|| forward(output, false, event, &open));
        let errors = scope.spawn(|| forward(errors, true, event, &open));
        let exit = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    break Exit {
                        ending: Ending::Exited,
                        code: status.code(),
                    };
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "script process lost");
                    break Exit {
                        ending: Ending::Lost,
                        code: None,
                    };
                }
            }
            let ending = if stop.load(Ordering::Acquire) {
                Ending::Cancelled
            } else if started.elapsed() >= job.timeout {
                Ending::TimedOut
            } else {
                std::thread::sleep(POLL);
                continue;
            };
            tree.kill();
            let _ = child.wait();
            break Exit { ending, code: None };
        };
        // What the script wrote last is still on its way.
        let until = Instant::now() + DRAIN;
        while Instant::now() < until && !(output.is_finished() && errors.is_finished()) {
            std::thread::sleep(POLL);
        }
        open.store(false, Ordering::Release);
        // A background program of the script ends here too, and closes the pipes.
        tree.kill();
        exit
    });
    Ok(exit)
}

fn forward(
    source: Option<impl Read>,
    error: bool,
    event: &(dyn Fn(Event<'_>) + Sync),
    open: &AtomicBool,
) {
    let Some(mut source) = source else { return };
    let mut block = vec![0; BLOCK];
    loop {
        match source.read(&mut block) {
            Ok(0) => return,
            Ok(length) if open.load(Ordering::Acquire) => event(Event::Output {
                error,
                data: &block[..length],
            }),
            Ok(_) => {}
            Err(failure) if failure.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_folder_still_held_for_a_moment_is_removed_all_the_same() {
        let path = std::env::temp_dir().join(format!("midas-workplace-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        let file = path.join("script.cmd");
        std::fs::write(&file, "secret").unwrap();
        // Nobody may delete the file while this handle is open.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        drop(Workplace(path.clone()));
        assert!(!path.exists());
        release.join().unwrap();
    }
}
