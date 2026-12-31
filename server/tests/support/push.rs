//! Alerts on the way to browsers: a push service that runs here and browsers that open what
//! arrives, and people who must not hear of it.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::Mac;
use midas_server::{
    audit::Actor,
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::{Authorizer, BuiltinRole, Scope},
    database::{Database, driver as sqlx},
    enrollment::{Authority, Enrollment},
    push::Pusher,
    transport::{pem_resolver, server_config},
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    rand::SystemRandom,
    signature,
};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgConnection;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    administration::{ORIGIN, call, enroll, passkey},
    enrollment::authority,
};

type Arrived = Arc<Mutex<Vec<(String, HeaderMap, Bytes)>>>;

async fn service() -> (String, rustls::RootCertStore, Arrived) {
    let ca_key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root = params.self_signed(&ca_key).unwrap().pem();
    let issuer = Issuer::new(params, ca_key);
    let own = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .signed_by(&own, &issuer)
        .unwrap();
    let resolver = pem_resolver(leaf.pem().as_bytes(), own.serialize_pem().as_bytes()).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!(
        "https://localhost:{}",
        listener.local_addr().unwrap().port()
    );
    let arrived = Arrived::default();
    let app = Router::new()
        .route(
            "/push/{browser}",
            post(
                |State(arrived): State<Arrived>,
                 Path(browser): Path<String>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    let status = match browser.as_str() {
                        "gone" => StatusCode::GONE,
                        "busy" => StatusCode::SERVICE_UNAVAILABLE,
                        _ => StatusCode::CREATED,
                    };
                    arrived.lock().unwrap().push((browser, headers, body));
                    status
                },
            ),
        )
        .with_state(arrived.clone());
    tokio::spawn(
        axum_server::from_tcp_rustls(
            listener,
            axum_server::tls_rustls::RustlsConfig::from_config(
                server_config(resolver, None, None).unwrap(),
            ),
        )
        .unwrap()
        .serve(app.into_make_service()),
    );
    let roots = midas_server::install::certificate::roots(Some(root.as_bytes())).unwrap();
    (base, roots, arrived)
}

/// A browser's own half; it opens one message.
struct Browser {
    key: EphemeralPrivateKey,
    public: Vec<u8>,
    auth: [u8; 16],
}

fn hash(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut mac = <hmac::Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).unwrap();
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().to_vec()
}

impl Browser {
    fn new() -> Self {
        let key = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
        let public = key.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0; 16];
        getrandom::fill(&mut auth).unwrap();
        Self { key, public, auth }
    }

    fn open(self, body: &[u8]) -> Value {
        let (salt, rest) = body.split_at(16);
        assert_eq!(rest[..5], [0, 0, 16, 0, 65]);
        let (theirs, sealed) = rest[5..].split_at(65);
        let public = self.public;
        let auth = self.auth;
        let material = agree_ephemeral(
            self.key,
            &UnparsedPublicKey::new(&ECDH_P256, theirs),
            |shared| {
                let combined = hash(&auth, &[shared]);
                hash(&combined, &[b"WebPush: info\0", &public, theirs, &[1]])
            },
        )
        .unwrap();
        let own = hash(salt, &[&material]);
        let key = hash(&own, &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = hash(&own, &[b"Content-Encoding: nonce\0", &[1]]);
        let mut sealed = sealed.to_vec();
        let text = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key[..16]).unwrap())
            .open_in_place(
                Nonce::try_assume_unique_for_key(&nonce[..12]).unwrap(),
                Aad::empty(),
                &mut sealed,
            )
            .unwrap();
        let (last, text) = text.split_last().unwrap();
        assert_eq!(*last, 2);
        serde_json::from_slice(text).unwrap()
    }
}

