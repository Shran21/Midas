//! Alerts for the phones and browsers of operators who asked for them. The message is encrypted
//! for the browser (RFC 8291), so the push service in between sees only that there is one. Who
//! may know of an alert is decided when it is sent, not when somebody subscribed.

use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hmac::{Hmac, Mac};
use hyper::Method;
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use rustls::{ClientConfig, RootCertStore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use crate::{
    auth::sessions::{SessionToken, Sessions},
    authorization::{AccessError, Permission, may},
    database::driver as sqlx,
    enrollment::Enrollment,
    outgoing::{Ask, client, public_roots, send},
};

type Result<T> = std::result::Result<T, AccessError>;

/// Browsers one operator can have; also how many messages one alert can cause for them.
const EACH: i64 = 10;
const ADDRESS: usize = 1024;
/// Whatever the browser shows has to fit into the smallest message every service takes.
const MESSAGE: usize = 2048;
const BATCH: i64 = 100;
const ATTEMPTS: i32 = 5;
/// News older than this is no news.
const FRESH: i32 = 3600;
/// How long a signature for a push service is valid; at most a day is allowed.
const SIGNED: i64 = 12 * 3600;

pub struct Pusher {
    key: Zeroizing<[u8; 32]>,
    tls: Arc<ClientConfig>,
    /// The panel's address, by which a push service can reach whoever sends.
    origin: String,
    test_host: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Address {
    endpoint: String,
    p256dh: String,
    auth: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscribe {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub label: String,
    pub language: String,
    pub severity: String,
    pub details: bool,
}

#[derive(Debug, Serialize)]
pub struct Subscription {
    pub id: Uuid,
    /// Tells a browser which of the entries is its own.
    pub digest: String,
    pub label: String,
    pub severity: String,
    pub details: bool,
    pub created_at: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Subscriptions {
    /// What the browser needs to subscribe.
    pub key: String,
    pub subscriptions: Vec<Subscription>,
}

#[derive(Debug, Serialize)]
pub struct Tried {
    pub ok: bool,
    pub error: Option<String>,
}

fn hash(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac =
        <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// What both sides know of one message.
struct Exchange<'a> {
    shared: &'a [u8],
    ours: &'a [u8],
    theirs: &'a [u8],
    auth: &'a [u8],
    salt: [u8; 16],
}

/// RFC 8291, with one record that holds the whole message.
fn seal(exchange: &Exchange<'_>, text: &[u8]) -> Option<Vec<u8>> {
    let combined = hash(exchange.auth, &[exchange.shared]);
    let material = hash(
        &combined,
        &[b"WebPush: info\0", exchange.theirs, exchange.ours, &[1]],
    );
    let own = hash(&exchange.salt, &[&material]);
    let key = hash(&own, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = hash(&own, &[b"Content-Encoding: nonce\0", &[1]]);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key[..16]).ok()?);
    let mut record = [text, &[2]].concat();
    key.seal_in_place_append_tag(
        Nonce::try_assume_unique_for_key(&nonce[..12]).ok()?,
        Aad::empty(),
        &mut record,
    )
    .ok()?;
    let mut body = exchange.salt.to_vec();
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(exchange.ours.len() as u8);
    body.extend_from_slice(exchange.ours);
    body.extend(record);
    Some(body)
}

/// Encrypts for the browser with a key pair that is used once.
fn encrypt(theirs: &[u8], auth: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    let random = SystemRandom::new();
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &random).ok()?;
    let ours = own.compute_public_key().ok()?;
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).ok()?;
    agree_ephemeral(own, &UnparsedPublicKey::new(&ECDH_P256, theirs), |shared| {
        seal(
            &Exchange {
                shared,
                ours: ours.as_ref(),
                theirs,
                auth,
                salt,
            },
            text,
        )
    })
    .ok()?
}

struct Sender {
    pair: EcdsaKeyPair,
}

impl Sender {
    fn open(pkcs8: &[u8]) -> Option<Self> {
        EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            pkcs8,
            &SystemRandom::new(),
        )
        .ok()
        .map(|pair| Self { pair })
    }

    /// RFC 8292: who sends, to which service, until when.
    fn authorization(&self, audience: &str, contact: &str, now: i64) -> Option<String> {
        let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let message = format!(
            "{}.{}",
            part(json!({"typ": "JWT", "alg": "ES256"})),
            part(json!({"aud": audience, "exp": now + SIGNED, "sub": contact}))
        );
        let signed = self
            .pair
            .sign(&SystemRandom::new(), message.as_bytes())
            .ok()?;
        Some(format!(
            "vapid t={message}.{}, k={}",
            URL_SAFE_NO_PAD.encode(signed.as_ref()),
            URL_SAFE_NO_PAD.encode(self.pair.public_key().as_ref())
        ))
    }
}

