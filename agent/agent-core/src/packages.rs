//! Installers from the customer's package library. The server tells which ones are approved for
//! this device; the agent reports those that are not installed. Under a grant it fetches the
//! file, checks that it is the approved one and lets the platform verify and run it.

use std::{
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use http_body_util::{BodyExt, Empty};
use hyper::{Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use midas_protocol::patches::{
    Access, Assignment, Kind, MAX_PACKAGES, Missing, Outcome, PACKAGE_PATH, Package, Restart,
    Source,
};
use midas_remote_auth::patches::package_id;
use prost::Message;
use ring::digest::{Context, SHA256};
use rustls::pki_types::ServerName;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

use crate::{
    enrollment::Server,
    patches::{Searched, item},
};

/// How often a broken download goes on from where it stopped.
const ATTEMPTS: u32 = 6;

/// How the platform finds, checks and runs installers.
pub trait Installer: Send + Sync + 'static {
    fn installed(&self, package: &Package) -> bool;
    /// Verifies the signature and installs. Returns the outcome, the exit code or the system's
    /// error, and whether the device has to restart.
    fn install(&self, package: &Package, file: &Path) -> (Outcome, i32, bool);
}

/// Brings a package file to the given place.
pub type Fetch = Arc<dyn Fn(&Package, &Path) -> io::Result<()> + Send + Sync>;

pub struct Library {
    installer: Arc<dyn Installer>,
    fetch: Fetch,
    directory: PathBuf,
    assigned: Mutex<Vec<(Uuid, Package)>>,
}

impl Library {
    pub fn open(
        installer: Arc<dyn Installer>,
        fetch: Fetch,
        directory: PathBuf,
    ) -> io::Result<Self> {
        // Whatever an interrupted installation left is of no use any more.
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            installer,
            fetch,
            directory,
            assigned: Mutex::default(),
        })
    }

    fn assigned(&self) -> Vec<(Uuid, Package)> {
        self.assigned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn assign(&self, packages: Vec<Package>) {
        let packages = packages
            .into_iter()
            .take(MAX_PACKAGES)
            // The id is this device's own work: a grant stands for exactly this description.
            .map(|package| (package_id(&package.encode_to_vec()), package))
            .collect();
        *self.assigned.lock().unwrap_or_else(|e| e.into_inner()) = packages;
    }

    pub(crate) fn knows(&self, id: Uuid) -> bool {
        self.assigned().iter().any(|(known, _)| *known == id)
    }

    /// The assigned packages that are not installed here.
    pub(crate) fn missing(&self) -> Searched {
        Searched {
            sources: vec![Source {
                kind: Kind::Package as i32,
                access: Access::Available as i32,
                code: 0,
            }],
            missing: self
                .assigned()
                .into_iter()
                .filter(|(_, package)| !self.installer.installed(package))
                .map(|(id, package)| Missing {
                    item: Some(item(id, 0)),
                    title: format!("{} {}", package.name, package.version),
                    bytes: package.size,
                    restart: Restart::Unknown as i32,
                    kind: Kind::Package as i32,
                    package: package.name,
                    version: package.version,
                    ..Missing::default()
                })
                .collect(),
            after: None,
        }
    }

    pub(crate) fn install(&self, id: Uuid) -> (Outcome, i32, bool) {
        let Some((_, package)) = self.assigned().into_iter().find(|(known, _)| *known == id) else {
            return (Outcome::NotOffered, 0, false);
        };
        if self.installer.installed(&package) {
            return (Outcome::NotOffered, 0, false);
        }
        // Installers care about the ending of their name.
        let ending = if package.product_code.is_empty() {
            "exe"
        } else {
            "msi"
        };
        let file = self.directory.join(format!("{id}.{ending}"));
        let result = match (self.fetch)(&package, &file).and_then(|()| check(&package, &file)) {
            Ok(()) => self.installer.install(&package, &file),
            Err(error) => {
                tracing::error!(package = %package.name, %error, "package file not usable");
                (Outcome::NoFile, error.raw_os_error().unwrap_or(0), false)
            }
        };
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "an installer could not be removed");
        }
        result
    }
}

/// Collects the parts of an assignment.
#[derive(Default)]
pub(crate) struct Incoming(Vec<Package>);

impl Incoming {
    pub fn add(&mut self, part: Assignment) -> Option<Vec<Package>> {
        if part.first {
            self.0.clear();
        }
        if self.0.len() + part.packages.len() <= MAX_PACKAGES {
            self.0.extend(part.packages);
        }
        part.last.then(|| std::mem::take(&mut self.0))
    }
}

/// The file has to be the approved one, byte for byte.
fn check(package: &Package, path: &Path) -> io::Result<()> {
    let mut file = std::fs::File::open(path)?;
    let mut context = Context::new(&SHA256);
    let mut buffer = vec![0; 1024 * 1024];
    let mut size = 0;
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => {
                context.update(&buffer[..read]);
                size += read as u64;
            }
        }
    }
    if size == package.size && context.finish().as_ref() == package.sha256 {
        Ok(())
    } else {
        Err(io::Error::other("the file differs from the approved one"))
    }
}

