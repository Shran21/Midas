//! Files, processes and services through a terminal channel. A thread of its own does the work
//! with the rights of the chosen account, so the operating system decides what it may touch; the
//! grant's scope is checked here once more, whatever the server let through.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, PipeReader, PipeWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{SystemTime, UNIX_EPOCH},
};

use midas_protocol::tools::{
    Action, CHUNK, Data, Entry, EntryKind, Frames, MAX_ENTRIES, MAX_FILE, Message, Problem,
    Process, Reply, Request, Scope, Service, WINDOW, framed, name_valid, read_request, reply_bytes,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    media::files::local_path,
    terminal::{Console, Control},
};

/// Rough bytes of one part of a listing, well below the message limit.
const PART: usize = 32 * 1024;
const PARTIAL: &str = ".midas-part";

type Answer<T> = Result<T, Problem>;

/// The operating system's side. It is made on the working thread and lives as long as it, so it
/// may hold the thread's borrowed identity.
pub trait System {
    fn services(&self) -> Answer<Vec<Service>>;
    fn service(&self, name: &str, action: Action) -> Answer<()>;
}

/// Makes the system side on the working thread, taking on the chosen account there.
pub type Enter = Box<dyn FnOnce() -> io::Result<Box<dyn System>> + Send>;

pub fn problem(error: &io::Error) -> Problem {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Problem::NotFound,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Problem::Denied,
        io::ErrorKind::AlreadyExists => Problem::Exists,
        io::ErrorKind::DirectoryNotEmpty => Problem::NotEmpty,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Problem::NoSpace,
        io::ErrorKind::FileTooLarge => Problem::TooLarge,
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Problem::InUse,
        // Windows: a sharing violation, and a lock on part of the file.
        _ if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => Problem::InUse,
        _ => Problem::Unavailable,
    }
}

fn seconds(time: io::Result<SystemTime>) -> i64 {
    time.ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0))
}

fn hex(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn text(path: &Path) -> Answer<String> {
    path.to_str().map(str::to_owned).ok_or(Problem::Invalid)
}

fn local(path: &str) -> Answer<PathBuf> {
    local_path(path).ok_or(Problem::Invalid)
}

/// The path of something that may be removed or renamed: local, and neither a volume nor a
/// folder directly in its root, which hold the system itself.
fn changeable(path: &str) -> Answer<PathBuf> {
    let path = local(path)?;
    let parent = path.parent().ok_or(Problem::Invalid)?;
    if parent.parent().is_none() && !path.is_file() {
        return Err(Problem::Protected);
    }
    Ok(path)
}

struct Download {
    file: File,
    size: u64,
    sent: u64,
    taken: u64,
    hasher: Sha256,
}

struct Upload {
    file: File,
    partial: PathBuf,
    target: PathBuf,
    overwrite: bool,
    size: u64,
    written: u64,
    hasher: Sha256,
}

impl Upload {
    /// The complete file takes its name at once; a replaced one keeps its rights and owner.
    fn finish(self) -> Answer<(String, u64, String)> {
        let failed = |error: io::Error| problem(&error);
        if self.written != self.size {
            return Err(Problem::Invalid);
        }
        self.file.sync_all().map_err(failed)?;
        drop(self.file);
        if self.overwrite {
            if let Ok(old) = fs::metadata(&self.target) {
                if !old.is_file() {
                    return Err(Problem::Exists);
                }
                keep(&self.partial, &old).map_err(failed)?;
            }
            fs::rename(&self.partial, &self.target).map_err(failed)?;
        } else {
            // The empty file reserves the name, so nothing that appears meanwhile is lost.
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.target)
                .map_err(failed)?;
            fs::rename(&self.partial, &self.target).map_err(failed)?;
        }
        Ok((text(&self.target)?, self.size, hex(self.hasher)))
    }
}

#[cfg(unix)]
fn keep(partial: &Path, old: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    // Only an administrator may give a file away; for others it stays the writer's.
    let _ = std::os::unix::fs::chown(partial, Some(old.uid()), Some(old.gid()));
    fs::set_permissions(partial, old.permissions())
}

#[cfg(not(unix))]
fn keep(_: &Path, _: &fs::Metadata) -> io::Result<()> {
    Ok(())
}