impl Pusher {
    /// Derives its own key from the server's authentication key, so the two never mix.
    pub fn new(auth_key: &[u8; 32], origin: &Url) -> std::result::Result<Self, rustls::Error> {
        Self::build(auth_key, origin, public_roots(), None)
    }

    /// Accepts `host` on any port too; for tests with a push service of their own.
    pub fn for_tests(auth_key: &[u8; 32], origin: &Url, roots: RootCertStore, host: &str) -> Self {
        Self::build(auth_key, origin, roots, Some(host.to_owned())).expect("a test configuration")
    }

    fn build(
        auth_key: &[u8; 32],
        origin: &Url,
        roots: RootCertStore,
        test_host: Option<String>,
    ) -> std::result::Result<Self, rustls::Error> {
        Ok(Self {
            key: Zeroizing::new(hash(auth_key, &[b"midas push addresses"])),
            tls: client(roots)?,
            origin: origin.origin().ascii_serialization(),
            test_host,
        })
    }

    fn seal(&self, owner: Uuid, secret: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).map_err(|_| AccessError::Unavailable)?;
        let sealed = XChaCha20Poly1305::new((&*self.key).into())
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: secret,
                    aad: owner.as_bytes(),
                },
            )
            .map_err(|_| AccessError::Unavailable)?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    fn unseal(&self, owner: Uuid, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let (nonce, sealed) = sealed.split_first_chunk::<24>()?;
        XChaCha20Poly1305::new((&*self.key).into())
            .decrypt(
                &XNonce::from(*nonce),
                Payload {
                    msg: sealed,
                    aad: owner.as_bytes(),
                },
            )
            .ok()
            .map(Zeroizing::new)
    }

    /// Only the push services of the browsers; otherwise a subscription could make the server
    /// send requests anywhere.
    fn service(&self, endpoint: &str) -> Option<Url> {
        if endpoint.len() > ADDRESS {
            return None;
        }
        let url = Url::parse(endpoint).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        let known = host == "fcm.googleapis.com"
            || [
                ".push.services.mozilla.com",
                ".push.apple.com",
                ".notify.windows.com",
            ]
            .iter()
            .any(|suffix| host.ends_with(suffix));
        let test = self.test_host.as_deref() == Some(host.as_str());
        (url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && (test || (known && url.port().is_none())))
        .then_some(url)
    }

    /// Whether the browser got it; `gone` as the error means that it no longer wants any.
    async fn push(
        &self,
        sender: &Sender,
        address: &Address,
        message: &serde_json::Value,
    ) -> std::result::Result<(), &'static str> {
        let url = self.service(&address.endpoint).ok_or("invalid_url")?;
        let key = |text: &str| URL_SAFE_NO_PAD.decode(text).map_err(|_| "invalid_key");
        let body = encrypt(
            &key(&address.p256dh)?,
            &key(&address.auth)?,
            message.to_string().as_bytes(),
        )
        .ok_or("invalid_key")?;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let authorization = sender
            .authorization(&url.origin().ascii_serialization(), &self.origin, now)
            .ok_or("signature")?;
        let ask = Ask {
            method: Method::POST,
            url: &url,
            headers: vec![
                ("authorization", authorization),
                ("content-encoding", "aes128gcm".into()),
                ("content-type", "application/octet-stream".into()),
                ("ttl", FRESH.to_string()),
                ("urgency", "high".into()),
            ],
            body,
            limit: 16 * 1024,
        };
        match send(&self.tls, ask).await?.0 {
            200..=299 => Ok(()),
            404 | 410 => Err("gone"),
            408 | 429 => Err("throttled"),
            400..=499 => Err("refused"),
            _ => Err("server_error"),
        }
    }
}

