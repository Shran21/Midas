//! Signed checkpoints of the audit chains, handed to places the server's administrators do not
//! control. Whoever keeps them can show later that the log was rewritten, thinned or cut short.

use std::{io::Write, path::PathBuf, sync::Arc, time::Duration};

use base64::Engine;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio_rustls::TlsConnector;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    alerts::{Mailer, backoff},
    audit::{self, Verification},
    database::{Database, driver as sqlx},
};

const FORMAT: u32 = 1;
const DOMAIN: &[u8] = b"midas audit checkpoint v1\0";
const PLATFORM: &str = "platform";
/// Without any new event there is still a sign of life once a day.
const QUIET_SECONDS: f64 = 86_400.0;
const MAX_DOCUMENT: usize = 8 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chain {
    /// `platform`, or the identifier of a customer.
    pub chain: String,
    pub length: i64,
    pub head: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub midas_audit_checkpoint: u32,
    pub server: String,
    pub number: i64,
    pub created_at: String,
    /// Hash of the previous checkpoint's body, so that a missing one is noticed.
    pub previous: String,
    pub chains: Vec<Chain>,
    /// Only the first one after the server returned to a backup has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<Restored>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restored {
    pub backup_at: String,
    /// The last checkpoint the backup knew; those between it and this one tell of a lost past.
    pub after: i64,
}

/// What leaves the server: the exact signed text, its signature and the key to compare.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub body: String,
    pub signature: String,
    pub public_key: String,
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn decode(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
}

fn signed(domain: &[u8], body: &str) -> Vec<u8> {
    [domain, body.as_bytes()].concat()
}

/// The auditor's key as text, back in its own form.
pub fn public_key(text: &str) -> Result<Vec<u8>, &'static str> {
    decode(text)
        .filter(|key| key.len() == 32)
        .ok_or("the key is not an audit key of a MIDAS server")
}

pub struct Signer(Ed25519KeyPair);

impl Signer {
    pub fn new(seed: &[u8; 32]) -> Result<Self, &'static str> {
        Ed25519KeyPair::from_seed_unchecked(seed)
            .map(Self)
            .map_err(|_| "the audit key is not usable")
    }

    /// Goes to the auditor, who needs it to tell our checkpoints from forged ones.
    pub fn public_key(&self) -> String {
        encode(self.0.public_key().as_ref())
    }

    pub fn document(&self, body: String) -> Document {
        self.seal(DOMAIN, body)
    }

    /// The domain keeps a signature from being taken for one of another kind.
    pub fn seal(&self, domain: &[u8], body: String) -> Document {
        Document {
            signature: encode(self.0.sign(&signed(domain, &body)).as_ref()),
            public_key: self.public_key(),
            body,
        }
    }
}

impl Document {
    /// The text, when this very key signed it.
    pub fn open(self, domain: &[u8], key: &[u8]) -> Option<String> {
        let signature = decode(&self.signature)?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&signed(domain, &self.body), &signature)
            .ok()?;
        Some(self.body)
    }
}

/// A receiver that only takes new checkpoints, such as a log archive or write-once storage.
pub struct Receiver {
    host: String,
    port: u16,
    path: String,
    token: Option<Zeroizing<String>>,
    tls: Arc<ClientConfig>,
}