struct Worker<'a> {
    system: Box<dyn System>,
    scope: Scope,
    stop: &'a AtomicBool,
    out: PipeWriter,
    downloads: HashMap<u32, Download>,
    uploads: HashMap<u32, Upload>,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        for (_, upload) in self.uploads.drain() {
            drop(upload.file);
            // The session's own unfinished file.
            let _ = fs::remove_file(upload.partial);
        }
    }
}

/// Items in parts that fit a message, each with whether it is the last.
fn parts<T>(items: Vec<T>, cost: impl Fn(&T) -> usize) -> Vec<(Vec<T>, bool)> {
    let mut parts = vec![(Vec::new(), false)];
    let mut used = 0;
    for item in items {
        let cost = cost(&item);
        if used + cost > PART && used > 0 {
            parts.push((Vec::new(), false));
            used = 0;
        }
        used += cost;
        if let Some((part, _)) = parts.last_mut() {
            part.push(item);
        }
    }
    if let Some((_, last)) = parts.last_mut() {
        *last = true;
    }
    parts
}

/// What a folder holds, with its own path and its parent's.
struct Listed {
    path: String,
    parent: Option<String>,
    entries: Vec<Entry>,
    truncated: bool,
}

impl Worker<'_> {
    fn send(&mut self, message: &Message<Reply>) -> io::Result<()> {
        self.out.write_all(&framed(&reply_bytes(message)))
    }

    fn reply(&mut self, reply: Reply) -> io::Result<()> {
        self.send(&Message::Control(reply))
    }

    fn fail(&mut self, id: u32, problem: Problem) -> io::Result<()> {
        self.reply(Reply::Failed { id, problem })
    }

    /// An error here means that nobody listens any more.
    fn handle(&mut self, message: Message<Request>) -> io::Result<()> {
        let request = match message {
            Message::Data(data) if !self.scope.write => {
                return self.fail(data.id, Problem::NotGranted);
            }
            Message::Data(data) => return self.store(data),
            Message::Control(request) => request,
        };
        let id = request.id();
        if !request.granted(self.scope) {
            return self.fail(id, Problem::NotGranted);
        }
        // `Ok(true)`: answered already.
        let answered = match request {
            Request::List { path, .. } => match self.list(path.as_deref()) {
                Ok(listed) => {
                    for (entries, last) in parts(listed.entries, |e| e.name.len() * 2 + 80) {
                        self.reply(Reply::Listing {
                            id,
                            path: listed.path.clone(),
                            parent: listed.parent.clone(),
                            entries,
                            last,
                            truncated: listed.truncated,
                        })?;
                    }
                    Ok(true)
                }
                Err(problem) => Err(problem),
            },
            Request::Download { path, .. } => match self.open(id, &path) {
                Ok(sending) => {
                    self.reply(sending)?;
                    self.pump(id)?;
                    Ok(true)
                }
                Err(problem) => Err(problem),
            },
            Request::Ack { offset, .. } => {
                let Some(download) = self.downloads.get_mut(&id) else {
                    return Ok(());
                };
                if offset < download.taken || offset > download.sent {
                    self.downloads.remove(&id);
                    Err(Problem::Invalid)
                } else {
                    download.taken = offset;
                    self.pump(id)?;
                    Ok(true)
                }
            }
            Request::Upload {
                folder,
                name,
                size,
                overwrite,
                ..
            } => match self.begin(id, &folder, &name, size, overwrite) {
                Ok(()) => {
                    self.reply(Reply::Ready { id })?;
                    Ok(true)
                }
                Err(problem) => Err(problem),
            },
            Request::UploadEnd { .. } => match self.uploads.remove(&id) {
                None => Err(Problem::Invalid),
                Some(upload) => {
                    let partial = upload.partial.clone();
                    match upload.finish() {
                        Ok((path, size, sha256)) => {
                            self.reply(Reply::Stored {
                                id,
                                path,
                                size,
                                sha256,
                            })?;
                            Ok(true)
                        }
                        Err(problem) => {
                            let _ = fs::remove_file(partial);
                            Err(problem)
                        }
                    }
                }
            },
            Request::Cancel { .. } => {
                self.downloads.remove(&id);
                self.drop_upload(id);
                Ok(true)
            }
            Request::MakeFolder { path, .. } => local(&path)
                .and_then(|path| fs::create_dir(path).map_err(|error| problem(&error)))
                .map(|()| false),
            Request::Rename { path, name, .. } => rename(&path, &name).map(|()| false),
            Request::Remove {
                path, recursive, ..
            } => changeable(&path)
                .and_then(|path| remove(&path, recursive))
                .map(|()| false),
            Request::Processes { .. } => match processes() {
                Ok(processes) => {
                    let cost = |process: &Process| {
                        process.name.len() * 2 + process.user.as_ref().map_or(0, String::len) + 120
                    };
                    for (processes, last) in parts(processes, cost) {
                        self.reply(Reply::Processes {
                            id,
                            processes,
                            last,
                        })?;
                    }
                    Ok(true)
                }
                Err(problem) => Err(problem),
            },
            Request::EndProcess { pid, started, .. } => end_process(pid, started).map(|()| false),
            Request::Services { .. } => match self.system.services() {
                Ok(mut services) => {
                    services.sort_by_cached_key(|service| service.label.to_lowercase());
                    let cost =
                        |service: &Service| (service.name.len() + service.label.len()) * 2 + 80;
                    for (services, last) in parts(services, cost) {
                        self.reply(Reply::Services { id, services, last })?;
                    }
                    Ok(true)
                }
                Err(problem) => Err(problem),
            },
            Request::Service { name, action, .. } => {
                self.system.service(&name, action).map(|()| false)
            }
        };
        match answered {
            Ok(true) => Ok(()),
            Ok(false) => self.reply(Reply::Done { id }),
            Err(problem) => self.fail(id, problem),
        }
    }

    fn list(&self, path: Option<&str>) -> Answer<Listed> {
        let Some(path) = path else {
            return Ok(Listed {
                path: String::new(),
                parent: None,
                entries: volumes(),
                truncated: false,
            });
        };
        let folder = local(path)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        for entry in fs::read_dir(&folder).map_err(|error| problem(&error))? {
            if self.stop.load(Ordering::Acquire) {
                return Err(Problem::Unavailable);
            }
            let Ok(entry) = entry else { continue };
            if entries.len() == MAX_ENTRIES {
                truncated = true;
                break;
            }
            // A name this protocol cannot carry is left out, and the list says it is not whole.
            let name = entry.file_name().into_string().ok();
            let Some(name) = name.filter(|name| name_valid(name)) else {
                truncated = true;
                continue;
            };
            // Of the link itself: following one could reach a share or a device.
            let metadata = entry.metadata().ok();
            let kind = match metadata.as_ref().map(fs::Metadata::file_type) {
                Some(kind) if kind.is_symlink() => EntryKind::Link,
                Some(kind) if kind.is_dir() => EntryKind::Folder,
                Some(kind) if kind.is_file() => EntryKind::File,
                _ => EntryKind::Other,
            };
            entries.push(Entry {
                name,
                kind,
                size: metadata
                    .as_ref()
                    .filter(|_| kind == EntryKind::File)
                    .map_or(0, fs::Metadata::len),
                modified: metadata.map_or(0, |metadata| seconds(metadata.modified())),
            });
        }
        entries.sort_by_cached_key(|entry| {
            (entry.kind != EntryKind::Folder, entry.name.to_lowercase())
        });
        Ok(Listed {
            path: text(&folder)?,
            parent: folder.parent().map(text).transpose()?,
            entries,
            truncated,
        })
    }

    fn open(&mut self, id: u32, path: &str) -> Answer<Reply> {
        if self.downloads.contains_key(&id) || self.uploads.contains_key(&id) {
            return Err(Problem::Invalid);
        }
        let path = local(path)?;
        let failed = |error: io::Error| problem(&error);
        // Looked at before opening: opening a pipe or a device could wait or act.
        if !fs::metadata(&path).map_err(failed)?.is_file() {
            return Err(Problem::Invalid);
        }
        let file = File::open(&path).map_err(failed)?;
        let size = file.metadata().map_err(failed)?.len();
        if size > MAX_FILE {
            return Err(Problem::TooLarge);
        }
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or(Problem::Invalid)?.to_owned();
        let download = Download {
            file,
            size,
            sent: 0,
            taken: 0,
            hasher: Sha256::new(),
        };
        self.downloads.insert(id, download);
        Ok(Reply::Sending { id, name, size })
    }

    /// Sends what the browser's window allows; the digest follows the last part.
    fn pump(&mut self, id: u32) -> io::Result<()> {
        while let Some(download) = self.downloads.get_mut(&id) {
            if download.sent == download.size {
                break;
            }
            if download.sent - download.taken >= WINDOW {
                return Ok(());
            }
            let length = (download.size - download.sent).min(CHUNK as u64) as usize;
            let mut bytes = vec![0; length];
            if let Err(error) = download.file.read_exact(&mut bytes) {
                self.downloads.remove(&id);
                // It became shorter while it was read.
                let problem = match error.kind() {
                    io::ErrorKind::UnexpectedEof => Problem::InUse,
                    _ => problem(&error),
                };
                return self.fail(id, problem);
            }
            download.hasher.update(&bytes);
            let offset = download.sent;
            download.sent += length as u64;
            self.send(&Message::Data(Data { id, offset, bytes }))?;
        }
        match self.downloads.remove(&id) {
            Some(download) => self.reply(Reply::Sent {
                id,
                size: download.size,
                sha256: hex(download.hasher),
            }),
            None => Ok(()),
        }
    }

    fn begin(
        &mut self,
        id: u32,
        folder: &str,
        name: &str,
        size: u64,
        overwrite: bool,
    ) -> Answer<()> {
        if self.downloads.contains_key(&id) || self.uploads.contains_key(&id) {
            return Err(Problem::Invalid);
        }
        let folder = local(folder)?;
        let target = local(&text(&folder.join(name))?)?;
        if fs::symlink_metadata(&target).is_ok_and(|old| !(overwrite && old.is_file())) {
            return Err(Problem::Exists);
        }
        let partial = folder.join(format!(".{}{PARTIAL}", Uuid::new_v4()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)
            .map_err(|error| problem(&error))?;
        let upload = Upload {
            file,
            partial,
            target,
            overwrite,
            size,
            written: 0,
            hasher: Sha256::new(),
        };
        self.uploads.insert(id, upload);
        Ok(())
    }

    fn store(&mut self, data: Data) -> io::Result<()> {
        let id = data.id;
        let Some(upload) = self.uploads.get_mut(&id) else {
            // What was on its way when the upload failed or was cancelled.
            return Ok(());
        };
        let end = data.offset + data.bytes.len() as u64;
        let stored = if data.offset != upload.written || end > upload.size {
            Err(Problem::Invalid)
        } else {
            let written = upload.file.write_all(&data.bytes);
            written.map_err(|error| problem(&error))
        };
        if let Err(problem) = stored {
            self.drop_upload(id);
            return self.fail(id, problem);
        }
        upload.hasher.update(&data.bytes);
        upload.written = end;
        self.reply(Reply::Taken { id, offset: end })
    }

    fn drop_upload(&mut self, id: u32) {
        if let Some(upload) = self.uploads.remove(&id) {
            drop(upload.file);
            let _ = fs::remove_file(upload.partial);
        }
    }
}