/// What the screen shows. Without details nothing in it says which device it is about.
struct News<'a> {
    tenant: Uuid,
    tenant_name: &'a str,
    device: &'a str,
    kind: &'a str,
    severity: &'a str,
    summary: &'a str,
}

fn message(news: &News<'_>, language: &str, details: bool) -> serde_json::Value {
    let hungarian = language == "hu";
    let severity = match (news.severity == "critical", hungarian) {
        (true, true) => "Kritikus riasztás",
        (true, false) => "Critical alert",
        (false, true) => "Figyelmeztetés",
        (false, false) => "Warning",
    };
    let (hu, en) = crate::alerts::label(news.kind);
    let mut body = match (details, hungarian) {
        (true, _) => format!(
            "{}: {}. {}",
            news.device,
            if hungarian { hu } else { en },
            news.summary
        ),
        (false, true) => "A részletek a MIDAS-ban láthatók.".into(),
        (false, false) => "Open MIDAS for the details.".into(),
    };
    if body.len() > MESSAGE / 2 {
        body = body.chars().take(MESSAGE / 8).collect();
    }
    json!({
        "title": format!("{severity} · {}", news.tenant_name),
        "body": body,
        "lang": language,
        "tenant": news.tenant,
    })
}

/// Delivery, attempt, subscription, operator, address, language and whether details may show.
type Reader = (Uuid, i32, Uuid, Uuid, Vec<u8>, String, bool);
/// Device, kind, severity and summary of the alert, then the names of device and customer.
type About = (Uuid, String, String, String, String, String);

impl Enrollment {
    /// Lets operators subscribe; later calls are ignored.
    pub fn set_push(&self, pusher: Pusher) {
        let _ = self.push.set(Arc::new(pusher));
    }

    fn pusher(&self) -> Result<Arc<Pusher>> {
        self.push.get().cloned().ok_or(AccessError::Unavailable)
    }