impl Receiver {
    pub fn new(
        url: &webauthn_rs::prelude::Url,
        token: Option<Zeroizing<String>>,
        roots: RootCertStore,
    ) -> Result<Self, &'static str> {
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
            return Err("the audit receiver must be an https:// address without a password");
        }
        let mut tls =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|_| "TLS is not available")?
                .with_root_certificates(roots)
                .with_no_client_auth();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            host: url
                .host_str()
                .ok_or("the audit receiver has no host")?
                .into(),
            port: url.port().unwrap_or(443),
            path: match url.query() {
                Some(query) => format!("{}?{query}", url.path()),
                None => url.path().to_owned(),
            },
            token,
            tls: Arc::new(tls),
        })
    }

    async fn send(&self, number: i64, text: &str) -> Result<(), String> {
        let exchange = async {
            let name = ServerName::try_from(self.host.clone()).map_err(|_| "address")?;
            let tcp = tokio::net::TcpStream::connect((self.host.as_str(), self.port))
                .await
                .map_err(|_| "connect")?;
            let tls = TlsConnector::from(self.tls.clone())
                .connect(name, tcp)
                .await
                .map_err(|_| "tls")?;
            let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
                .await
                .map_err(|_| "http")?;
            let driver = tokio::spawn(connection);
            let mut request = Request::post(self.path.as_str())
                .header(header::HOST, self.host.as_str())
                .header(header::CONTENT_TYPE, "application/json")
                .header("idempotency-key", format!("midas-audit-{number}"));
            if let Some(token) = &self.token {
                let mut value = header::HeaderValue::from_str(&format!("Bearer {}", token.trim()))
                    .map_err(|_| "token")?;
                value.set_sensitive(true);
                request = request.header(header::AUTHORIZATION, value);
            }
            let request = request
                .body(Full::new(Bytes::from(text.to_owned())))
                .map_err(|_| "http")?;
            let status = match sender.send_request(request).await {
                Ok(response) => {
                    let status = response.status();
                    let _ = Limited::new(response.into_body(), 16 << 10).collect().await;
                    Ok(status)
                }
                Err(_) => Err("http"),
            };
            driver.abort();
            status
        };
        match tokio::time::timeout(Duration::from_secs(20), exchange).await {
            Ok(Ok(status)) if status.is_success() => Ok(()),
            Ok(Ok(status)) => Err(format!("status_{}", status.as_u16())),
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Err("timeout".into()),
        }
    }
}

/// Where the copies go; each has to be out of reach for whoever could change the database.
pub enum Sink {
    Folder(PathBuf),
    Https(Box<Receiver>),
    Mail(String),
}

impl Sink {
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Folder(_) => "folder",
            Self::Https(_) => "https",
            Self::Mail(_) => "mail",
        }
    }
}

pub fn file_name(number: i64) -> String {
    format!("midas-audit-{number:09}.json")
}

pub fn number(file: &str) -> Option<i64> {
    file.strip_prefix("midas-audit-")?
        .strip_suffix(".json")?
        .parse()
        .ok()
}