/// Who sends has to be provable with the key the browser subscribed with.
fn signed(headers: &HeaderMap, key: &str, audience: &str) {
    let given = headers["authorization"].to_str().unwrap();
    let (token, own) = given
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    assert_eq!(own, key);
    let (message, proof) = token.rsplit_once('.').unwrap();
    let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap();
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, bytes(key))
        .verify(message.as_bytes(), &bytes(proof))
        .unwrap();
    let claims: Value = serde_json::from_slice(&bytes(message.split_once('.').unwrap().1)).unwrap();
    assert_eq!(claims["aud"], audience);
    assert_eq!(claims["sub"], ORIGIN);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let until = claims["exp"].as_u64().unwrap();
    assert!(until > now && until <= now + 24 * 3600);
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let [tenant, elsewhere] = [Uuid::new_v4(), Uuid::new_v4()];
    sqlx::query("INSERT INTO midas.tenants (id, name) VALUES ($1, 'Push Kft.'), ($2, 'Other')")
        .bind(tenant)
        .bind(elsewhere)
        .execute(&mut *admin)
        .await
        .unwrap();
    let (ca, _, key) = authority("Push agent CA");
    let enrollment = Arc::new(Enrollment::new(
        database,
        Authority::from_pem(&ca.pem(), &key).unwrap(),
    ));
    let (base, roots, arrived) = service().await;
    let origin = Url::parse(ORIGIN).unwrap();
    enrollment.set_push(Pusher::for_tests(&[6; 32], &origin, roots, "localhost"));
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).unwrap();
    let mut config = AuthConfig::new(origin, Zeroizing::new(secret));
    config.account_attempts = 300;
    config.source_attempts = 1000;
    let web = Arc::new(
        WebAuth::new(database, config, SessionConfig::default(), 4)
            .await
            .unwrap()
            .with_enrollment(enrollment.clone()),
    );
    let app = router(web.clone());
    let policy = Authorizer::new(database);
    let mut people = HashMap::new();
    let mut assigned = None;
    for (login, place, role) in [
        ("push-watcher", tenant, true),
        ("push-colleague", tenant, false),
        ("push-stranger", elsewhere, true),
    ] {
        let (operator, mut own) = enroll(&web, login, login).await;
        policy
            .set_membership(place, operator, true, Actor::SYSTEM)
            .await
            .unwrap();
        if role {
            let id = policy
                .assign_role(
                    place,
                    operator,
                    BuiltinRole::Observer.id(),
                    Scope::Tenant,
                    Actor::SYSTEM,
                )
                .await
                .unwrap();
            assigned.get_or_insert(id);
        }
        people.insert(login, passkey(&app, login, &mut own).await);
    }
    let api = async |who: &str, method: &str, path: &str, body: Option<Value>| {
        let (status, answer, _) = call(&app, method, path, Some(&people[who]), body, &[]).await;
        (status, answer)
    };
    let place = "/api/account/push";
    let (_, before) = api("push-watcher", "GET", place, None).await;
    let key = before["key"].as_str().unwrap().to_owned();
    let (_, same) = api("push-stranger", "GET", place, None).await;
    assert_eq!(same["key"], key.as_str(), "one key for every browser");

    let entry = |browser: &Browser, name: &str, severity: &str, details: bool| {
        json!({
            "endpoint": format!("{base}/push/{name}"),
            "p256dh": URL_SAFE_NO_PAD.encode(&browser.public),
            "auth": URL_SAFE_NO_PAD.encode(browser.auth),
            "label": name, "language": "hu", "severity": severity, "details": details,
        })
    };
    for (name, value) in [
        ("endpoint", json!("https://127.0.0.1/push/x")),
        ("endpoint", json!("https://collector.example/x")),
        ("p256dh", json!("AAAA")),
        ("auth", json!("AAAA")),
        ("label", json!(" ")),
        ("language", json!("de")),
        ("severity", json!("info")),
    ] {
        let mut wrong = entry(&Browser::new(), "wrong", "critical", false);
        wrong[name] = value;
        let (status, _) = api("push-watcher", "POST", place, Some(wrong)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
    }
    let mut browsers = HashMap::new();
    let mut ids = HashMap::new();
    for (who, name, severity, details) in [
        ("push-watcher", "phone", "critical", false),
        ("push-watcher", "desk", "warning", true),
        ("push-watcher", "gone", "critical", false),
        ("push-watcher", "busy", "critical", false),
        ("push-watcher", "trial", "critical", false),
        ("push-colleague", "colleague", "warning", true),
        ("push-stranger", "stranger", "warning", true),
    ] {
        let browser = Browser::new();
        let new = entry(&browser, name, severity, details);
        let (status, added) = api(who, "POST", place, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{added}");
        ids.insert(name, added["id"].as_str().unwrap().to_owned());
        browsers.insert(name, browser);
    }
    let (_, listed) = api("push-watcher", "GET", place, None).await;
    assert_eq!(listed["subscriptions"].as_array().unwrap().len(), 5);
    assert!(!listed.to_string().contains("localhost"));
    let mut take = |name: &str| {
        let mut arrived = arrived.lock().unwrap();
        let at = arrived.iter().position(|(browser, _, _)| browser == name)?;
        let (_, headers, body) = arrived.remove(at);
        signed(&headers, &key, &base);
        assert_eq!(headers["content-encoding"], "aes128gcm");
        assert!(headers.contains_key("ttl"));
        Some(browsers.remove(name).map(|browser| browser.open(&body)))
    };

    // A trial from the panel, only for a browser of one's own.
    let trial = format!("{place}/{}/test", ids["trial"]);
    assert_eq!(
        api("push-colleague", "POST", &trial, None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, tried) = api("push-watcher", "POST", &trial, None).await;
    assert_eq!(tried["ok"], true, "{tried}");
    let shown = take("trial").unwrap().unwrap();
    assert_eq!(shown["title"], "MIDAS próbaértesítés");
    for (who, status) in [
        ("push-colleague", StatusCode::NOT_FOUND),
        ("push-watcher", StatusCode::NO_CONTENT),
    ] {
        let own = format!("{place}/{}", ids["trial"]);
        assert_eq!(api(who, "DELETE", &own, None).await.0, status);
    }

    // A device goes quiet.
    let quiet = async |admin: &mut PgConnection, name: &str| {
        sqlx::query("WITH new AS (INSERT INTO midas.devices (tenant_id, id, name, kind, platform, last_seen_at) VALUES ($1, gen_random_uuid(), $2, 'workstation', 'windows', clock_timestamp() - interval '2 hours') RETURNING tenant_id, id) INSERT INTO midas.agent_credentials (fingerprint, tenant_id, device_id, expires_at) SELECT sha256(id::text::bytea), tenant_id, id, clock_timestamp() + interval '1 hour' FROM new")
            .bind(tenant).bind(name).execute(admin).await.unwrap();
        enrollment.alert_sweep().await.unwrap();
        enrollment.deliver_push().await.unwrap()
    };
    assert_eq!(quiet(&mut *admin, "BER-PC").await, 2);
    let phone = take("phone").unwrap().unwrap();
    assert_eq!(phone["title"], "Kritikus riasztás · Push Kft.");
    assert_eq!(phone["tenant"], tenant.to_string());
    assert!(!phone.to_string().contains("BER-PC"));
    let desk = take("desk").unwrap().unwrap();
    assert!(desk["body"].as_str().unwrap().contains("BER-PC"));
    assert!(take("colleague").is_none(), "no right to alerts");
    assert!(take("stranger").is_none(), "another customer");
    assert!(take("gone").is_some() && take("busy").is_some());
    let (_, listed) = api("push-watcher", "GET", place, None).await;
    let left: HashMap<&str, &Value> = listed["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["label"].as_str().unwrap(), &one["last_error"]))
        .collect();
    assert!(!left.contains_key("gone"), "forgotten");
    assert_eq!(left["busy"], "server_error");
    assert!(left["phone"].is_null());
    let waiting: i64 =
        sqlx::query_scalar("SELECT count(*) FROM midas.push_deliveries WHERE tenant_id = $1")
            .bind(tenant)
            .fetch_one(&mut *admin)
            .await
            .unwrap();
    assert_eq!(waiting, 1, "only the busy one is tried again");
    assert_eq!(
        enrollment.deliver_push().await.unwrap(),
        0,
        "and not at once"
    );

    // Whoever loses the right hears nothing of the next one.
    policy
        .remove_assignment(tenant, assigned.unwrap(), Actor::SYSTEM)
        .await
        .unwrap();
    assert_eq!(quiet(&mut *admin, "IRODA-PC").await, 0);
    assert!(arrived.lock().unwrap().is_empty());

    // Somebody else at the same browser takes the entry over.
    let again = entry(&Browser::new(), "phone", "critical", false);
    let (status, _) = api("push-stranger", "POST", place, Some(again)).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, listed) = api("push-watcher", "GET", place, None).await;
    assert!(!listed.to_string().contains("\"phone\""));
}