/// Removes one entry, whose path `changeable` has let through; a folder with content only when
/// asked for.
fn remove(path: &Path, recursive: bool) -> Answer<()> {
    let failed = |error: io::Error| problem(&error);
    let metadata = fs::symlink_metadata(path).map_err(failed)?;
    if !metadata.is_dir() {
        let removed = fs::remove_file(path);
        // On Windows a link to a folder is removed as a folder; what it points to stays.
        return if removed.is_err() && cfg!(windows) && metadata.is_symlink() {
            fs::remove_dir(path).map_err(failed)
        } else {
            removed.map_err(failed)
        };
    }
    if recursive {
        // The library's own walk does not follow a link somebody puts in a folder's place.
        fs::remove_dir_all(path)
    } else {
        fs::remove_dir(path)
    }
    .map_err(failed)
}

fn rename(path: &str, name: &str) -> Answer<()> {
    let path = changeable(path)?;
    let target = path.parent().ok_or(Problem::Invalid)?.join(name);
    let target = local(&text(&target)?)?;
    // Only the letter case changing on a file system that ignores it is still a new name.
    let same = text(&path)?.to_lowercase() == text(&target)?.to_lowercase();
    if fs::symlink_metadata(&target).is_ok() && !same {
        return Err(Problem::Exists);
    }
    fs::rename(&path, &target).map_err(|error| problem(&error))
}