/// Creates the file once; an existing one is never touched.
fn write_once(folder: &std::path::Path, number: i64, text: &str) -> Result<(), String> {
    let path = folder.join(file_name(number));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|_| "write".into()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            match std::fs::read(&path) {
                Ok(there) if there == text.as_bytes() => Ok(()),
                _ => Err("occupied".into()),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err("missing_folder".into()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Err("denied".into()),
        Err(_) => Err("write".into()),
    }
}

pub struct Checkpoints {
    pool: PgPool,
    signer: Signer,
    server: String,
    every: Duration,
    sinks: Vec<Sink>,
    mailer: Arc<Mailer>,
}

impl Checkpoints {
    pub fn new(
        database: &Database,
        signer: Signer,
        server: String,
        every: Duration,
        sinks: Vec<Sink>,
        mailer: Arc<Mailer>,
    ) -> Self {
        Self {
            pool: database.pool().clone(),
            signer,
            server,
            every,
            sinks,
            mailer,
        }
    }

    pub async fn tick(&self) -> Result<(), sqlx::Error> {
        self.create().await?;
        self.deliver().await
    }

    /// Makes the next checkpoint when it is due; its number, or nothing.
    pub async fn create(&self) -> Result<Option<i64>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('midas.audit_checkpoint', 0))")
            .execute(&mut *tx)
            .await?;
        let last: Option<(i64, String, String, f64)> = sqlx::query_as("SELECT number, body, encode(hash, 'hex'), extract(epoch FROM clock_timestamp() - created_at)::float8 FROM midas.audit_checkpoints ORDER BY number DESC LIMIT 1")
            .fetch_optional(&mut *tx).await?;
        let restored: Option<(i64, i64, String)> = sqlx::query_as("SELECT last_checkpoint, next_checkpoint, to_char(backup_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') FROM midas.restorations ORDER BY restored_at DESC LIMIT 1")
            .fetch_optional(&mut *tx).await?;
        let known = last.as_ref().map_or(0, |(number, ..)| *number);
        let restored = restored.filter(|(_, next, _)| known < *next);
        let (mut number, before, previous) = match last {
            Some((number, body, hash, age)) => {
                if age < self.every.as_secs_f64() && restored.is_none() {
                    return Ok(None);
                }
                let before = serde_json::from_str::<Body>(&body).map(|body| body.chains);
                (
                    number + 1,
                    before.ok().filter(|_| age < QUIET_SECONDS),
                    hash,
                )
            }
            None => (1, None, "0".repeat(64)),
        };
        let restored = restored.map(|(after, next, backup_at)| {
            number = next;
            Restored { backup_at, after }
        });
        let chains = heads(&mut tx).await?;
        if chains.is_empty() || before.as_ref() == Some(&chains) {
            return Ok(None);
        }
        let created_at: String = sqlx::query_scalar("SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')")
            .fetch_one(&mut *tx).await?;
        let body = serde_json::to_string(&Body {
            midas_audit_checkpoint: FORMAT,
            server: self.server.clone(),
            number,
            created_at: created_at.clone(),
            previous,
            chains,
            restored,
        })
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let signature = decode(&self.signer.document(body.clone()).signature).unwrap_or_default();
        sqlx::query("INSERT INTO midas.audit_checkpoints (number, created_at, body, hash, signature) VALUES ($1, $2::text::timestamptz, $3, $4, $5)")
            .bind(number).bind(&created_at).bind(&body)
            .bind(Sha256::digest(body.as_bytes()).to_vec()).bind(signature)
            .execute(&mut *tx).await?;
        for sink in &self.sinks {
            sqlx::query("INSERT INTO midas.audit_deliveries (number, sink) VALUES ($1, $2)")
                .bind(number)
                .bind(sink.name())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        tracing::info!(number, "audit checkpoint created");
        Ok(Some(number))
    }

    /// Hands out what is still owed, oldest first; a place that fails is asked again later.
    pub async fn deliver(&self) -> Result<(), sqlx::Error> {
        for sink in &self.sinks {
            let due: Vec<(i64, String, i32)> = sqlx::query_as("SELECT c.number, c.body, d.attempts FROM midas.audit_deliveries d JOIN midas.audit_checkpoints c USING (number) WHERE d.sink = $1 AND d.delivered_at IS NULL AND d.next_attempt_at <= clock_timestamp() ORDER BY c.number LIMIT 20")
                .bind(sink.name()).fetch_all(&self.pool).await?;
            for (number, body, attempts) in due {
                let text = serde_json::to_string(&self.signer.document(body))
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))?
                    + "\n";
                let outcome = match sink {
                    Sink::Folder(folder) => write_once(folder, number, &text),
                    Sink::Https(receiver) => receiver.send(number, &text).await,
                    Sink::Mail(to) => self
                        .mailer
                        .send_file(
                            to,
                            &format!("MIDAS audit #{number} · {}", self.server),
                            "Aláírt ellenőrzőpont a MIDAS auditnaplójához. Őrizd meg változtatás nélkül: ezzel mutatható ki, ha a naplót utólag átírják vagy megcsonkítják.\n\nA signed checkpoint of the MIDAS audit log. Keep it unchanged: it can show whether the log was rewritten or cut short later.\n",
                            &file_name(number),
                            "application/json",
                            text.into_bytes(),
                        )
                        .await
                        .map_err(|_| "mail".into()),
                };
                match outcome {
                    Ok(()) => {
                        sqlx::query("UPDATE midas.audit_deliveries SET delivered_at = clock_timestamp(), attempts = attempts + 1, error = NULL WHERE sink = $1 AND number = $2")
                            .bind(sink.name()).bind(number).execute(&self.pool).await?;
                    }
                    Err(error) => {
                        tracing::error!(
                            sink = sink.name(),
                            number,
                            error,
                            "audit checkpoint not delivered"
                        );
                        sqlx::query("UPDATE midas.audit_deliveries SET attempts = attempts + 1, error = $3, next_attempt_at = clock_timestamp() + make_interval(secs => $4) WHERE sink = $1 AND number = $2")
                            .bind(sink.name()).bind(number).bind(&error).bind(backoff(attempts + 1))
                            .execute(&self.pool).await?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

async fn heads(connection: &mut sqlx::PgConnection) -> Result<Vec<Chain>, sqlx::Error> {
    let mut chains = Vec::new();
    let platform: Option<(i64, String)> = sqlx::query_as("SELECT sequence, encode(hash, 'hex') FROM midas.platform_audit ORDER BY sequence DESC LIMIT 1")
        .fetch_optional(&mut *connection).await?;
    if let Some((length, head)) = platform {
        chains.push(Chain {
            chain: PLATFORM.into(),
            length,
            head,
        });
    }
    for tenant in tenants(connection).await? {
        enter(connection, tenant).await?;
        let head: Option<(i64, String)> = sqlx::query_as("SELECT sequence, encode(hash, 'hex') FROM midas.tenant_audit WHERE tenant_id = $1 ORDER BY sequence DESC LIMIT 1")
            .bind(tenant).fetch_optional(&mut *connection).await?;
        if let Some((length, head)) = head {
            chains.push(Chain {
                chain: tenant.to_string(),
                length,
                head,
            });
        }
    }
    Ok(chains)
}

async fn tenants(connection: &mut sqlx::PgConnection) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT tenant_id FROM midas.audit_tenants ORDER BY tenant_id")
        .fetch_all(connection)
        .await
}

async fn enter(connection: &mut sqlx::PgConnection, tenant: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('midas.tenant_id', $1, true)")
        .bind(tenant.to_string())
        .execute(connection)
        .await
        .map(|_| ())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Copy {
    pub sink: String,
    /// The newest checkpoint this place has, and since when.
    pub number: Option<i64>,
    pub delivered_at: Option<i64>,
    /// How many are still owed, and why the last attempt failed.
    pub waiting: i64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Covered {
    pub number: i64,
    pub created_at: i64,
    pub length: i64,
    /// Whether the entry the checkpoint names is still the same.
    pub matches: bool,
}

#[derive(Debug, Serialize)]
pub struct State {
    pub length: i64,
    pub first_invalid: Option<i64>,
    /// The newest checkpoint that mentions this chain.
    pub checkpoint: Option<Covered>,
    pub copies: Vec<Copy>,
}

/// The server's own view of a chain. Only the copies kept elsewhere can prove it.
pub(crate) async fn state(
    connection: &mut sqlx::PgConnection,
    tenant: Option<Uuid>,
    verified: Verification,
) -> Result<State, sqlx::Error> {
    let name = tenant.map_or_else(|| PLATFORM.to_owned(), |tenant| tenant.to_string());
    let last: Option<(i64, i64, String)> = sqlx::query_as("SELECT number, extract(epoch FROM created_at)::bigint, body FROM midas.audit_checkpoints ORDER BY number DESC LIMIT 1")
        .fetch_optional(&mut *connection).await?;
    let mut checkpoint = None;
    if let Some((number, created_at, body)) = last
        && let Some(chain) = serde_json::from_str::<Body>(&body)
            .ok()
            .and_then(|body| body.chains.into_iter().find(|chain| chain.chain == name))
    {
        checkpoint = Some(Covered {
            number,
            created_at,
            matches: hash_at(connection, tenant, chain.length).await?.as_deref()
                == Some(chain.head.as_str()),
            length: chain.length,
        });
    }
    Ok(State {
        length: verified.length,
        first_invalid: verified.first_invalid,
        checkpoint,
        copies: read_copies(connection).await?,
    })
}

/// How far each place outside this server is supplied.
pub async fn copies(database: &Database) -> Result<Vec<Copy>, sqlx::Error> {
    let mut connection = database.pool().acquire().await?;
    read_copies(&mut connection).await
}

async fn read_copies(connection: &mut sqlx::PgConnection) -> Result<Vec<Copy>, sqlx::Error> {
    type Row = (String, Option<i64>, Option<i64>, i64, Option<String>);
    let copies: Vec<Row> = sqlx::query_as("SELECT sink, max(number) FILTER (WHERE delivered_at IS NOT NULL), extract(epoch FROM max(delivered_at))::bigint, count(*) FILTER (WHERE delivered_at IS NULL), max(error) FILTER (WHERE delivered_at IS NULL) FROM midas.audit_deliveries GROUP BY sink ORDER BY sink")
        .fetch_all(connection).await?;
    Ok(copies
        .into_iter()
        .map(|(sink, number, delivered_at, waiting, error)| Copy {
            sink,
            number,
            delivered_at,
            waiting,
            error,
        })
        .collect())
}

async fn hash_at(
    connection: &mut sqlx::PgConnection,
    tenant: Option<Uuid>,
    sequence: i64,
) -> Result<Option<String>, sqlx::Error> {
    match tenant {
        Some(tenant) => {
            sqlx::query_scalar("SELECT encode(hash, 'hex') FROM midas.tenant_audit WHERE tenant_id = $1 AND sequence = $2")
                .bind(tenant).bind(sequence).fetch_optional(connection).await
        }
        None => {
            sqlx::query_scalar("SELECT encode(hash, 'hex') FROM midas.platform_audit WHERE sequence = $1")
                .bind(sequence).fetch_optional(connection).await
        }
    }
}

/// Checkpoints brought back from outside, checked against the auditor's key.
#[derive(Debug, Default)]
pub struct Evidence {
    bodies: Vec<Body>,
    /// Files that are no checkpoint, or not one of this server.
    pub rejected: Vec<String>,
    /// Numbers nobody kept, so what happened around them is less certain.
    pub absent: Vec<i64>,
    /// Two checkpoints of the same number, or one that does not follow from the one before it.
    pub contradictions: Vec<i64>,
    /// Returns to a backup, each with what the log had held by then.
    pub setbacks: Vec<Setback>,
}

/// The server went back to a backup, and what was logged after it is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setback {
    pub number: i64,
    pub at: String,
    pub backup_at: String,
    /// Each chain with the entries that kept checkpoints prove to be lost.
    pub lost: Vec<(String, i64, i64)>,
}

impl Evidence {
    pub fn read(
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
        public_key: &str,
    ) -> Result<Self, &'static str> {
        let key = self::public_key(public_key)?;
        let mut evidence = Self::default();
        let mut found = std::collections::BTreeMap::<i64, (String, Body)>::new();
        for (name, bytes) in files {
            let checked = (bytes.len() <= MAX_DOCUMENT)
                .then(|| serde_json::from_slice::<Document>(&bytes).ok())
                .flatten()
                .and_then(|document| document.open(DOMAIN, &key))
                .and_then(|text| {
                    let body: Body = serde_json::from_str(&text).ok()?;
                    (body.midas_audit_checkpoint == FORMAT && body.number > 0)
                        .then_some((text, body))
                });
            let Some((text, body)) = checked else {
                evidence.rejected.push(name);
                continue;
            };
            match found.get(&body.number) {
                Some((other, _)) if *other != text => evidence.contradictions.push(body.number),
                Some(_) => {}
                None => {
                    found.insert(body.number, (text, body));
                }
            }
        }
        let mut before: Option<(i64, String)> = None;
        let mut hashes = std::collections::HashMap::<i64, String>::new();
        for (number, (text, body)) in found {
            if let Some(restored) = &body.restored {
                evidence.set_back(&body, restored);
                evidence.absent.retain(|absent| *absent <= restored.after);
                let last = evidence.bodies.last().map_or(0, |body| body.number);
                evidence
                    .absent
                    .extend((last + 1..=restored.after).filter(|gap| !hashes.contains_key(gap)));
                evidence.absent.sort_unstable();
                evidence.absent.dedup();
                if restored.after >= number
                    || hashes
                        .get(&restored.after)
                        .is_some_and(|hash| *hash != body.previous)
                {
                    evidence.contradictions.push(number);
                }
            } else if let Some((last, hash)) = &before {
                evidence.absent.extend(last + 1..number);
                if last + 1 == number && *hash != body.previous {
                    evidence.contradictions.push(number);
                }
            } else {
                evidence.absent.extend(1..number);
            }
            let hash = hex::encode(Sha256::digest(text.as_bytes()));
            hashes.insert(number, hash.clone());
            before = Some((number, hash));
            evidence.bodies.push(body);
        }
        evidence.contradictions.sort_unstable();
        evidence.contradictions.dedup();
        Ok(evidence)
    }

    /// Sets the checkpoints of the lost past aside, after noting what they prove.
    fn set_back(&mut self, body: &Body, restored: &Restored) {
        let kept = self
            .bodies
            .partition_point(|body| body.number <= restored.after);
        let gone = self.bodies.split_off(kept);
        let length = |bodies: &[Body], name: &str| {
            let lengths = bodies.iter().flat_map(|body| &body.chains);
            lengths
                .filter(|chain| chain.chain == name)
                .map(|chain| chain.length)
                .max()
                .unwrap_or(0)
        };
        let names: std::collections::BTreeSet<_> = gone
            .iter()
            .flat_map(|body| &body.chains)
            .map(|chain| chain.chain.clone())
            .collect();
        self.setbacks.push(Setback {
            number: body.number,
            at: body.created_at.clone(),
            backup_at: restored.backup_at.clone(),
            lost: names
                .into_iter()
                .map(|name| {
                    let (from, to) = (length(&self.bodies, &name) + 1, length(&gone, &name));
                    (name, from, to)
                })
                .filter(|(_, from, to)| from <= to)
                .collect(),
        });
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    pub fn period(&self) -> Option<(&str, &str)> {
        Some((
            &self.bodies.first()?.created_at,
            &self.bodies.last()?.created_at,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An entry in this range is no longer the one it was.
    Rewritten,
    /// The end of the log is gone.
    CutShort,
    /// The whole chain is gone.
    Removed,
    /// The chain contradicts itself from this entry on.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub chain: String,
    pub kind: Kind,
    pub from: i64,
    pub to: i64,
    /// The checkpoint that shows it.
    pub shown_by: Option<(i64, String)>,
}

/// A customer the platform's own log says was deleted, as far as the evidence knew it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Departure {
    pub tenant: Uuid,
    pub at: String,
    pub entries: i64,
}

#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub departures: Vec<Departure>,
    pub chains: usize,
    pub entries: i64,
    /// Entries newer than the last checkpoint, which nothing outside covers yet.
    pub uncovered: i64,
}

/// The entry about a deletion counts only while no checkpoint contradicts what it says was there.
async fn departure(
    connection: &mut sqlx::PgConnection,
    tenant: Uuid,
    name: &str,
    evidence: &Evidence,
) -> Result<Option<Departure>, sqlx::Error> {
    let entry: Option<(String, i64, String)> = sqlx::query_as("SELECT to_char(occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), (details->>'entries')::bigint, details->>'head' FROM midas.platform_audit WHERE tenant_id = $1 AND action = 'tenant.delete' AND outcome = 'success' ORDER BY sequence DESC LIMIT 1")
        .bind(tenant)
        .fetch_optional(connection)
        .await?;
    let Some((at, entries, head)) = entry else {
        return Ok(None);
    };
    let fits = evidence
        .bodies
        .iter()
        .flat_map(|body| &body.chains)
        .filter(|chain| chain.chain == name)
        .all(|chain| chain.length < entries || (chain.length == entries && chain.head == head));
    Ok(fits.then_some(Departure {
        tenant,
        at,
        entries,
    }))
}

/// Holds the log against the evidence, and every chain against itself.
pub async fn compare(database: &Database, evidence: &Evidence) -> Result<Report, sqlx::Error> {
    let mut tx = database.pool().begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let mut names: Vec<String> = std::iter::once(PLATFORM.to_owned())
        .chain(tenants(&mut tx).await?.iter().map(Uuid::to_string))
        .collect();
    for chain in evidence.bodies.iter().flat_map(|body| &body.chains) {
        if !names.contains(&chain.chain) {
            names.push(chain.chain.clone());
        }
    }
    let mut report = Report::default();
    for name in names {
        let tenant = match name.as_str() {
            PLATFORM => None,
            other => match Uuid::parse_str(other) {
                Ok(tenant) => Some(tenant),
                Err(_) => continue,
            },
        };
        if let Some(tenant) = tenant {
            enter(&mut tx, tenant).await?;
        }
        let verified = audit::verify(&mut tx, tenant)
            .await
            .map_err(|_| sqlx::Error::Protocol("the chain could not be read".into()))?;
        let mut proven = 0;
        let mut shown = None;
        for body in &evidence.bodies {
            let Some(chain) = body.chains.iter().find(|chain| chain.chain == name) else {
                continue;
            };
            let by = Some((body.number, body.created_at.clone()));
            let found = hash_at(&mut tx, tenant, chain.length).await?;
            if found.as_deref() == Some(chain.head.as_str()) {
                proven = proven.max(chain.length);
                continue;
            }
            let (kind, from) = match found {
                Some(_) => (Kind::Rewritten, proven + 1),
                None if verified.length == 0 => (Kind::Removed, 1),
                None => (Kind::CutShort, verified.length + 1),
            };
            // The first contradiction dates it best; a longer cut replaces a shorter one.
            match &mut shown {
                None => {
                    shown = Some(Finding {
                        chain: name.clone(),
                        kind,
                        from,
                        to: chain.length,
                        shown_by: by,
                    });
                }
                Some(finding) if kind != Kind::Rewritten && finding.kind == kind => {
                    finding.to = finding.to.max(chain.length);
                }
                Some(_) => {}
            }
        }
        if let Some(tenant) = tenant
            && verified.length == 0
            && shown.is_some()
            && let Some(departure) = departure(&mut tx, tenant, &name, evidence).await?
        {
            report.departures.push(departure);
            shown = None;
        }
        if let Some(first) = verified.first_invalid {
            report.findings.push(Finding {
                chain: name.clone(),
                kind: Kind::Broken,
                from: first,
                to: verified.length,
                shown_by: None,
            });
        }
        report.findings.extend(shown);
        report.chains += usize::from(verified.length > 0);
        report.entries += verified.length;
        report.uncovered += verified.length - proven.min(verified.length);
    }
    tx.commit().await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(number: i64, previous: &str) -> String {
        serde_json::to_string(&Body {
            midas_audit_checkpoint: FORMAT,
            server: "https://midas.example".into(),
            number,
            created_at: format!("2026-12-31T0{number}:00:00Z"),
            previous: previous.into(),
            chains: vec![Chain {
                chain: PLATFORM.into(),
                length: number * 10,
                head: "ab".repeat(32),
            }],
            restored: None,
        })
        .unwrap()
    }

    fn file(signer: &Signer, name: &str, body: &str) -> (String, Vec<u8>) {
        let document = signer.document(body.to_owned());
        (name.into(), serde_json::to_vec(&document).unwrap())
    }

    #[test]
    fn evidence_is_only_what_our_key_signed_in_an_unbroken_row() {
        let (ours, other) = (
            Signer::new(&[1; 32]).unwrap(),
            Signer::new(&[2; 32]).unwrap(),
        );
        let one = body(1, &"0".repeat(64));
        let two = body(2, &hex::encode(Sha256::digest(&one)));
        let three = body(3, &hex::encode(Sha256::digest(&two)));
        let read = |files: Vec<_>| Evidence::read(files, &ours.public_key()).unwrap();
        let all = read(vec![
            file(&ours, "3", &three),
            file(&ours, "1", &one),
            file(&ours, "2", &two),
            file(&ours, "copy of 2", &two),
        ]);
        assert_eq!(all.len(), 3);
        assert!(all.rejected.is_empty() && all.absent.is_empty() && all.contradictions.is_empty());
        assert_eq!(
            all.period(),
            Some(("2026-12-31T01:00:00Z", "2026-12-31T03:00:00Z"))
        );

        let gap = read(vec![file(&ours, "1", &one), file(&ours, "3", &three)]);
        assert_eq!(gap.absent, [2]);
        assert_eq!(read(vec![file(&ours, "3", &three)]).absent, [1, 2]);

        let mut changed = ours.document(two.clone());
        changed.body = changed.body.replace("\"length\":20", "\"length\":19");
        let forged = read(vec![
            file(&other, "foreign", &two),
            ("changed".into(), serde_json::to_vec(&changed).unwrap()),
            ("noise".into(), b"{}".to_vec()),
        ]);
        assert!(forged.is_empty());
        assert_eq!(forged.rejected, ["foreign", "changed", "noise"]);

        // The same key telling two stories is worse than a missing file.
        let twice = read(vec![
            file(&ours, "1", &one),
            file(&ours, "2", &two),
            file(&ours, "2 again", &body(2, &"f".repeat(64))),
        ]);
        assert_eq!(twice.contradictions, [2]);
        let detached = read(vec![
            file(&ours, "1", &one),
            file(&ours, "2", &body(2, &"f".repeat(64))),
        ]);
        assert_eq!(detached.contradictions, [2]);
        assert!(Evidence::read(vec![], "short").is_err());
    }

    #[test]
    fn a_return_to_a_backup_shows_what_it_lost() {
        let signer = Signer::new(&[1; 32]).unwrap();
        let one = body(1, &"0".repeat(64));
        let two = body(2, &hex::encode(Sha256::digest(&one)));
        let three = body(3, &hex::encode(Sha256::digest(&two)));
        let returned = |previous: &str, after: i64| {
            let mut returned: Body = serde_json::from_str(&body(7, previous)).unwrap();
            returned.restored = Some(Restored {
                backup_at: "2026-12-31T01:30:00Z".into(),
                after,
            });
            serde_json::to_string(&returned).unwrap()
        };
        let read = |files: &[&String]| {
            let files = files.iter().map(|text| file(&signer, "x", text));
            Evidence::read(files, &signer.public_key()).unwrap()
        };
        let seven = returned(&hex::encode(Sha256::digest(&one)), 1);
        let evidence = read(&[&one, &two, &three, &seven]);
        assert_eq!(
            evidence.setbacks,
            [Setback {
                number: 7,
                at: "2026-12-31T07:00:00Z".into(),
                backup_at: "2026-12-31T01:30:00Z".into(),
                lost: vec![(PLATFORM.into(), 11, 30)],
            }]
        );
        assert_eq!(evidence.len(), 2, "the lost past is no evidence any more");
        assert!(evidence.absent.is_empty() && evidence.contradictions.is_empty());
        assert_eq!(read(&[&two, &seven]).absent, [1]);
        assert_eq!(read(&[&one, &seven]).setbacks[0].lost, []);
        for wrong in [returned(&"f".repeat(64), 1), returned(&"f".repeat(64), 7)] {
            assert_eq!(read(&[&one, &wrong]).contradictions, [7]);
        }
        assert!(!one.contains("restored"), "older readers know the others");
        assert_eq!(number(&file_name(41)), Some(41));
        assert_eq!(number("midas-audit-x.json"), None);
    }

    #[test]
    fn a_written_checkpoint_is_never_replaced() {
        let folder = std::env::temp_dir().join(format!("midas-checkpoint-{}", Uuid::new_v4()));
        assert_eq!(write_once(&folder, 1, "a"), Err("missing_folder".into()));
        std::fs::create_dir(&folder).unwrap();
        write_once(&folder, 1, "a").unwrap();
        write_once(&folder, 1, "a").unwrap();
        assert_eq!(write_once(&folder, 1, "b"), Err("occupied".into()));
        let path = folder.join("midas-audit-000000001.json");
        assert_eq!(std::fs::read(path).unwrap(), b"a");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
