//! The package library: installers an operator uploads for the customer's devices. A file arrives
//! in parts, is stored under its digest and never changes. Its description, with the expected
//! signer, arguments and detection, gives the id that approvals and grants name, so a device
//! installs exactly what was approved. Devices fetch a file only while an approval covers them.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use midas_protocol::{
    Body,
    patches::{Assignment, Format, MAX_PACKAGES, PACKAGES_SENT, Package},
};
use midas_remote_auth::patches::package_id;
use prost::Message;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
};

type Result<T> = std::result::Result<T, AccessError>;
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

/// Every part but the last has this size.
pub const PART: usize = 8 * 1024 * 1024;
const MAX_ARGUMENTS: usize = 32;
/// A description fits this, so an assignment message always fits its limit.
const MAX_DESCRIPTION: usize = 2048;
const LISTED: i64 = 500;

/// Where the files lie and how much may lie there.
pub struct Store {
    directory: PathBuf,
    /// One file, and all files of one customer.
    pub largest: u64,
    pub total: u64,
}

impl Store {
    /// The directory must exist and belong to the service alone.
    pub fn open(directory: PathBuf, largest: u64, total: u64) -> io::Result<Self> {
        let metadata = std::fs::symlink_metadata(&directory)?;
        if !metadata.is_dir() {
            return Err(io::Error::other("the package directory is not a directory"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::other(
                    "package directory permissions must exclude group and other users",
                ));
            }
        }
        Ok(Self {
            directory,
            largest,
            total,
        })
    }

    fn partial(&self, tenant: Uuid, package: Uuid) -> PathBuf {
        self.directory
            .join(tenant.to_string())
            .join(format!("{package}.part"))
    }

    fn file(&self, tenant: Uuid, digest: &[u8]) -> PathBuf {
        self.directory
            .join(tenant.to_string())
            .join(hex::encode(digest))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPackage {
    pub name: String,
    pub version: String,
    pub format: String,
    /// The subject name of the signature the devices insist on.
    #[serde(default)]
    pub signer: String,
    /// Confirms a file without a signature; then no signer is named.
    #[serde(default)]
    pub unsigned: bool,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    pub success_codes: Vec<i32>,
    /// For an exe: its name and version in the list of installed programs.
    #[serde(default)]
    pub detect_name: String,
    #[serde(default)]
    pub detect_version: String,
    pub size: i64,
}

#[derive(Debug, Serialize)]
pub struct PackageView {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub format: String,
    pub signer: String,
    pub arguments: Vec<String>,
    pub success_codes: Vec<i32>,
    pub product_code: String,
    pub detect_name: String,
    pub detect_version: String,
    pub size: i64,
    pub sha256: Option<String>,
    pub update_id: Option<Uuid>,
    pub status: String,
    pub operator: String,
    pub created_at: i64,
}

struct Row {
    id: Uuid,
    name: String,
    version: String,
    format: String,
    signer: String,
    arguments: String,
    success_codes: Vec<i32>,
    product_code: String,
    detect_name: String,
    detect_version: String,
    size: i64,
    sha256: Option<Vec<u8>>,
    update_id: Option<Uuid>,
    status: String,
    operator: String,
    created_at: i64,
}
crate::database::postgres_row!(Row {
    id,
    name,
    version,
    format,
    signer,
    arguments,
    success_codes,
    product_code,
    detect_name,
    detect_version,
    size,
    sha256,
    update_id,
    status,
    operator,
    created_at
});

macro_rules! row_sql {
    ($tail:literal) => {
        concat!(
            "SELECT p.id, p.name, p.version, p.format, p.signer, p.arguments::text AS arguments, p.success_codes, p.product_code, p.detect_name, p.detect_version, p.size, p.sha256, p.update_id, p.status, o.display_name AS operator, extract(epoch FROM p.created_at)::bigint AS created_at FROM midas.packages p JOIN midas.operators o ON o.id = p.created_by ",
            $tail
        )
    };
}

impl Row {
    fn arguments(&self) -> Result<Vec<String>> {
        serde_json::from_str(&self.arguments).map_err(|_| AccessError::Unavailable)
    }

    fn view(self) -> Result<PackageView> {
        Ok(PackageView {
            arguments: self.arguments()?,
            id: self.id,
            name: self.name,
            version: self.version,
            format: self.format,
            signer: self.signer,
            success_codes: self.success_codes,
            product_code: self.product_code,
            detect_name: self.detect_name,
            detect_version: self.detect_version,
            size: self.size,
            sha256: self.sha256.as_deref().map(hex::encode),
            update_id: self.update_id,
            status: self.status,
            operator: self.operator,
            created_at: self.created_at,
        })
    }

    /// The description devices get; without a digest there is none yet.
    fn package(&self) -> Result<Package> {
        Ok(Package {
            sha256: self.sha256.clone().ok_or(AccessError::Unavailable)?,
            size: self.size.unsigned_abs(),
            name: self.name.clone(),
            version: self.version.clone(),
            format: match self.format.as_str() {
                "msi" => Format::Msi,
                _ => Format::Exe,
            } as i32,
            signer: self.signer.clone(),
            arguments: self.arguments()?,
            success_codes: self.success_codes.clone(),
            product_code: self.product_code.clone(),
            detect_name: self.detect_name.clone(),
            detect_version: self.detect_version.clone(),
        })
    }
}

fn line(text: &str, least: usize, most: usize) -> bool {
    (least..=most).contains(&text.trim().chars().count()) && !text.chars().any(char::is_control)
}

/// `NAME=value`: nothing else may join the command line of Windows Installer.
fn property(argument: &str) -> bool {
    argument.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
    })
}