    /// Made when it is needed first; every subscription depends on it from then on.
    async fn sender(&self, pusher: &Pusher) -> Result<Sender> {
        for _ in 0..2 {
            let stored: Option<Vec<u8>> =
                sqlx::query_scalar("SELECT sealed FROM midas.push_key WHERE single")
                    .fetch_optional(&self.pool)
                    .await?;
            if let Some(sealed) = stored {
                return pusher
                    .unseal(Uuid::nil(), &sealed)
                    .and_then(|key| Sender::open(&key))
                    .ok_or(AccessError::Unavailable);
            }
            let made = EcdsaKeyPair::generate_pkcs8(
                &ECDSA_P256_SHA256_FIXED_SIGNING,
                &SystemRandom::new(),
            )
            .map_err(|_| AccessError::Unavailable)?;
            let sender = Sender::open(made.as_ref()).ok_or(AccessError::Unavailable)?;
            sqlx::query(
                "INSERT INTO midas.push_key (sealed, public_key) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(pusher.seal(Uuid::nil(), made.as_ref())?)
            .bind(sender.pair.public_key().as_ref())
            .execute(&self.pool)
            .await?;
        }
        Err(AccessError::Unavailable)
    }

    pub async fn push_subscriptions(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
    ) -> Result<Subscriptions> {
        let identity = sessions.validate(token, false).await?;
        let pusher = self.pusher()?;
        let sender = self.sender(&pusher).await?;
        type Stored = (Uuid, Vec<u8>, String, String, bool, i64, Option<String>);
        let rows: Vec<Stored> = sqlx::query_as("SELECT id, digest, label, severity, details, extract(epoch FROM created_at)::bigint, last_error FROM midas.push_subscriptions WHERE operator_id = $1 ORDER BY created_at, id")
            .bind(identity.operator_id).fetch_all(&self.pool).await?;
        Ok(Subscriptions {
            key: URL_SAFE_NO_PAD.encode(sender.pair.public_key().as_ref()),
            subscriptions: rows
                .into_iter()
                .map(
                    |(id, digest, label, severity, details, created_at, last_error)| Subscription {
                        id,
                        digest: hex::encode(digest),
                        label,
                        severity,
                        details,
                        created_at,
                        last_error,
                    },
                )
                .collect(),
        })
    }

    /// The same browser again changes its entry, also when somebody else used it before.
    pub async fn push_subscribe(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        new: &Subscribe,
    ) -> Result<Uuid> {
        let identity = sessions.validate(token, false).await?;
        let pusher = self.pusher()?;
        let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap_or_default();
        let label = new.label.trim();
        let (point, secret) = (bytes(&new.p256dh), bytes(&new.auth));
        if pusher.service(&new.endpoint).is_none()
            || point.len() != 65
            || point[0] != 4
            || secret.len() != 16
            || encrypt(&point, &secret, b"trial").is_none()
            || label.is_empty()
            || label.chars().count() > 80
            || label.chars().any(char::is_control)
            || !["hu", "en"].contains(&new.language.as_str())
            || !["warning", "critical"].contains(&new.severity.as_str())
        {
            return Err(AccessError::InvalidInput);
        }
        let digest = Sha256::digest(new.endpoint.as_bytes()).to_vec();
        let id = Uuid::new_v4();
        let address = serde_json::to_vec(&Address {
            endpoint: new.endpoint.clone(),
            p256dh: new.p256dh.clone(),
            auth: new.auth.clone(),
        })
        .map_err(|_| AccessError::Unavailable)?;
        let sealed = pusher.seal(id, &address)?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('midas.push:' || $1, 0))")
            .bind(identity.operator_id.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM midas.push_subscriptions WHERE digest = $1")
            .bind(&digest)
            .execute(&mut *tx)
            .await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM midas.push_subscriptions WHERE operator_id = $1",
        )
        .bind(identity.operator_id)
        .fetch_one(&mut *tx)
        .await?;
        if count >= EACH {
            return Err(AccessError::Conflict);
        }
        sqlx::query("INSERT INTO midas.push_subscriptions (id, operator_id, digest, sealed, label, language, severity, details) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(id).bind(identity.operator_id).bind(&digest).bind(&sealed).bind(label)
            .bind(&new.language).bind(&new.severity).bind(new.details)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn unsubscribe(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        subscription: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let gone =
            sqlx::query("DELETE FROM midas.push_subscriptions WHERE id = $1 AND operator_id = $2")
                .bind(subscription)
                .bind(identity.operator_id)
                .execute(&self.pool)
                .await?
                .rows_affected();
        (gone == 1).then_some(()).ok_or(AccessError::Denied)
    }

    /// Sends a message that says it is a test.
    pub async fn try_push(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        subscription: Uuid,
    ) -> Result<Tried> {
        let identity = sessions.validate(token, false).await?;
        let pusher = self.pusher()?;
        let row: Option<(Vec<u8>, String)> = sqlx::query_as(
            "SELECT sealed, language FROM midas.push_subscriptions WHERE id = $1 AND operator_id = $2",
        )
        .bind(subscription)
        .bind(identity.operator_id)
        .fetch_optional(&self.pool)
        .await?;
        let (sealed, language) = row.ok_or(AccessError::Denied)?;
        let sender = self.sender(&pusher).await?;
        let (title, body) = match language.as_str() {
            "hu" => (
                "MIDAS próbaértesítés",
                "Ezen az eszközön megjelennek a riasztások.",
            ),
            _ => (
                "MIDAS test notification",
                "Alerts will show on this device.",
            ),
        };
        let message = json!({"title": title, "body": body, "lang": language});
        let error = self
            .push_to(&pusher, &sender, subscription, &sealed, &message)
            .await?;
        Ok(Tried {
            ok: error.is_none(),
            error: error.map(str::to_owned),
        })
    }

    /// Sends one message and keeps how it went; a browser that is gone is forgotten.
    async fn push_to(
        &self,
        pusher: &Pusher,
        sender: &Sender,
        subscription: Uuid,
        sealed: &[u8],
        message: &serde_json::Value,
    ) -> std::result::Result<Option<&'static str>, sqlx::Error> {
        let address: Option<Address> = pusher
            .unseal(subscription, sealed)
            .and_then(|address| serde_json::from_slice(&address).ok());
        let error = match &address {
            Some(address) => pusher.push(sender, address, message).await.err(),
            None => Some("sealed"),
        };
        let statement = match error {
            Some("gone") => {
                "DELETE FROM midas.push_subscriptions WHERE id = $1 AND $2::text = 'gone'"
            }
            _ => "UPDATE midas.push_subscriptions SET last_error = $2 WHERE id = $1",
        };
        sqlx::query(statement)
            .bind(subscription)
            .bind(error)
            .execute(&self.pool)
            .await?;
        Ok(error)
    }

    /// Sends what is due; how many browsers got something.
    pub async fn deliver_push(&self) -> Result<usize> {
        let Some(pusher) = self.push.get().cloned() else {
            return Ok(0);
        };
        let mut sent = 0;
        let mut sender = None;
        for tenant in self.tenants().await? {
            let mut tx = self.tenant_tx(tenant).await?;
            sqlx::query("DELETE FROM midas.push_deliveries WHERE created_at < clock_timestamp() - make_interval(secs => $1)")
                .bind(f64::from(FRESH)).execute(&mut *tx).await?;
            let claimed: Vec<Uuid> = sqlx::query_scalar("UPDATE midas.push_deliveries d SET next_attempt_at = clock_timestamp() + interval '2 minutes', attempts = d.attempts + 1 FROM (SELECT id FROM midas.push_deliveries WHERE next_attempt_at <= clock_timestamp() ORDER BY next_attempt_at LIMIT $1 FOR UPDATE SKIP LOCKED) due WHERE d.id = due.id RETURNING d.id")
                .bind(BATCH).fetch_all(&mut *tx).await?;
            let mut due: Vec<(Reader, About)> = Vec::new();
            for id in &claimed {
                let one: Option<Reader> = sqlx::query_as("SELECT d.id, d.attempts, s.id, s.operator_id, s.sealed, s.language, s.details FROM midas.push_deliveries d JOIN midas.push_subscriptions s ON s.id = d.subscription_id WHERE d.id = $1")
                    .bind(id).fetch_optional(&mut *tx).await?;
                let about: Option<About> = sqlx::query_as("SELECT a.device_id, a.kind, a.severity, a.summary, v.name, t.name FROM midas.push_deliveries d JOIN midas.alerts a ON a.id = d.alert_id JOIN midas.devices v ON v.id = a.device_id JOIN midas.tenants t ON t.id = d.tenant_id WHERE d.id = $1 AND a.resolved_at IS NULL")
                    .bind(id).fetch_optional(&mut *tx).await?;
                let allowed = match (&one, &about) {
                    (Some(one), Some(about)) => {
                        may(&mut tx, tenant, one.3, about.0, Permission::MonitorRead)
                            .await
                            .is_ok()
                    }
                    _ => false,
                };
                match (one, about) {
                    (Some(one), Some(about)) if allowed => due.push((one, about)),
                    // Solved meanwhile, or no longer theirs to know.
                    _ => {
                        sqlx::query("DELETE FROM midas.push_deliveries WHERE id = $1")
                            .bind(id)
                            .execute(&mut *tx)
                            .await?;
                    }
                }
            }
            tx.commit().await?;
            for (one, about) in due {
                let (delivery, attempts, subscription, _, sealed, language, details) = one;
                let (_, kind, severity, summary, device, tenant_name) = about;
                if sender.is_none() {
                    sender = Some(self.sender(&pusher).await?);
                }
                let Some(sender) = &sender else { continue };
                let news = News {
                    tenant,
                    tenant_name: &tenant_name,
                    device: &device,
                    kind: &kind,
                    severity: &severity,
                    summary: &summary,
                };
                let error = self
                    .push_to(
                        &pusher,
                        sender,
                        subscription,
                        &sealed,
                        &message(&news, &language, details),
                    )
                    .await?;
                let mut tx = self.tenant_tx(tenant).await?;
                let again = matches!(
                    error,
                    Some(reason) if !["gone", "refused", "sealed", "invalid_url", "invalid_key"]
                        .contains(&reason)
                ) && attempts < ATTEMPTS;
                if again {
                    sqlx::query("UPDATE midas.push_deliveries SET next_attempt_at = clock_timestamp() + make_interval(secs => $2) WHERE id = $1")
                        .bind(delivery).bind(crate::alerts::backoff(attempts))
                        .execute(&mut *tx).await?;
                } else {
                    sqlx::query("DELETE FROM midas.push_deliveries WHERE id = $1")
                        .bind(delivery)
                        .execute(&mut *tx)
                        .await?;
                }
                tx.commit().await?;
                sent += usize::from(error.is_none());
            }
        }
        Ok(sent)
    }
}

/// How often the server looks for news to send.
pub const EVERY: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(text).unwrap()
    }

    /// The example of RFC 8291, section 5 and appendix A.
    #[test]
    fn a_message_is_sealed_as_the_standard_shows() {
        let ours = bytes(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        let sealed = seal(
            &Exchange {
                shared: &bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
                ours: &ours,
                theirs: &bytes(
                    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
                ),
                auth: &bytes("BTBZMqHH6r4Tts7J_aSIgg"),
                salt: bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
            },
            b"When I grow up, I want to be a watermelon",
        )
        .unwrap();
        let expected = [
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        ];
        assert_eq!(sealed[..86], bytes(expected[0]));
        assert_eq!(
            sealed[86..],
            bytes("8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ")
        );
    }

    #[test]
    fn only_the_browsers_own_services_are_addressed() {
        let origin = Url::parse("https://midas.example").unwrap();
        let pusher = Pusher::new(&[5; 32], &origin).unwrap();
        for good in [
            "https://fcm.googleapis.com/fcm/send/abc:def",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/abc",
            "https://wns2-par02p.notify.windows.com/w/?token=abc",
        ] {
            assert!(pusher.service(good).is_some(), "{good}");
        }
        for wrong in [
            "http://fcm.googleapis.com/x",
            "https://fcm.googleapis.com:8443/x",
            "https://fcm.googleapis.com.evil.example/x",
            "https://evilpush.apple.com/x",
            "https://127.0.0.1/x",
            "https://user@web.push.apple.com/x",
            "",
        ] {
            assert!(pusher.service(wrong).is_none(), "{wrong}");
        }
        let owner = Uuid::new_v4();
        let sealed = pusher.seal(owner, b"address").unwrap();
        assert_eq!(
            pusher.unseal(owner, &sealed).unwrap().as_slice(),
            b"address"
        );
        assert!(pusher.unseal(Uuid::new_v4(), &sealed).is_none());
    }

    #[test]
    fn a_locked_screen_shows_no_device_unless_asked_for() {
        let news = News {
            tenant: Uuid::new_v4(),
            tenant_name: "Norda Kft.",
            device: "BER-PC",
            kind: "health.disk",
            severity: "critical",
            summary: "C: 2%",
        };
        for language in ["hu", "en"] {
            let short = message(&news, language, false).to_string();
            assert!(short.contains("Norda Kft."));
            assert!(!short.contains("BER-PC") && !short.contains("C: 2%"));
            assert!(
                message(&news, language, true)
                    .to_string()
                    .contains("BER-PC")
            );
        }
        let long = "é".repeat(5000);
        let long = News {
            summary: &long,
            ..news
        };
        assert!(message(&long, "hu", true).to_string().len() < MESSAGE);
    }
}