fn volumes() -> Vec<Entry> {
    let folder = |name: String, size| Entry {
        name,
        kind: EntryKind::Folder,
        size,
        modified: 0,
    };
    if cfg!(windows) {
        crate::health::volumes()
            .into_iter()
            .filter(|volume| local_path(&volume.name).is_some())
            .map(|volume| folder(volume.name, volume.total))
            .collect()
    } else {
        vec![folder("/".into(), 0)]
    }
}

fn snapshot() -> Answer<sysinfo::System> {
    let mut system = sysinfo::System::new().map_err(|_| Problem::Unavailable)?;
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_user(sysinfo::UpdateKind::Always)
            .with_exe(sysinfo::UpdateKind::Always)
            .without_tasks(),
    );
    Ok(system)
}

fn processes() -> Answer<Vec<Process>> {
    let system = snapshot()?;
    let users = sysinfo::Users::new_with_refreshed_list().ok();
    let mut processes: Vec<Process> = system
        .processes()
        .values()
        .map(|process| Process {
            pid: process.pid().as_u32(),
            name: process.name().to_string_lossy().into_owned(),
            user: process
                .user_id()
                .and_then(|id| users.as_ref()?.get_user_by_id(id))
                .map(|user| user.name().to_owned()),
            memory: process.memory(),
            cpu_seconds: process.accumulated_cpu_time() / 1000,
            started: process.start_time(),
        })
        .collect();
    processes.sort_by_cached_key(|process| (process.name.to_lowercase(), process.pid));
    Ok(processes)
}

