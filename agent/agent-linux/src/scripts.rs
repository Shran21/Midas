//! Scripts on Linux run as the agent's own service account, inside the unit's sandbox.

use std::{
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::atomic::AtomicBool,
};

use midas_agent_core::script::{
    Event, Exit, Job, Runner,
    process::{self, Shell, Tree},
};
use midas_protocol::script::Refusal;
use rustix::process::{Pid, Signal, geteuid, kill_process_group};

pub struct Scripts {
    root: PathBuf,
    identity: String,
}

/// The process group the script leads.
struct Group(Pid);

impl Tree for Group {
    fn kill(&self) {
        let _ = kill_process_group(self.0, Signal::KILL);
    }
}

impl Scripts {
    pub fn new(root: PathBuf) -> Self {
        process::sweep(&root);
        Self {
            root,
            identity: account(),
        }
    }
}

/// The account's name from the local user database, or its number.
fn account() -> String {
    let uid = geteuid().as_raw().to_string();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|users| {
            users.lines().find_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                (fields.nth(1)? == uid).then(|| name.to_owned())
            })
        })
        .unwrap_or(uid)
}

fn spawn(mut command: Command) -> io::Result<(Child, Box<dyn Tree>)> {
    let child = command.process_group(0).spawn()?;
    let pid = i32::try_from(child.id())
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::other("no process id"))?;
    Ok((child, Box::new(Group(pid))))
}

/// The interpreter of a language at its fixed place, never looked up through `PATH`.
fn shell(language: &str) -> Option<Shell> {
    let first =
        |paths: &[&'static str]| paths.iter().copied().find(|path| Path::new(path).is_file());
    match language {
        "bash" => {
            let program = first(&["/bin/bash", "/usr/bin/bash"])?;
            Some(Shell {
                extension: "sh",
                prefix: b"",
                command: Box::new(move |file| {
                    let mut command = Command::new(program);
                    command.args(["--noprofile", "--norc"]).arg(file);
                    command
                }),
            })
        }
        "powershell7" => {
            let program = first(&["/opt/microsoft/powershell/7/pwsh", "/usr/bin/pwsh"])?;
            Some(Shell {
                extension: "ps1",
                prefix: b"",
                command: Box::new(move |file| {
                    let mut command = Command::new(program);
                    command
                        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"])
                        .arg(file);
                    command
                }),
            })
        }
        _ => None,
    }
}

impl Runner for Scripts {
    fn identity(&self) -> String {
        self.identity.clone()
    }
    fn run(
        &self,
        job: &Job,
        stop: &AtomicBool,
        event: &(dyn Fn(Event<'_>) + Sync),
    ) -> Result<Exit, Refusal> {
        let shell = shell(job.language.as_str()).ok_or(Refusal::Interpreter)?;
        process::run(&self.root, &shell, &spawn, job, stop, event)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };

    use midas_protocol::script::Ending;
    use midas_remote_auth::script::Language;

    use super::*;

    fn run(body: &str, timeout: Duration, stop: &AtomicBool) -> (Exit, String, String) {
        run_in(Language::Bash, body, timeout, stop).unwrap()
    }

    fn run_in(
        language: Language,
        body: &str,
        timeout: Duration,
        stop: &AtomicBool,
    ) -> Result<(Exit, String, String), Refusal> {
        let root = std::env::temp_dir().join(format!("midas-scripts-{}", uuid::Uuid::new_v4()));
        let scripts = Scripts::new(root.clone());
        assert!(!scripts.identity().is_empty());
        let job = Job {
            run: uuid::Uuid::new_v4(),
            language,
            body: body.into(),
            parameters: vec![("Name".into(), "árvíz $(id) \"x\"".into())],
            timeout,
        };
        let seen = Mutex::new((Vec::new(), Vec::new()));
        let exit = scripts.run(&job, stop, &|event| {
            if let Event::Output { error, data } = event {
                let mut seen = seen.lock().unwrap();
                let part = if error { &mut seen.1 } else { &mut seen.0 };
                part.extend_from_slice(data);
            }
        })?;
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            0,
            "nothing stays"
        );
        std::fs::remove_dir_all(&root).unwrap();
        let (output, errors) = seen.into_inner().unwrap();
        Ok((
            exit,
            String::from_utf8(output).unwrap(),
            String::from_utf8(errors).unwrap(),
        ))
    }

    #[test]
    fn a_script_gets_its_parameters_and_returns_its_output_and_code() {
        let (exit, output, errors) = run(
            "printf '%s' \"$MIDAS_PARAM_Name\"; echo gond >&2; exit 7",
            Duration::from_secs(20),
            &AtomicBool::new(false),
        );
        assert_eq!((exit.ending, exit.code), (Ending::Exited, Some(7)));
        // The value arrives as it is, never evaluated by the shell.
        assert_eq!(output, "árvíz $(id) \"x\"");
        assert_eq!(errors, "gond\n");
    }

    #[test]
    fn powershell_7_runs_where_it_is_installed() {
        let (exit, output, errors) = match run_in(
            Language::Powershell7,
            "Write-Output $env:MIDAS_PARAM_Name; exit 7",
            Duration::from_secs(60),
            &AtomicBool::new(false),
        ) {
            Ok(outcome) => outcome,
            Err(refusal) => {
                assert_eq!(refusal, Refusal::Interpreter);
                println!("skipped: PowerShell 7 is not installed");
                return;
            }
        };
        assert_eq!(exit.code, Some(7), "{errors}");
        assert_eq!(output.trim_end(), "árvíz $(id) \"x\"");
    }

    #[test]
    fn a_script_ends_with_everything_it_started() {
        let started = Instant::now();
        let (exit, output, _) = run(
            "sleep 300 & echo $!; wait",
            Duration::from_secs(1),
            &AtomicBool::new(false),
        );
        assert_eq!((exit.ending, exit.code), (Ending::TimedOut, None));
        assert!(started.elapsed() < Duration::from_secs(20));
        let child = Path::new("/proc").join(output.trim());
        for _ in 0..100 {
            // A killed child of init may stay visible as a zombie for a moment.
            if !child.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let state = std::fs::read_to_string(child.join("stat")).unwrap_or_default();
        assert!(state.is_empty() || state.contains(") Z "), "{state}");
    }

    #[test]
    fn a_request_to_stop_ends_the_script() {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                stop.store(true, Ordering::Release);
            });
            let (exit, ..) = run("sleep 300", Duration::from_secs(60), &stop);
            assert_eq!(exit.ending, Ending::Cancelled);
        });
    }
}
