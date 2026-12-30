//! Interactive shells in a pseudo terminal: as the agent's own account inside the unit's sandbox,
//! or as root through a helper systemd starts for one terminal. The helper's socket is off until
//! an administrator of the device enables it.

use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::{fs::FileTypeExt, net::UnixStream, process::ExitStatusExt},
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use midas_agent_core::terminal::{Console, Consoles, Control, Offer};
use midas_protocol::{
    terminal::{PIECE, Refusal, Size},
    tools::Scope,
};
use midas_remote_auth::{
    script::Language,
    terminal::{Program, RunAs},
};
use rustix::{
    fs::{Mode, OFlags},
    process::{Pid, Signal, kill_process},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
};

const SOCKET: &str = "/run/midas-terminal.sock";
/// Gives the shell its own session with the pseudo terminal as the controlling one.
const SETSID: &str = "/usr/bin/setsid";
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const START: Duration = Duration::from_secs(10);
const DRAIN: Duration = Duration::from_secs(3);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn failed(error: io::Error) -> Refusal {
    tracing::warn!(%error, "terminal could not be opened");
    Refusal::Failed
}

/// A shell at its fixed place, never looked up through `PATH`.
fn shell(shell: Language) -> Option<(&'static str, &'static [&'static str])> {
    let (places, arguments): (&[_], &[_]) = match shell {
        Language::Bash => (&["/bin/bash", "/usr/bin/bash"], &["--login"]),
        Language::Powershell7 => (
            &["/opt/microsoft/powershell/7/pwsh", "/usr/bin/pwsh"],
            &["-NoLogo", "-NoProfile"],
        ),
        Language::Powershell51 | Language::Cmd => return None,
    };
    places
        .iter()
        .find(|place| Path::new(place).is_file())
        .map(|place| (*place, arguments))
}

fn winsize(size: Size) -> Winsize {
    Winsize {
        ws_col: size.columns,
        ws_row: size.rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Name and home of the account this process runs as.
fn account() -> (String, String) {
    let uid = rustix::process::geteuid().as_raw().to_string();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|users| {
            users.lines().find_map(|line| {
                let fields: Vec<&str> = line.split(':').collect();
                (fields.len() >= 6 && fields[2] == uid)
                    .then(|| (fields[0].to_owned(), fields[5].to_owned()))
            })
        })
        .unwrap_or_else(|| (uid, "/".into()))
}

struct Held {
    terminal: OwnedFd,
    child: Child,
    session: i32,
}

/// The processes of a session, read from `/proc/<pid>/stat`.
fn members(session: i32) -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            // The name in parentheses may hold anything, also a parenthesis.
            let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
            (fields.nth(3)?.parse() == Ok(session)).then_some(pid)
        })
        .collect()
}

impl Control for Held {
    fn resize(&self, size: Size) -> io::Result<()> {
        Ok(tcsetwinsize(&self.terminal, winsize(size))?)
    }

    fn exited(&mut self) -> io::Result<Option<Option<i32>>> {
        Ok(self
            .child
            .try_wait()?
            .map(|status| status.code().or(status.signal().map(|signal| 128 + signal))))
    }