impl NewPackage {
    fn valid(&self) -> bool {
        let detection = match self.format.as_str() {
            // An MSI names its own product.
            "msi" => self.detect_name.is_empty() && self.detect_version.is_empty(),
            "exe" => line(&self.detect_name, 1, 200) && line(&self.detect_version, 1, 64),
            _ => false,
        };
        line(&self.name, 1, 120)
            && line(&self.version, 1, 64)
            && line(&self.signer, 0, 200)
            // Either somebody vouches with a signature, or its absence is confirmed.
            && self.signer.trim().is_empty() == self.unsigned
            && self.arguments.len() <= MAX_ARGUMENTS
            && self
                .arguments
                .iter()
                .all(|argument| line(argument, 1, 512) && argument.trim() == argument)
            && (self.format != "msi" || self.arguments.iter().all(|one| property(one)))
            && self.success_codes.len() <= 16
            && detection
            && self.size > 0
    }
}

/// The product an MSI file installs, in its own words.
fn product_code(path: &Path) -> Option<String> {
    let mut package = msi::open(path).ok()?;
    let rows = package
        .select_rows(msi::Select::table("Property"))
        .ok()?
        .map(|row| {
            (
                row[0].as_str().unwrap_or_default().to_owned(),
                row[1].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let code = rows
        .into_iter()
        .find_map(|(name, value)| (name == "ProductCode").then_some(value))?;
    let inner = code.strip_prefix('{')?.strip_suffix('}')?;
    Uuid::parse_str(inner).ok()?;
    Some(code.to_uppercase())
}

pub(crate) fn digest(path: &Path) -> io::Result<Vec<u8>> {
    let mut context = Sha256::new();
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(context.finalize().to_vec()),
            read => context.update(&buffer[..read]),
        }
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AccessError::Unavailable)?
        .map_err(|error| {
            tracing::error!(%error, "package file operation failed");
            AccessError::Unavailable
        })
}

fn record(action: Action, identity: &SessionInfo, tenant: Uuid, row: &Row) -> Event {
    let mut event = Event::new(action, Outcome::Success, Actor::session(identity))
        .detail("package_id", row.id.to_string())
        .detail("name", row.name.as_str())
        .detail("version", row.version.as_str())
        .detail("signer", row.signer.as_str())
        .detail(
            "sha256",
            row.sha256.as_deref().map(hex::encode).unwrap_or_default(),
        );
    event.tenant = Some(tenant);
    event
}

async fn find(tx: &mut Tx<'_>, package: Uuid) -> Result<Row> {
    sqlx::query_as(row_sql!("WHERE p.id = $1"))
        .bind(package)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AccessError::Denied)
}

impl Enrollment {
    /// Enables the package library; later calls are ignored.
    pub fn set_packages(&self, store: Store) {
        let _ = self.packages.set(Arc::new(store));
    }

