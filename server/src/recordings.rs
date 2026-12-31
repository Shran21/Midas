//! Recordings of remote sessions: which are expected, how they arrive, who may watch them and
//! when they go. On the disk every piece is sealed with a key made from the server's own.

use std::{
    io::{self, Read, Write},
    path::PathBuf,
    sync::Arc,
};

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use midas_protocol::{
    Body,
    policy::RECORDING_DAYS,
    recording::{Offer, PIECE, Part, Piece, Settled, Want},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
};

type Result<T> = std::result::Result<T, AccessError>;

const NONCE: usize = 24;
const SEAL: usize = NONCE + 16;
const LISTED: i64 = 200;
/// Whole parts are opened in memory, so only a few at a time.
const WATCHING: usize = 3;
const EXPIRED: i64 = 100;

pub struct Store {
    folder: PathBuf,
    cipher: XChaCha20Poly1305,
    total: u64,
    watching: Semaphore,
}

impl Store {
    /// `folder` is an existing private directory; `key` is the server's own secret.
    pub fn open(folder: PathBuf, key: &[u8; 32], total: u64) -> io::Result<Self> {
        if !folder.is_dir() {
            return Err(io::Error::other(
                "the recording directory must be an existing private directory",
            ));
        }
        let mut mac = <hmac::Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
            .map_err(|_| io::Error::other("recording key"))?;
        hmac::Mac::update(&mut mac, b"midas/recordings/v1");
        let own: Zeroizing<[u8; 32]> = Zeroizing::new(hmac::Mac::finalize(mac).into_bytes().into());
        Ok(Self {
            folder,
            cipher: XChaCha20Poly1305::new((&*own).into()),
            total,
            watching: Semaphore::new(WATCHING),
        })
    }

    fn place(&self, tenant: Uuid, recording: Uuid) -> PathBuf {
        self.folder
            .join(tenant.to_string())
            .join(recording.to_string())
    }

    fn file(&self, tenant: Uuid, recording: Uuid, part: u32) -> PathBuf {
        self.place(tenant, recording)
            .join(format!("{part:03}.sealed"))
    }

    /// Binds a piece to its place, so that pieces cannot be exchanged.
    fn context(recording: Uuid, part: u32, index: u64) -> Vec<u8> {
        [
            b"midas/recording/v1/".as_slice(),
            recording.as_bytes(),
            &part.to_be_bytes(),
            &index.to_be_bytes(),
        ]
        .concat()
    }

    fn append(&self, tenant: Uuid, recording: Uuid, piece: &Piece) -> io::Result<()> {
        let path = self.file(tenant, recording, piece.part);
        let index = piece.offset / PIECE as u64;
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).map_err(|_| io::Error::other("no randomness"))?;
        let sealed = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &piece.data,
                    aad: &Self::context(recording, piece.part, index),
                },
            )
            .map_err(|_| io::Error::other("sealing"))?;
        let mut file = if index == 0 {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::File::create(&path)?
        } else {
            std::fs::OpenOptions::new().append(true).open(&path)?
        };
        file.write_all(&nonce)?;
        file.write_all(&sealed)?;
        if piece.data.len() < PIECE {
            file.sync_all()?;
        }
        Ok(())
    }

    fn read(&self, tenant: Uuid, recording: Uuid, part: u32, bytes: u64) -> io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(self.file(tenant, recording, part))?;
        let mut film = Vec::with_capacity(bytes as usize);
        let mut index = 0;
        loop {
            let mut sealed = Vec::with_capacity(PIECE + SEAL);
            (&mut file)
                .take((PIECE + SEAL) as u64)
                .read_to_end(&mut sealed)?;
            if sealed.is_empty() {
                break;
            }
            let (nonce, sealed) = sealed
                .split_first_chunk::<NONCE>()
                .ok_or_else(|| io::Error::other("a recording was cut"))?;
            film.extend(
                self.cipher
                    .decrypt(
                        &XNonce::from(*nonce),
                        Payload {
                            msg: sealed,
                            aad: &Self::context(recording, part, index),
                        },
                    )
                    .map_err(|_| io::Error::other("a recording was changed"))?,
            );
            index += 1;
        }
        if film.len() as u64 != bytes {
            return Err(io::Error::other("a recording was cut"));
        }
        Ok(film)
    }

    fn remove(&self, tenant: Uuid, recording: Uuid) -> io::Result<()> {
        match std::fs::remove_dir_all(self.place(tenant, recording)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AccessError::Unavailable)?
        .map_err(|error| {
            tracing::error!(%error, "a recording could not be read or written");
            AccessError::Unavailable
        })
}