    fn finish(&mut self) {
        // Jobs have process groups of their own but share the session; one may be starting another.
        for _ in 0..10 {
            let members = members(self.session);
            let running = members
                .iter()
                .filter_map(|pid| Pid::from_raw(*pid))
                .filter(|pid| kill_process(*pid, Signal::KILL).is_ok())
                .count();
            let _ = self.child.try_wait();
            if running == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Starts a shell, or the tools, as the account this process runs as.
fn open(program: Program, size: Size) -> io::Result<Console> {
    let wanted = match program {
        Program::Shell(shell) => shell,
        Program::Tools(scope) => return crate::tools::open(scope),
    };
    let (program, arguments) =
        shell(wanted).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let terminal = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
    grantpt(&terminal)?;
    unlockpt(&terminal)?;
    tcsetwinsize(&terminal, winsize(size))?;
    let name = ptsname(&terminal, Vec::new())?;
    let line = rustix::fs::open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let (user, home) = account();
    let directory = if Path::new(&home).is_dir() {
        home.as_str()
    } else {
        "/"
    };
    let mut command = Command::new(SETSID);
    command
        .args(["--ctty", program])
        .args(arguments)
        .env_clear()
        .envs([
            ("PATH", PATH),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
            ("HOME", home.as_str()),
            ("USER", user.as_str()),
            ("LOGNAME", user.as_str()),
            ("SHELL", program),
        ])
        .current_dir(directory)
        .stdin(Stdio::from(line.try_clone()?))
        .stdout(Stdio::from(line.try_clone()?))
        .stderr(Stdio::from(line));
    let child = command.spawn()?;
    // The command holds the shell's end; its output would never end.
    drop(command);
    let session = i32::try_from(child.id()).map_err(io::Error::other)?;
    let copy = || io::Result::Ok(File::from(terminal.as_fd().try_clone_to_owned()?));
    Ok(Console {
        output: Box::new(copy()?),
        input: Box::new(copy()?),
        control: Box::new(Held {
            session,
            child,
            terminal,
        }),
    })
}

pub struct Terminals {
    identity: String,
    /// Whether it offers the tools instead of shells.
    tools: bool,
    socket: &'static Path,
}

impl Terminals {
    pub fn new(tools: bool) -> Self {
        Self {
            identity: account().0,
            tools,
            socket: Path::new(SOCKET),
        }
    }
}

impl Consoles for Terminals {
    fn offers(&self) -> Vec<Offer> {
        let helper = std::fs::metadata(self.socket).is_ok_and(|file| file.file_type().is_socket());
        let programs: Vec<Program> = if self.tools {
            vec![Program::Tools(Scope::ALL)]
        } else {
            [Language::Bash, Language::Powershell7]
                .into_iter()
                .filter(|language| shell(*language).is_some())
                .map(Program::Shell)
                .collect()
        };
        programs
            .into_iter()
            .flat_map(|program| {
                let offer = |run_as, identity: &str| Offer {
                    program,
                    run_as,
                    identity: identity.into(),
                };
                let mut offers = vec![offer(RunAs::Service, &self.identity)];
                if helper {
                    offers.push(offer(RunAs::Root, "root"));
                }
                offers
            })
            .collect()
    }

    fn open(&self, offer: &Offer, size: Size) -> Result<Console, Refusal> {
        match offer.run_as {
            RunAs::Service => open(offer.program, size).map_err(failed),
            RunAs::Root => UnixStream::connect(self.socket)
                .and_then(|stream| through(stream, offer.program, size))
                .map_err(failed),
            RunAs::User => Err(Refusal::Unavailable),
        }
    }
}

/// Messages between the agent and the helper: a kind, a length and the content.
mod frame {
    use super::*;

    pub const HELLO: u8 = b'h';
    pub const INPUT: u8 = b'i';
    pub const RESIZE: u8 = b'r';
    pub const STARTED: u8 = b's';
    pub const OUTPUT: u8 = b'o';
    pub const EXIT: u8 = b'x';

    pub fn write(to: &mut impl Write, kind: u8, content: &[u8]) -> io::Result<()> {
        let length = u32::try_from(content.len()).map_err(io::Error::other)?;
        let mut message = Vec::with_capacity(5 + content.len());
        message.push(kind);
        message.extend_from_slice(&length.to_be_bytes());
        message.extend_from_slice(content);
        to.write_all(&message)?;
        to.flush()
    }

    pub fn read(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
        let mut head = [0; 5];
        from.read_exact(&mut head)?;
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if length > 64 * 1024 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let mut content = vec![0; length];
        from.read_exact(&mut content)?;
        Ok((head[0], content))
    }

    pub fn size(size: Size) -> [u8; 4] {
        let (columns, rows) = (size.columns.to_be_bytes(), size.rows.to_be_bytes());
        [columns[0], columns[1], rows[0], rows[1]]
    }

    pub fn sized(content: &[u8]) -> Option<Size> {
        let [a, b, c, d] = *<&[u8; 4]>::try_from(content).ok()?;
        Size::new(
            u16::from_be_bytes([a, b]).into(),
            u16::from_be_bytes([c, d]).into(),
        )
    }
}

/// `None` until the helper's shell ended or the helper went away.
type Exit = Arc<Mutex<Option<Option<i32>>>>;

struct Printed {
    stream: UnixStream,
    left: Vec<u8>,
    exit: Exit,
}
struct Typed(Arc<Mutex<UnixStream>>);
struct Remote {
    stream: Arc<Mutex<UnixStream>>,
    /// Closes the connection also while a write waits.
    closing: UnixStream,
    exit: Exit,
}

impl Read for Printed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.left.is_empty() {
            match frame::read(&mut self.stream) {
                Ok((frame::OUTPUT, data)) => self.left = data,
                Ok((frame::EXIT, code)) => {
                    let code = <[u8; 4]>::try_from(code).ok().map(i32::from_be_bytes);
                    *lock(&self.exit) = Some(code);
                    return Ok(0);
                }
                _ => {
                    lock(&self.exit).get_or_insert(None);
                    return Ok(0);
                }
            }
        }
        let length = buffer.len().min(self.left.len());
        buffer[..length].copy_from_slice(&self.left[..length]);
        self.left.drain(..length);
        Ok(length)
    }
}

impl Write for Typed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let length = data.len().min(PIECE);
        frame::write(&mut *lock(&self.0), frame::INPUT, &data[..length])?;
        Ok(length)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Control for Remote {
    fn resize(&self, size: Size) -> io::Result<()> {
        frame::write(&mut *lock(&self.stream), frame::RESIZE, &frame::size(size))
    }
    fn exited(&mut self) -> io::Result<Option<Option<i32>>> {
        Ok(*lock(&self.exit))
    }
    fn finish(&mut self) {
        let _ = self.closing.shutdown(std::net::Shutdown::Both);
    }
}

/// A root shell, or root's tools, through the helper on the other end of `stream`.
fn through(mut stream: UnixStream, program: Program, size: Size) -> io::Result<Console> {
    let mut hello = frame::size(size).to_vec();
    hello.extend_from_slice(program.name().as_bytes());
    frame::write(&mut stream, frame::HELLO, &hello)?;
    stream.set_read_timeout(Some(START))?;
    if frame::read(&mut stream)?.0 != frame::STARTED {
        return Err(io::Error::other("the helper refused the terminal"));
    }
    stream.set_read_timeout(None)?;
    let exit = Exit::default();
    let writing = Arc::new(Mutex::new(stream.try_clone()?));
    Ok(Console {
        output: Box::new(Printed {
            stream: stream.try_clone()?,
            left: Vec::new(),
            exit: exit.clone(),
        }),
        input: Box::new(Typed(writing.clone())),
        control: Box::new(Remote {
            stream: writing,
            closing: stream,
            exit,
        }),
    })
}

/// The helper: one terminal between its two streams. When it returns, systemd ends whatever the
/// shell left behind, also what detached itself.
pub fn help(config: &Path) -> Result<(), String> {
    let config =
        crate::updates::trusted(config).ok_or("the agent's configuration is not root's alone")?;
    let allowed = |program| match program {
        Program::Shell(_) => config.terminal,
        Program::Tools(_) => config.tools,
    };
    serve(io::stdin(), io::stdout(), allowed).map_err(|error| error.to_string())
}

fn serve(
    mut from: impl Read + Send + 'static,
    mut to: impl Write + Send + 'static,
    allowed: impl Fn(Program) -> bool,
) -> io::Result<()> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let (kind, hello) = frame::read(&mut from)?;
    if kind != frame::HELLO || hello.len() < 4 {
        return Err(invalid());
    }
    let (size, name) = hello.split_at(4);
    let size = frame::sized(size).ok_or_else(invalid)?;
    let wanted = std::str::from_utf8(name)
        .ok()
        .and_then(Program::parse)
        .ok_or_else(invalid)?;
    if !allowed(wanted) {
        return Err(io::Error::other("it is off in the agent's configuration"));
    }
    let Console {
        mut output,
        mut input,
        mut control,
    } = open(wanted, size)?;
    frame::write(&mut to, frame::STARTED, b"")?;
    let to = Arc::new(Mutex::new(to));
    let gone = Arc::new(AtomicBool::new(false));
    let (sizes, resized) = mpsc::channel();
    let closed = gone.clone();
    std::thread::spawn(move || {
        while let Ok((kind, content)) = frame::read(&mut from) {
            let done = match kind {
                frame::INPUT => input.write_all(&content).is_ok(),
                frame::RESIZE => {
                    frame::sized(&content).is_some_and(|size| sizes.send(size).is_ok())
                }
                _ => false,
            };
            if !done {
                break;
            }
        }
        closed.store(true, Ordering::Release);
    });
    let (printed, closed) = (to.clone(), gone.clone());
    let reader = std::thread::spawn(move || {
        let mut block = vec![0; PIECE];
        while let Ok(length @ 1..) = output.read(&mut block) {
            if frame::write(&mut *lock(&printed), frame::OUTPUT, &block[..length]).is_err() {
                closed.store(true, Ordering::Release);
                return;
            }
        }
    });
    let code = loop {
        if let Some(code) = control.exited()? {
            break code;
        }
        if gone.load(Ordering::Acquire) {
            control.finish();
            return Ok(());
        }
        if let Some(size) = resized.try_iter().last() {
            let _ = control.resize(size);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    control.finish();
    let until = Instant::now() + DRAIN;
    while !reader.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    frame::write(
        &mut *lock(&to),
        frame::EXIT,
        &code.unwrap_or(-1).to_be_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        columns: 120,
        rows: 30,
    };
    const TIME: Duration = Duration::from_secs(30);
    const BASH: Program = Program::Shell(Language::Bash);

    /// Reads until the text shows; what was read so far is returned.
    fn shows(output: &mut dyn Read, expected: &str) -> String {
        let mut seen = String::new();
        let mut block = [0; 4096];
        while !seen.contains(expected) {
            let length = output.read(&mut block).unwrap_or(0);
            assert!(length > 0, "{expected:?} is not in {seen:?}");
            seen.push_str(&String::from_utf8_lossy(&block[..length]));
        }
        seen
    }

    fn exit(control: &mut dyn Control) -> Option<i32> {
        let until = Instant::now() + TIME;
        loop {
            if let Some(code) = control.exited().unwrap() {
                return code;
            }
            assert!(Instant::now() < until, "the shell did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn talk(mut console: Console) {
        console.input.write_all(b"echo $((6*7000))\n").unwrap();
        shows(&mut *console.output, "42000");
        console
            .control
            .resize(Size {
                columns: 101,
                rows: 40,
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        console.input.write_all(b"stty size\n").unwrap();
        shows(&mut *console.output, "40 101");
        // A job in the background ends with the shell.
        console
            .input
            .write_all(b"sleep 300 & echo job:$!:\n")
            .unwrap();
        let mut seen = String::new();
        let job = loop {
            seen.push_str(&shows(&mut *console.output, "\n"));
            if let Some(pid) = seen
                .split("job:")
                .find_map(|rest| rest.split_once(':')?.0.parse::<i32>().ok())
            {
                break pid;
            }
        };
        console.input.write_all(b"exit 9\n").unwrap();
        let mut rest = Vec::new();
        let mut output = console.output;
        let reader = std::thread::spawn(move || {
            let _ = output.read_to_end(&mut rest);
        });
        assert_eq!(exit(&mut *console.control), Some(9));
        console.control.finish();
        reader.join().unwrap();
        let until = Instant::now() + TIME;
        while std::fs::read_to_string(format!("/proc/{job}/stat"))
            .is_ok_and(|stat| !stat.contains(") Z"))
        {
            assert!(Instant::now() < until, "a job outlived its terminal");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_shell_talks_back_resizes_and_ends_with_its_jobs() {
        talk(open(BASH, SIZE).unwrap());
    }

    #[test]
    fn the_helper_carries_the_same_terminal() {
        let (agent, helper) = UnixStream::pair().unwrap();
        let serving = std::thread::spawn(move || {
            serve(helper.try_clone().unwrap(), helper, |_| true).unwrap()
        });
        talk(through(agent, BASH, SIZE).unwrap());
        serving.join().unwrap();
    }

    #[test]
    fn closing_ends_a_busy_shell_behind_the_helper() {
        let (agent, helper) = UnixStream::pair().unwrap();
        let serving = std::thread::spawn(move || {
            serve(helper.try_clone().unwrap(), helper, |_| true).unwrap()
        });
        let mut console = through(agent, BASH, SIZE).unwrap();
        console.input.write_all(b"yes\n").unwrap();
        shows(&mut *console.output, "y\r\ny");
        console.control.finish();
        serving.join().unwrap();
    }

    #[test]
    fn the_helper_opens_only_what_is_turned_on() {
        for program in [BASH, Program::parse("tools.r").unwrap()] {
            let mut hello = frame::size(SIZE).to_vec();
            hello.extend_from_slice(program.name().as_bytes());
            let mut message = Vec::new();
            frame::write(&mut message, frame::HELLO, &hello).unwrap();
            let from = io::Cursor::new(message);
            assert!(serve(from, io::sink(), |wanted| wanted != program).is_err());
        }
    }

    #[test]
    fn the_helper_understands_nothing_else() {
        for hello in [&b""[..], b"\0\x50\0\x19zsh", b"\0\0\0\0bash"] {
            let mut message = Vec::new();
            frame::write(&mut message, frame::HELLO, hello).unwrap();
            assert!(serve(io::Cursor::new(message), io::sink(), |_| true).is_err());
        }
    }
}
