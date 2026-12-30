//! Whatever is removed here lies in a folder the test itself made. Which paths and processes are
//! refused is asked from the deciding functions, which do nothing.

use std::time::{Duration, Instant};

use midas_protocol::tools::{read_reply, request_bytes};

use super::*;

struct Fake;
impl System for Fake {
    fn services(&self) -> Answer<Vec<Service>> {
        Ok((0..900)
            .map(|index| Service {
                name: format!("service-{index:04}"),
                label: format!("Szolgáltatás {index:04}"),
                state: "running".into(),
                automatic: true,
            })
            .collect())
    }
    fn service(&self, name: &str, _: Action) -> Answer<()> {
        if name == "midas" {
            Err(Problem::Protected)
        } else {
            Ok(())
        }
    }
}

struct Trial {
    console: Console,
    frames: Frames,
    folder: PathBuf,
}

impl Trial {
    fn new(letters: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("midas-tools-{}", Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let scope = Scope::parse(letters).unwrap();
        Self {
            console: open(scope, Box::new(|| Ok(Box::new(Fake)))).unwrap(),
            frames: Frames::default(),
            folder,
        }
    }
    fn path(&self, name: &str) -> String {
        text(&self.folder.join(name)).unwrap()
    }
    fn send(&mut self, message: &Message<Request>) {
        self.console
            .input
            .write_all(&framed(&request_bytes(message)))
            .unwrap();
    }
    fn next(&mut self) -> Message<Reply> {
        let mut block = [0; 4096];
        loop {
            if let Some(message) = self.frames.take().unwrap() {
                return read_reply(&message).unwrap();
            }
            let length = self.console.output.read(&mut block).unwrap();
            assert!(length > 0, "the session ended");
            self.frames.add(&block[..length]);
        }
    }
    fn ask(&mut self, request: Request) -> Reply {
        self.send(&Message::Control(request));
        match self.next() {
            Message::Control(reply) => reply,
            Message::Data(data) => panic!("{data:?}"),
        }
    }
    fn fails(&mut self, request: Request) -> Problem {
        match self.ask(request) {
            Reply::Failed { problem, .. } => problem,
            other => panic!("{other:?}"),
        }
    }
    fn upload(&mut self, name: &str, content: &[u8], overwrite: bool) -> Reply {
        let ready = self.ask(Request::Upload {
            id: 9,
            folder: text(&self.folder).unwrap(),
            name: name.into(),
            size: content.len() as u64,
            overwrite,
        });
        if ready != (Reply::Ready { id: 9 }) {
            return ready;
        }
        for (index, bytes) in content.chunks(CHUNK).enumerate() {
            let offset = (index * CHUNK) as u64;
            self.send(&Message::Data(Data {
                id: 9,
                offset,
                bytes: bytes.to_vec(),
            }));
            let taken = Reply::Taken {
                id: 9,
                offset: offset + bytes.len() as u64,
            };
            assert_eq!(self.next(), Message::Control(taken));
        }
        self.ask(Request::UploadEnd { id: 9 })
    }
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.console.control.finish();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_file_goes_there_and_back_unchanged() {
    let mut trial = Trial::new("rw");
    let content: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
    let Reply::Stored { path, sha256, .. } = trial.upload("árvíz.bin", &content, false) else {
        panic!()
    };
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(trial.names(), ["árvíz.bin"], "no partial file stays");

    trial.send(&Message::Control(Request::Download {
        id: 4,
        path: path.clone(),
    }));
    assert!(
        matches!(trial.next(), Message::Control(Reply::Sending { size, .. }) if size == 1_500_000)
    );
    let mut received = Vec::new();
    loop {
        match trial.next() {
            Message::Data(data) => {
                assert_eq!(data.offset, received.len() as u64);
                received.extend(data.bytes);
                let offset = received.len() as u64;
                if offset.is_multiple_of(WINDOW) {
                    trial.send(&Message::Control(Request::Ack { id: 4, offset }));
                }
            }
            Message::Control(Reply::Sent { sha256: again, .. }) => {
                assert_eq!(again, sha256);
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(received, content);

    // An existing file is replaced only when asked for, and by an unfinished one never.
    let refused = trial.upload("árvíz.bin", b"new", false);
    assert!(matches!(refused, Reply::Failed { problem, .. } if problem == Problem::Exists));
    let replaced = trial.upload("árvíz.bin", b"new", true);
    assert!(matches!(replaced, Reply::Stored { size: 3, .. }));
    assert_eq!(fs::read(&path).unwrap(), b"new");
    let folder = text(&trial.folder).unwrap();
    trial.ask(Request::Upload {
        id: 5,
        folder,
        name: "half".into(),
        size: 10,
        overwrite: false,
    });
    assert_eq!(trial.fails(Request::UploadEnd { id: 5 }), Problem::Invalid);
    assert_eq!(trial.names(), ["árvíz.bin"]);
}

#[test]
fn folders_are_listed_renamed_and_removed() {
    let mut trial = Trial::new("rw");
    let folder = trial.path("mappa");
    let made = trial.ask(Request::MakeFolder {
        id: 1,
        path: folder.clone(),
    });
    assert_eq!(made, Reply::Done { id: 1 });
    fs::write(trial.folder.join("mappa").join("belül.txt"), b"x").unwrap();
    fs::write(trial.folder.join("a.txt"), b"abc").unwrap();
    let path = text(&trial.folder).unwrap();
    let listing = trial.ask(Request::List {
        id: 2,
        path: Some(path),
    });
    let Reply::Listing {
        entries,
        parent,
        last,
        truncated,
        ..
    } = listing
    else {
        panic!()
    };
    assert_eq!(parent, trial.folder.parent().map(|p| text(p).unwrap()));
    assert!(last && !truncated);
    let shown: Vec<_> = entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind, entry.size))
        .collect();
    let expected = [
        ("mappa", EntryKind::Folder, 0),
        ("a.txt", EntryKind::File, 3),
    ];
    assert_eq!(shown, expected);
    let rename = |path: String, name: &str| Request::Rename {
        id: 3,
        path,
        name: name.into(),
    };
    let file = trial.path("a.txt");
    assert_eq!(trial.fails(rename(file.clone(), "mappa")), Problem::Exists);
    assert_eq!(trial.ask(rename(file, "b.txt")), Reply::Done { id: 3 });
    let remove = |path: String, recursive| Request::Remove {
        id: 4,
        path,
        recursive,
    };
    let refused = trial.fails(remove(folder.clone(), false));
    assert_eq!(refused, Problem::NotEmpty);
    assert_eq!(trial.ask(remove(folder, true)), Reply::Done { id: 4 });
    assert_eq!(trial.names(), ["b.txt"]);
    let missing = trial.path("nincs");
    assert_eq!(trial.fails(remove(missing, false)), Problem::NotFound);
    let volumes = trial.ask(Request::List { id: 5, path: None });
    assert!(matches!(volumes, Reply::Listing { entries, .. } if !entries.is_empty()));
}

#[test]
fn only_local_paths_below_the_top_can_be_changed() {
    let (invalid, protected): (&[&str], &[&str]) = if cfg!(windows) {
        (
            &[
                "relative",
                "\\\\host\\share\\a",
                "\\\\.\\PhysicalDrive0",
                "\\\\?\\C:\\x\\y",
                "C:x",
                "C:\\a\\..\\b",
                "C:\\a\\b:stream",
                "/a/b",
                "C:\\",
            ],
            &["C:\\Windows", "C:\\Users"],
        )
    } else {
        (
            &["relative", "/a/../b", "~", "/"],
            &["/etc", "/usr", "/home"],
        )
    };
    for path in invalid {
        assert_eq!(changeable(path), Err(Problem::Invalid), "{path}");
    }
    for path in protected {
        assert_eq!(changeable(path), Err(Problem::Protected), "{path}");
    }
    let inside = std::env::temp_dir().join("midas").join("x");
    assert_eq!(changeable(&text(&inside).unwrap()), Ok(inside));
}

#[cfg(unix)]
#[test]
fn a_link_is_removed_itself_and_a_replaced_file_keeps_its_mode() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mut trial = Trial::new("rw");
    let outside = Trial::new("r");
    fs::write(outside.folder.join("kept"), b"x").unwrap();
    fs::create_dir(trial.folder.join("inner")).unwrap();
    symlink(&outside.folder, trial.folder.join("inner/link")).unwrap();
    symlink(&outside.folder, trial.folder.join("link")).unwrap();
    for name in ["link", "inner"] {
        let path = trial.path(name);
        trial.ask(Request::Remove {
            id: 1,
            path,
            recursive: true,
        });
    }
    assert_eq!(trial.names(), Vec::<String>::new());
    assert_eq!(outside.names(), ["kept"]);

    let file = trial.folder.join("script");
    fs::write(&file, b"old").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
    trial.upload("script", b"new", true);
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o750);
}

#[test]
fn nothing_outside_the_granted_scope_is_done() {
    let mut reads = Trial::new("r");
    let path = reads.path("x");
    let refused = reads.fails(Request::MakeFolder { id: 1, path });
    assert_eq!(refused, Problem::NotGranted);
    let refused = reads.fails(Request::Processes { id: 1 });
    assert_eq!(refused, Problem::NotGranted);
    reads.send(&Message::Data(Data {
        id: 1,
        offset: 0,
        bytes: vec![1],
    }));
    let refused = Reply::Failed {
        id: 1,
        problem: Problem::NotGranted,
    };
    assert_eq!(reads.next(), Message::Control(refused));
    assert_eq!(reads.names(), Vec::<String>::new());
    let mut system = Trial::new("s");
    let refused = system.fails(Request::List { id: 1, path: None });
    assert_eq!(refused, Problem::NotGranted);
}

#[test]
fn processes_are_listed_and_the_right_one_ends() {
    let own = Path::new("agent");
    assert!(protected(std::process::id(), None, None));
    assert!(protected(1, None, None));
    assert!(protected(99_999, Some(own), Some(own)));
    assert!(!protected(99_999, Some(Path::new("other")), Some(own)));
    assert!(!protected(99_999, None, None));

    let mut trial = Trial::new("s");
    // The only process this test ends is the one it starts here.
    let (program, arguments): (_, &[&str]) = if cfg!(windows) {
        ("ping", &["-n", "300", "127.0.0.1"])
    } else {
        ("sleep", &["300"])
    };
    let mut child = std::process::Command::new(program)
        .args(arguments)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut all = Vec::new();
    trial.send(&Message::Control(Request::Processes { id: 1 }));
    loop {
        let Message::Control(Reply::Processes {
            processes, last, ..
        }) = trial.next()
        else {
            panic!()
        };
        all.extend(processes);
        if last {
            break;
        }
    }
    let found = all.iter().find(|process| process.pid == child.id());
    let found = found.unwrap();
    assert!(found.user.is_some());
    let end = |started| Request::EndProcess {
        id: 2,
        pid: child.id(),
        started,
    };
    let reused = trial.fails(end(found.started + 100));
    assert_eq!(reused, Problem::NotFound, "a reused number");
    assert_eq!(trial.ask(end(found.started)), Reply::Done { id: 2 });
    let until = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_long_list_comes_in_parts_and_closing_ends_the_thread() {
    let mut trial = Trial::new("s");
    trial.send(&Message::Control(Request::Services { id: 1 }));
    let (mut count, mut parts) = (0, 0);
    loop {
        let Message::Control(Reply::Services { services, last, .. }) = trial.next() else {
            panic!()
        };
        count += services.len();
        parts += 1;
        if last {
            break;
        }
    }
    assert_eq!(count, 900);
    assert!(parts > 1);
    let service = |name: &str| Request::Service {
        id: 2,
        name: name.into(),
        action: Action::Stop,
    };
    assert_eq!(trial.fails(service("midas")), Problem::Protected);
    assert_eq!(trial.ask(service("other")), Reply::Done { id: 2 });
    trial.console.input = Box::new(io::sink());
    let until = Instant::now() + Duration::from_secs(20);
    while trial.console.control.exited().unwrap().is_none() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
}