/// One recording on its way from an agent.
pub struct Arrival {
    id: Uuid,
    offer: Offer,
    part: usize,
    offset: u64,
    hash: Sha256,
}

impl Arrival {
    fn want(&self) -> Body {
        Body::RecordingWant(Want {
            recording: self.id.as_bytes().to_vec(),
            part: self.part as u32,
            offset: self.offset,
        })
    }
}

fn settled(id: Uuid) -> Body {
    Body::RecordingSettled(Settled {
        recording: id.as_bytes().to_vec(),
    })
}

#[derive(Debug, Serialize)]
pub struct PartView {
    pub after_ms: i64,
    pub length_ms: Option<i64>,
    pub width: i32,
    pub height: i32,
    pub bytes: i64,
}

#[derive(Debug, Serialize)]
pub struct RecordingView {
    pub id: Uuid,
    pub device_id: Uuid,
    pub device_name: String,
    pub operator_name: Option<String>,
    pub started_at: i64,
    /// Empty while it still waits on the device.
    pub kept_at: Option<i64>,
    /// False when it was cut off, such as by a power failure.
    pub complete: bool,
    pub expires_at: i64,
    pub parts: Vec<PartView>,
}

struct Row {
    id: Uuid,
    device_id: Uuid,
    device_name: String,
    operator_name: Option<String>,
    started_at: i64,
    kept_at: Option<i64>,
    complete: bool,
    expires_at: i64,
}
crate::database::postgres_row!(Row {
    id,
    device_id,
    device_name,
    operator_name,
    started_at,
    kept_at,
    complete,
    expires_at
});

/// The customer's rule: for how many days recordings are kept, and none without one.
pub(crate) async fn days(tx: &mut sqlx::PgConnection) -> std::result::Result<i32, sqlx::Error> {
    crate::retention::days(tx, &RECORDING_DAYS).await
}

impl Enrollment {
    /// Where recordings are kept; without it none can be made. Later calls are ignored.
    pub fn set_recordings(&self, store: Store) {
        let _ = self.recordings.set(Arc::new(store));
    }

    fn recording_store(&self) -> Result<Arc<Store>> {
        self.recordings
            .get()
            .cloned()
            .ok_or(AccessError::Unavailable)
    }