    fn package_store(&self) -> Result<Arc<Store>> {
        self.packages.get().cloned().ok_or(AccessError::Unavailable)
    }

    pub async fn packages(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<PackageView>> {
        match self
            .policy_operator(sessions, token, tenant, Permission::PackageManage, false)
            .await
        {
            Err(AccessError::Denied) => {
                self.policy_operator(sessions, token, tenant, Permission::UpdatesManage, false)
                    .await?;
            }
            other => {
                other?;
            }
        }
        self.package_store()?;
        let mut tx = self.tenant_tx(tenant).await?;
        let rows: Vec<Row> = sqlx::query_as(row_sql!(
            "ORDER BY p.status = 'archived', lower(p.name), p.created_at DESC, p.id LIMIT $1"
        ))
        .bind(LISTED)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.into_iter().map(Row::view).collect()
    }

    /// Announces a file; its parts follow.
    pub async fn create_package(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        new: &NewPackage,
    ) -> Result<PackageView> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::PackageManage, true)
            .await?;
        let store = self.package_store()?;
        if !new.valid() {
            return Err(AccessError::InvalidInput);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        // Serialised per customer, so two uploads cannot both take the last free space.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('midas.packages:' || $1, 0))")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await?;
        // What was announced and abandoned gives its place back.
        let abandoned: Vec<Uuid> = sqlx::query_scalar("DELETE FROM midas.packages WHERE status = 'uploading' AND created_at < clock_timestamp() - interval '1 day' RETURNING id")
            .fetch_all(&mut *tx).await?;
        let used: i64 =
            sqlx::query_scalar("SELECT coalesce(sum(size), 0)::bigint FROM midas.packages")
                .fetch_one(&mut *tx)
                .await?;
        let size = new.size.unsigned_abs();
        if size > store.largest || used.unsigned_abs().saturating_add(size) > store.total {
            return Err(AccessError::Conflict);
        }
        let id = Uuid::new_v4();
        let arguments =
            serde_json::to_string(&new.arguments).map_err(|_| AccessError::InvalidInput)?;
        sqlx::query("INSERT INTO midas.packages (tenant_id, id, name, version, format, signer, arguments, success_codes, detect_name, detect_version, size, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8, $9, $10, $11, $12)")
            .bind(tenant).bind(id).bind(new.name.trim()).bind(new.version.trim())
            .bind(&new.format).bind(new.signer.trim()).bind(arguments).bind(&new.success_codes)
            .bind(new.detect_name.trim()).bind(new.detect_version.trim()).bind(new.size)
            .bind(identity.operator_id).execute(&mut *tx).await?;
        let row = find(&mut tx, id).await?;
        let path = store.partial(tenant, id);
        blocking(move || {
            for old in abandoned {
                let _ = std::fs::remove_file(path.with_file_name(format!("{old}.part")));
            }
            std::fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
            std::fs::File::create_new(path)?;
            Ok(())
        })
        .await?;
        tx.commit().await?;
        row.view()
    }

    /// Stores the next part. The same part again is accepted, so a broken upload can go on.
    pub async fn add_package_part(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        (tenant, package, part): (Uuid, Uuid, u32),
        bytes: axum::body::Bytes,
    ) -> Result<()> {
        self.policy_operator(sessions, token, tenant, Permission::PackageManage, false)
            .await?;
        let store = self.package_store()?;
        let mut tx = self.tenant_tx(tenant).await?;
        // Held until the bytes are on the disk: parts of one file never overlap.
        let size: Option<i64> = sqlx::query_scalar(
            "SELECT size FROM midas.packages WHERE id = $1 AND status = 'uploading' FOR UPDATE",
        )
        .bind(package)
        .fetch_optional(&mut *tx)
        .await?;
        let size = size.ok_or(AccessError::Denied)?.unsigned_abs();
        let start = u64::from(part) * PART as u64;
        let expected = size.saturating_sub(start).min(PART as u64);
        if expected == 0 || bytes.len() as u64 != expected {
            return Err(AccessError::InvalidInput);
        }
        let path = store.partial(tenant, package);
        let stored = blocking(move || {
            let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
            if file.metadata()?.len() < start {
                return Ok(false);
            }
            io::Seek::seek(&mut file, io::SeekFrom::Start(start))?;
            file.write_all(&bytes)?;
            Ok(true)
        })
        .await?;
        tx.commit().await?;
        if stored {
            Ok(())
        } else {
            Err(AccessError::Conflict)
        }
    }