/// Fetches over the agent's own mTLS connection to the server's operational port.
pub fn fetcher(server: Server) -> Fetch {
    let runtime = tokio::runtime::Handle::current();
    Arc::new(move |package, path| {
        let mut file = std::fs::File::create(path)?;
        let mut last = io::Error::other("nothing arrived");
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(5 << attempt.min(4)));
            }
            match runtime.block_on(download(&server, package, &mut file)) {
                Ok(()) => return file.sync_all(),
                Err(error) => {
                    tracing::warn!(attempt, %error, "package download interrupted");
                    last = error;
                }
            }
        }
        Err(last)
    })
}

/// Appends what is still missing of the file.
pub async fn download(
    server: &Server,
    package: &Package,
    file: &mut std::fs::File,
) -> io::Result<()> {
    let start = file.seek(io::SeekFrom::End(0))?;
    if start == package.size {
        return Ok(());
    }
    let limit = server.timeout;
    let late = |_| io::Error::from(io::ErrorKind::TimedOut);
    let tcp = crate::connection::reach(&server.host, server.port, limit)
        .await
        .ok_or(io::ErrorKind::NotConnected)?;
    let name = ServerName::try_from(server.host.clone()).map_err(io::Error::other)?;
    let mut config = (*server.tls).clone();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let tls = timeout(
        limit,
        TlsConnector::from(Arc::new(config)).connect(name, tcp),
    )
    .await
    .map_err(late)??;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .map_err(io::Error::other)?;
    let driver = tokio::spawn(connection);
    let digest: String = package
        .sha256
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let request = Request::get(format!("{PACKAGE_PATH}{digest}"))
        .header(header::HOST, format!("{}:{}", server.host, server.port))
        .header(header::RANGE, format!("bytes={start}-"))
        .body(Empty::<Bytes>::new())
        .map_err(io::Error::other)?;
    let received = async {
        let mut response = timeout(limit, sender.send_request(request))
            .await
            .map_err(late)?
            .map_err(io::Error::other)?;
        let expected = if start == 0 { 200 } else { 206 };
        if response.status() != expected {
            return Err(io::Error::other(format!("status {}", response.status())));
        }
        let mut size = start;
        // Slow is fine, silent is not.
        while let Some(frame) = timeout(limit, response.body_mut().frame())
            .await
            .map_err(late)?
        {
            if let Ok(data) = frame.map_err(io::Error::other)?.into_data() {
                size += data.len() as u64;
                if size > package.size {
                    return Err(io::Error::other("more arrived than the file holds"));
                }
                file.write_all(&data)?;
            }
        }
        if size == package.size {
            Ok(())
        } else {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
    .await;
    driver.abort();
    received
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Installer for Fake {
        fn installed(&self, package: &Package) -> bool {
            self.0.lock().unwrap().contains(&package.name)
        }
        fn install(&self, package: &Package, file: &Path) -> (Outcome, i32, bool) {
            assert_eq!(std::fs::read(file).unwrap(), b"installer");
            self.0.lock().unwrap().push(package.name.clone());
            (Outcome::Installed, 3010, true)
        }
    }

    fn package(name: &str) -> Package {
        let mut context = Context::new(&SHA256);
        context.update(b"installer");
        Package {
            sha256: context.finish().as_ref().to_vec(),
            size: 9,
            name: name.into(),
            version: "1.0".into(),
            ..Package::default()
        }
    }

    fn library(content: &'static [u8]) -> Library {
        let directory = std::env::temp_dir().join(format!("midas-library-{}", Uuid::new_v4()));
        let fetch: Fetch = Arc::new(move |_, path| std::fs::write(path, content));
        Library::open(Arc::new(Fake::default()), fetch, directory).unwrap()
    }

    fn id(package: &Package) -> Uuid {
        package_id(&package.encode_to_vec())
    }

    #[test]
    fn an_assigned_package_is_missing_until_it_is_installed() {
        let library = library(b"installer");
        library.assign(vec![package("A"), package("B")]);
        assert_eq!(library.missing().missing.len(), 2);
        let first = id(&package("A"));
        assert_eq!(library.install(first), (Outcome::Installed, 3010, true));
        assert_eq!(library.missing().missing.len(), 1);
        assert_eq!(library.install(first).0, Outcome::NotOffered, "only once");
        assert_eq!(
            std::fs::read_dir(&library.directory).unwrap().count(),
            0,
            "the installer does not stay"
        );
    }

    #[test]
    fn a_changed_file_or_description_is_not_installed() {
        let changed = library(b"instalLer");
        changed.assign(vec![package("A")]);
        assert_eq!(changed.install(id(&package("A"))).0, Outcome::NoFile);
        assert_eq!(changed.missing().missing.len(), 1);

        let library = library(b"installer");
        let mut other = package("A");
        other.arguments = vec!["/evil".into()];
        library.assign(vec![other]);
        assert_eq!(library.install(id(&package("A"))).0, Outcome::NotOffered);
    }

    #[test]
    fn an_assignment_arrives_in_parts_and_a_new_one_replaces_it() {
        let part = |first, last, name: &str| Assignment {
            first,
            last,
            packages: vec![package(name)],
        };
        let mut incoming = Incoming::default();
        assert!(incoming.add(part(true, false, "A")).is_none());
        assert_eq!(incoming.add(part(false, true, "B")).unwrap().len(), 2);
        assert!(incoming.add(part(true, false, "C")).is_none());
        assert_eq!(incoming.add(part(true, true, "D")).unwrap().len(), 1);
    }
}