    /// Whether a session with this device may be recorded: the customer wants it, and the agent
    /// can leave out what must not be in it.
    pub(crate) async fn may_record(&self, tenant: Uuid, device: Uuid) -> Result<bool> {
        if self.recordings.get().is_none() {
            return Ok(false);
        }
        let mut tx = self.tenant_tx(tenant).await?;
        let able: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.devices WHERE id = $1 AND NOT quick AND $2 = ANY(capabilities))")
            .bind(device).bind(midas_protocol::remote::RECORDING_CAPABILITY)
            .fetch_one(&mut *tx).await?;
        let days = days(&mut tx).await?;
        tx.commit().await?;
        Ok(able && days > 0)
    }

    /// A session that is recorded has started.
    pub(crate) async fn expect_recording(
        &self,
        (tenant, device, operator): (Uuid, Uuid, Uuid),
        id: Uuid,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let days = days(&mut tx).await?.max(1);
        sqlx::query("INSERT INTO midas.recordings (tenant_id, id, device_id, operator_id, keep_days) VALUES ($1, $2, $3, $4, $5)")
            .bind(tenant).bind(id).bind(device).bind(operator).bind(days)
            .execute(&mut *tx).await?;
        let mut event = Event::new(
            Action::RecordingStart,
            Outcome::Success,
            Actor::operator(operator),
        )
        .detail("recording", id.to_string())
        .detail("keep_days", days);
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The agent offers a recording; the answer asks for its first piece or lets go of it.
    pub(crate) async fn recording_offered(
        &self,
        identity: AgentIdentity,
        offer: Offer,
    ) -> Result<(Option<Arrival>, Option<Body>)> {
        if !offer.valid() {
            return Err(AccessError::InvalidInput);
        }
        let id = Uuid::from_slice(&offer.recording).map_err(|_| AccessError::InvalidInput)?;
        let store = self.recording_store()?;
        let mut tx = self.tenant_tx(identity.tenant).await?;
        let expected: Option<(bool, i64)> = sqlx::query_as("SELECT r.kept_at IS NOT NULL, (SELECT count(*) FROM midas.recording_parts p WHERE p.recording_id = r.id) FROM midas.recordings r WHERE r.id = $1 AND r.device_id = $2")
            .bind(id).bind(identity.device).fetch_optional(&mut *tx).await?;
        let used: i64 =
            sqlx::query_scalar("SELECT coalesce(sum(bytes), 0)::bigint FROM midas.recording_parts")
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        let Some((false, arrived)) = expected else {
            return Ok((None, Some(settled(id))));
        };
        let size: u64 = offer.parts.iter().map(|part| part.bytes).sum();
        if used.unsigned_abs().saturating_add(size) > store.total {
            tracing::error!(tenant = %identity.tenant, "no room for a recording; it waits on the device");
            return Ok((None, None));
        }
        let arrival = Arrival {
            id,
            part: arrived as usize,
            offset: 0,
            hash: Sha256::new(),
            offer,
        };
        self.next_part(identity, arrival).await
    }

    /// Goes past what is empty, and closes the recording after its last part.
    async fn next_part(
        &self,
        identity: AgentIdentity,
        mut arrival: Arrival,
    ) -> Result<(Option<Arrival>, Option<Body>)> {
        while let Some(part) = arrival.offer.parts.get(arrival.part) {
            if part.bytes > 0 {
                let want = arrival.want();
                return Ok((Some(arrival), Some(want)));
            }
            let part = part.clone();
            self.part_arrived(identity, arrival.id, arrival.part, &part)
                .await?;
            arrival.part += 1;
        }
        let mut tx = self.tenant_tx(identity.tenant).await?;
        sqlx::query("UPDATE midas.recordings SET kept_at = clock_timestamp(), complete = $2 WHERE id = $1 AND kept_at IS NULL")
            .bind(arrival.id).bind(arrival.offer.done).execute(&mut *tx).await?;
        let size: u64 = arrival.offer.parts.iter().map(|part| part.bytes).sum();
        let mut event = Event::new(Action::RecordingKept, Outcome::Success, Actor::SYSTEM)
            .detail("recording", arrival.id.to_string())
            .detail("parts", arrival.offer.parts.len())
            .detail("bytes", size)
            .detail("complete", arrival.offer.done);
        event.tenant = Some(identity.tenant);
        event.device = Some(identity.device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok((None, Some(settled(arrival.id))))
    }

    async fn part_arrived(
        &self,
        identity: AgentIdentity,
        recording: Uuid,
        number: usize,
        part: &Part,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(identity.tenant).await?;
        sqlx::query("INSERT INTO midas.recording_parts (tenant_id, recording_id, part, after_ms, length_ms, width, height, bytes) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(identity.tenant).bind(recording).bind(number as i32)
            .bind(part.after as i64).bind(part.length.map(|length| length as i64))
            .bind(part.width as i32).bind(part.height as i32).bind(part.bytes as i64)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Takes the piece that was asked for; anything else ends the arrival.
    pub(crate) async fn recording_piece(
        &self,
        identity: AgentIdentity,
        mut arrival: Arrival,
        piece: Piece,
    ) -> Result<(Option<Arrival>, Option<Body>)> {
        let store = self.recording_store()?;
        let part = arrival
            .offer
            .parts
            .get(arrival.part)
            .cloned()
            .ok_or(AccessError::InvalidInput)?;
        let expected = (part.bytes - arrival.offset).min(PIECE as u64);
        if piece.recording != arrival.id.as_bytes()
            || piece.part as usize != arrival.part
            || piece.offset != arrival.offset
            || piece.data.len() as u64 != expected
        {
            return Err(AccessError::InvalidInput);
        }
        arrival.hash.update(&piece.data);
        arrival.offset += expected;
        let (tenant, id) = (identity.tenant, arrival.id);
        blocking(move || store.append(tenant, id, &piece)).await?;
        if arrival.offset < part.bytes {
            let want = arrival.want();
            return Ok((Some(arrival), Some(want)));
        }
        let hash = std::mem::take(&mut arrival.hash).finalize();
        if hash.as_slice() != part.sha256 {
            tracing::warn!(recording = %id, "a part of a recording arrived damaged");
            return Err(AccessError::InvalidInput);
        }
        self.part_arrived(identity, id, arrival.part, &part).await?;
        arrival.part += 1;
        arrival.offset = 0;
        self.next_part(identity, arrival).await
    }

    pub async fn recordings(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
    ) -> Result<Vec<RecordingView>> {
        self.policy_operator(sessions, token, tenant, Permission::RecordingRead, false)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let days = days(&mut tx).await?;
        let rows: Vec<Row> = sqlx::query_as("SELECT r.id, r.device_id, d.name AS device_name, o.display_name AS operator_name, extract(epoch FROM r.started_at)::bigint AS started_at, extract(epoch FROM r.kept_at)::bigint AS kept_at, r.complete, extract(epoch FROM r.started_at + make_interval(days => CASE WHEN $2 > 0 THEN least(r.keep_days, $2) ELSE r.keep_days END))::bigint AS expires_at FROM midas.recordings r JOIN midas.devices d ON d.id = r.device_id LEFT JOIN midas.operators o ON o.id = r.operator_id ORDER BY r.started_at DESC, r.id LIMIT $1")
            .bind(LISTED).bind(days).fetch_all(&mut *tx).await?;
        let mut views = Vec::new();
        for row in rows {
            let parts: Vec<(i64, Option<i64>, i32, i32, i64)> = sqlx::query_as("SELECT after_ms, length_ms, width, height, bytes FROM midas.recording_parts WHERE recording_id = $1 ORDER BY part")
                .bind(row.id).fetch_all(&mut *tx).await?;
            views.push(RecordingView {
                id: row.id,
                device_id: row.device_id,
                device_name: row.device_name,
                operator_name: row.operator_name,
                started_at: row.started_at,
                kept_at: row.kept_at,
                complete: row.complete,
                expires_at: row.expires_at,
                parts: parts
                    .into_iter()
                    .map(|(after_ms, length_ms, width, height, bytes)| PartView {
                        after_ms,
                        length_ms,
                        width,
                        height,
                        bytes,
                    })
                    .collect(),
            });
        }
        tx.commit().await?;
        Ok(views)
    }

    /// One part as a film. Who watched it is recorded before it is handed out.
    pub async fn watch_recording(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        (tenant, recording, part): (Uuid, Uuid, u32),
    ) -> Result<Vec<u8>> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::RecordingRead, true)
            .await?;
        let store = self.recording_store()?;
        let number = i32::try_from(part).map_err(|_| AccessError::InvalidInput)?;
        let mut tx = self.tenant_tx(tenant).await?;
        let found: Option<(i64, Uuid)> = sqlx::query_as("SELECT p.bytes, r.device_id FROM midas.recording_parts p JOIN midas.recordings r ON r.id = p.recording_id WHERE p.recording_id = $1 AND p.part = $2 AND r.kept_at IS NOT NULL")
            .bind(recording).bind(number).fetch_optional(&mut *tx).await?;
        let (bytes, device) = found.ok_or(AccessError::Denied)?;
        let mut event = Event::new(
            Action::RecordingView,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("recording", recording.to_string())
        .detail("part", part);
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        let _turn = store
            .watching
            .acquire()
            .await
            .map_err(|_| AccessError::Unavailable)?;
        let own = store.clone();
        blocking(move || own.read(tenant, recording, part, bytes.unsigned_abs())).await
    }

    pub async fn delete_recording(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        recording: Uuid,
    ) -> Result<()> {
        let identity = self
            .policy_operator(sessions, token, tenant, Permission::RecordingManage, true)
            .await?;
        let store = self.recording_store()?;
        self.drop_recording(&store, tenant, recording, Actor::session(&identity))
            .await
    }

    async fn drop_recording(
        &self,
        store: &Arc<Store>,
        tenant: Uuid,
        recording: Uuid,
        actor: Actor,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(tenant).await?;
        let device: Option<Uuid> =
            sqlx::query_scalar("DELETE FROM midas.recordings WHERE id = $1 RETURNING device_id")
                .bind(recording)
                .fetch_optional(&mut *tx)
                .await?;
        let device = device.ok_or(AccessError::Denied)?;
        let action = match actor.operator {
            Some(_) => Action::RecordingDelete,
            None => Action::RecordingExpire,
        };
        let mut event =
            Event::new(action, Outcome::Success, actor).detail("recording", recording.to_string());
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        // The files go first: an entry without a film can be removed again, a film without an
        // entry would stay for ever.
        let own = store.clone();
        blocking(move || own.remove(tenant, recording)).await?;
        tx.commit().await?;
        Ok(())
    }

    /// One round over a customer's recordings whose time is over; how many went.
    pub(crate) async fn expire_recordings(&self, tenant: Uuid) -> Result<u64> {
        let Ok(store) = self.recording_store() else {
            return Ok(0);
        };
        let mut tx = self.tenant_tx(tenant).await?;
        let days = days(&mut tx).await?;
        // Turning recordings off does not delete those made earlier before their time.
        let over: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM midas.recordings WHERE started_at < clock_timestamp() - make_interval(days => CASE WHEN $1 > 0 THEN least(keep_days, $1) ELSE keep_days END) LIMIT $2")
            .bind(days).bind(EXPIRED).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        let mut gone = 0;
        for recording in over {
            self.drop_recording(&store, tenant, recording, Actor::SYSTEM)
                .await?;
            gone += 1;
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn films_are_sealed_and_neither_changed_cut_nor_exchanged() {
        let folder = std::env::temp_dir().join(format!("midas-films-{}", Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let store = Store::open(folder.clone(), &[7; 32], 1 << 30).unwrap();
        let (tenant, recording) = (Uuid::new_v4(), Uuid::new_v4());
        let film: Vec<u8> = (0..PIECE + 500).map(|at| (at % 251) as u8).collect();
        for part in [0, 1] {
            for (index, data) in film.chunks(PIECE).enumerate() {
                let piece = Piece {
                    recording: recording.as_bytes().to_vec(),
                    part,
                    offset: (index * PIECE) as u64,
                    data: data.to_vec(),
                };
                store.append(tenant, recording, &piece).unwrap();
            }
        }
        let read = |store: &Store, part| store.read(tenant, recording, part, film.len() as u64);
        assert_eq!(read(&store, 0).unwrap(), film);
        let path = store.file(tenant, recording, 0);
        let sealed = std::fs::read(&path).unwrap();
        assert!(!sealed.windows(64).any(|part| part == &film[..64]));
        let other = Store::open(folder.clone(), &[8; 32], 1 << 30).unwrap();
        assert!(read(&other, 0).is_err(), "another server's key");
        std::fs::write(&path, &sealed[..PIECE + SEAL]).unwrap();
        assert!(read(&store, 0).is_err(), "cut at the end of a piece");
        let mut changed = sealed.clone();
        changed[100] ^= 1;
        std::fs::write(&path, changed).unwrap();
        assert!(read(&store, 0).is_err());
        std::fs::rename(store.file(tenant, recording, 1), &path).unwrap();
        assert!(read(&store, 0).is_err(), "another part in its place");
        store.remove(tenant, recording).unwrap();
        store.remove(tenant, recording).unwrap();
        assert!(!store.place(tenant, recording).exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