    /// Checks the whole file and puts it into the library.
    pub async fn complete_package(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        package: Uuid,
    ) -> Result<PackageView> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::PackageManage, true)
            .await?;
        let store = self.package_store()?;
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("SELECT 1 FROM midas.packages WHERE id = $1 FOR UPDATE")
            .bind(package)
            .execute(&mut *tx)
            .await?;
        let mut row = find(&mut tx, package).await?;
        if row.status != "uploading" {
            return Err(AccessError::Conflict);
        }
        let (path, size, msi) = (
            store.partial(tenant, package),
            row.size.unsigned_abs(),
            row.format == "msi",
        );
        let source = path.clone();
        let checked = blocking(move || {
            if std::fs::metadata(&source)?.len() != size {
                return Ok(None);
            }
            let code = if msi {
                match product_code(&source) {
                    Some(code) => code,
                    None => return Ok(None),
                }
            } else {
                String::new()
            };
            Ok(Some((digest(&source)?, code)))
        })
        .await?;
        let (sha256, code) = checked.ok_or(AccessError::InvalidInput)?;
        row.product_code = code;
        row.sha256 = Some(sha256.clone());
        row.status = "ready".into();
        let encoded = row.package()?.encode_to_vec();
        if encoded.len() > MAX_DESCRIPTION {
            return Err(AccessError::InvalidInput);
        }
        let update = package_id(&encoded);
        row.update_id = Some(update);
        let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.packages WHERE update_id = $1 AND status = 'ready')")
            .bind(update).fetch_one(&mut *tx).await?;
        if known {
            return Err(AccessError::Conflict);
        }
        sqlx::query("UPDATE midas.packages SET product_code = $2, sha256 = $3, update_id = $4, status = 'ready' WHERE id = $1")
            .bind(package).bind(&row.product_code).bind(&sha256).bind(update)
            .execute(&mut *tx).await?;
        audit::append_tenant(
            &mut tx,
            &record(Action::PackageAdd, &identity, tenant, &row),
        )
        .await?;
        let target = store.file(tenant, &sha256);
        blocking(move || {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)?
                .sync_all()?;
            // The same bytes may already be there under another description.
            std::fs::rename(path, target)
        })
        .await?;
        tx.commit().await?;
        row.view()
    }

    /// Takes a package out of use, or drops an unfinished upload. Approvals of it end; what is
    /// being installed goes on. The file goes when no package needs it any more.
    pub async fn archive_package(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        package: Uuid,
    ) -> Result<()> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::PackageManage, true)
            .await?;
        let store = self.package_store()?;
        let mut tx = self.tenant_tx(tenant).await?;
        sqlx::query("SELECT 1 FROM midas.packages WHERE id = $1 FOR UPDATE")
            .bind(package)
            .execute(&mut *tx)
            .await?;
        let row = find(&mut tx, package).await?;
        let gone = match (row.status.as_str(), &row.sha256) {
            ("uploading", _) => {
                sqlx::query("DELETE FROM midas.packages WHERE id = $1")
                    .bind(package)
                    .execute(&mut *tx)
                    .await?;
                Some(store.partial(tenant, package))
            }
            ("ready", Some(sha256)) => {
                sqlx::query("UPDATE midas.packages SET status = 'archived' WHERE id = $1")
                    .bind(package)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM midas.patch_approvals WHERE update_id = $1")
                    .bind(row.update_id)
                    .execute(&mut *tx)
                    .await?;
                audit::append_tenant(
                    &mut tx,
                    &record(Action::PackageArchive, &identity, tenant, &row),
                )
                .await?;
                let needed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.packages WHERE sha256 = $1 AND status = 'ready')")
                    .bind(sha256).fetch_one(&mut *tx).await?;
                (!needed).then(|| store.file(tenant, sha256))
            }
            _ => return Err(AccessError::Conflict),
        };
        tx.commit().await?;
        if let Some(path) = gone {
            blocking(move || std::fs::remove_file(path)).await?;
        }
        self.assign_packages(tenant).await;
        Ok(())
    }

    /// Wakes the customer's connected devices, so each gets its assignment when that changed.
    pub(crate) async fn assign_packages(&self, tenant: Uuid) {
        self.refresh_policies(tenant).await;
    }

    /// The packages approved for a device, in the messages that tell it so.
    pub(crate) async fn package_assignment(&self, identity: AgentIdentity) -> Result<Vec<Body>> {
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let rows: Vec<Row> = sqlx::query_as(row_sql!("WHERE p.status = 'ready' AND EXISTS (SELECT 1 FROM midas.patch_approvals a WHERE a.update_id = p.update_id AND (a.level = 'tenant' OR EXISTS (SELECT 1 FROM midas.device_group_members g WHERE g.device_id = $1 AND g.group_id = a.scope_id))) ORDER BY p.created_at, p.id LIMIT $2"))
            .bind(identity.device).bind(MAX_PACKAGES as i64).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        let packages = rows.iter().map(Row::package).collect::<Result<Vec<_>>>()?;
        let mut parts: Vec<Vec<Package>> =
            packages.chunks(PACKAGES_SENT).map(<[_]>::to_vec).collect();
        if parts.is_empty() {
            parts.push(Vec::new());
        }
        let count = parts.len();
        Ok(parts
            .into_iter()
            .enumerate()
            .map(|(index, packages)| {
                Body::PackageAssignment(Assignment {
                    first: index == 0,
                    last: index + 1 == count,
                    packages,
                })
            })
            .collect())
    }

    /// Opens a package file for a device an approval covers, from `start` on.
    pub(crate) async fn open_package(
        &self,
        identity: AgentIdentity,
        sha256: &[u8],
        start: u64,
    ) -> Result<(tokio::io::Take<tokio::fs::File>, u64)> {
        let store = self.package_store()?;
        let approved = self.package_assignment(identity).await?.iter().any(|part| {
            matches!(part, Body::PackageAssignment(part)
                if part.packages.iter().any(|package| package.sha256 == sha256))
        });
        let path = match approved {
            true => store.file(identity.tenant, sha256),
            false => self.open_release_file(identity, sha256).await?,
        };
        let failed = |error: io::Error| {
            tracing::error!(%error, "package file not readable");
            AccessError::Unavailable
        };
        let mut file = tokio::fs::File::open(path).await.map_err(failed)?;
        let size = file.metadata().await.map_err(failed)?.len();
        if start >= size {
            return Err(AccessError::InvalidInput);
        }
        file.seek(io::SeekFrom::Start(start))
            .await
            .map_err(failed)?;
        Ok((file.take(size - start), size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new() -> NewPackage {
        NewPackage {
            name: "Eszköz".into(),
            version: "1.0".into(),
            format: "exe".into(),
            signer: "Example Kft.".into(),
            unsigned: false,
            arguments: vec!["/S".into()],
            success_codes: vec![2],
            detect_name: "Eszköz".into(),
            detect_version: "1.0".into(),
            size: 10,
        }
    }

    #[test]
    fn a_package_needs_a_signer_or_an_explicit_waiver_and_a_way_to_detect_it() {
        assert!(new().valid());
        let changes: [fn(&mut NewPackage); 8] = [
            |package| package.signer.clear(),
            |package| package.unsigned = true,
            |package| package.detect_name.clear(),
            |package| package.format = "msi".into(),
            |package| package.format = "bat".into(),
            |package| package.arguments = vec!["a\nb".into()],
            |package| package.arguments = vec![" ".into()],
            |package| package.size = 0,
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut package = new();
            change(&mut package);
            assert!(!package.valid(), "{index}");
        }
        let mut msi = new();
        msi.format = "msi".into();
        (msi.detect_name, msi.detect_version) = (String::new(), String::new());
        assert!(!msi.valid(), "/S is no property");
        msi.arguments = vec!["ALLUSERS=1".into()];
        assert!(msi.valid());
        let mut unsigned = new();
        unsigned.signer.clear();
        unsigned.unsigned = true;
        assert!(unsigned.valid());
    }

    #[test]
    fn a_file_that_is_no_installer_has_no_product() {
        let path = std::env::temp_dir().join(format!("midas-msi-{}", Uuid::new_v4()));
        std::fs::write(&path, b"not an installer").unwrap();
        assert_eq!(product_code(&path), None);
        std::fs::remove_file(&path).unwrap();
    }
}