/// The first processes of the system, this one and other processes of the agent are not ended.
fn protected(pid: u32, program: Option<&Path>, own: Option<&Path>) -> bool {
    pid <= 4 || pid == std::process::id() || (own.is_some() && program == own)
}

fn end_process(pid: u32, started: u64) -> Answer<()> {
    let system = snapshot()?;
    let process = system
        .process(sysinfo::Pid::from_u32(pid))
        .filter(|process| process.start_time() == started)
        .ok_or(Problem::NotFound)?;
    if protected(pid, process.exe(), std::env::current_exe().ok().as_deref()) {
        return Err(Problem::Protected);
    }
    if process.kill() {
        Ok(())
    } else {
        Err(Problem::Denied)
    }
}

struct Held {
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl Control for Held {
    fn resize(&self, _: midas_protocol::terminal::Size) -> io::Result<()> {
        Ok(())
    }
    fn exited(&mut self) -> io::Result<Option<Option<i32>>> {
        Ok(self.worker.is_finished().then_some(Some(0)))
    }
    fn finish(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Starts the working thread behind a pair of pipes, as a terminal starts its shell.
pub fn open(scope: Scope, enter: Enter) -> io::Result<Console> {
    let (asked, input) = io::pipe()?;
    let (output, out) = io::pipe()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (entered, waiting) = std::sync::mpsc::channel();
    let stopping = stop.clone();
    let worker = std::thread::spawn(move || {
        let system = match enter() {
            Ok(system) => system,
            Err(error) => {
                let _ = entered.send(Err(error));
                return;
            }
        };
        let _ = entered.send(Ok(()));
        let mut worker = Worker {
            system,
            scope,
            stop: &stopping,
            out,
            downloads: HashMap::new(),
            uploads: HashMap::new(),
        };
        if let Err(error) = work(&mut worker, asked) {
            tracing::debug!(%error, "tools session closed");
        }
    });
    waiting.recv().map_err(io::Error::other)??;
    Ok(Console {
        output: Box::new(output),
        input: Box::new(input),
        control: Box::new(Held { stop, worker }),
    })
}

fn work(worker: &mut Worker<'_>, mut asked: PipeReader) -> io::Result<()> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut frames = Frames::default();
    let mut block = vec![0; 64 * 1024];
    loop {
        let length = asked.read(&mut block)?;
        if length == 0 {
            return Ok(());
        }
        frames.add(&block[..length]);
        while let Some(message) = frames.take().map_err(|_| invalid())? {
            if worker.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            worker.handle(read_request(&message).ok_or_else(invalid)?)?;
        }
    }
}

#[cfg(test)]
mod tests;
