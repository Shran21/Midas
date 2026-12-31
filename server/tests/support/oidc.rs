//! Signing in through a directory's own page, against a provider that runs here: two customers
//! with a provider each, the same group names and people who try to reach across.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    body::Body,
    extract::{Path, State},
    http::{Request, StatusCode},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use midas_server::{
    administration::Administration,
    audit::Actor,
    auth::{
        AuthConfig,
        http::{WebAuth, router},
        sessions::SessionConfig,
    },
    authorization::BuiltinRole,
    database::{Database, driver as sqlx},
    transport::{pem_resolver, server_config},
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use tower::ServiceExt;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::administration::{Client, ORIGIN, call, enroll, passkey};

const SECRET: &str = "the-client-secret-of-the-test";

struct Granted {
    provider: String,
    challenge: String,
    claims: Value,
}

struct Directory {
    base: String,
    keys: HashMap<String, EcdsaKeyPair>,
    codes: Mutex<HashMap<String, Granted>>,
}

type Shared = Arc<Directory>;

fn key() -> EcdsaKeyPair {
    let random = SystemRandom::new();
    let bytes = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, bytes.as_ref(), &random).unwrap()
}

impl Directory {
    fn issuer(&self, provider: &str) -> String {
        format!("{}/{provider}", self.base)
    }

    /// What the provider's page does once somebody has signed in there.
    fn sign_in(&self, page: &str, mut claims: Value) -> (String, String) {
        let page = Url::parse(page).unwrap();
        let asked: HashMap<String, String> = page.query_pairs().into_owned().collect();
        assert_eq!(asked["response_type"], "code");
        assert_eq!(asked["response_mode"], "form_post");
        assert_eq!(asked["code_challenge_method"], "S256");
        assert_eq!(asked["redirect_uri"], format!("{ORIGIN}/oidc/callback"));
        let provider = page
            .path()
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        for (name, value) in [
            ("iss", json!(self.issuer(provider))),
            ("aud", json!(asked["client_id"])),
            ("nonce", json!(asked["nonce"])),
            ("iat", json!(now)),
            ("exp", json!(now + 600)),
        ] {
            if claims[name].is_null() {
                claims[name] = value;
            }
        }
        let code = Uuid::new_v4().simple().to_string();
        self.codes.lock().unwrap().insert(
            code.clone(),
            Granted {
                provider: provider.into(),
                challenge: asked["code_challenge"].clone(),
                claims,
            },
        );
        (asked["state"].clone(), code)
    }
}

async fn description(State(own): State<Shared>, Path(provider): Path<String>) -> Json<Value> {
    let issuer = own.issuer(&provider);
    // The address every customer of a provider shares names no single one.
    let named = match provider.as_str() {
        "common" => own.issuer("{tenantid}"),
        _ => issuer.clone(),
    };
    Json(json!({
        "issuer": named,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": match provider.as_str() {
            "elsewhere" => "https://collector.example/token".to_owned(),
            _ => format!("{issuer}/token"),
        },
        "jwks_uri": format!("{issuer}/keys"),
    }))
}

async fn keys(State(own): State<Shared>, Path(provider): Path<String>) -> Json<Value> {
    let point = own.keys[&provider].public_key().as_ref();
    Json(json!({"keys": [{
        "kty": "EC", "crv": "P-256", "use": "sig", "kid": provider,
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
        "y": URL_SAFE_NO_PAD.encode(&point[33..]),
    }]}))
}

async fn exchange(
    State(own): State<Shared>,
    Path(provider): Path<String>,
    Form(asked): Form<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let granted = own
        .codes
        .lock()
        .unwrap()
        .remove(&asked["code"])
        .ok_or(StatusCode::BAD_REQUEST)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(asked["code_verifier"].as_bytes()));
    if granted.provider != provider
        || granted.challenge != challenge
        || asked["client_secret"] != SECRET
        || asked["client_id"] != format!("client-{provider}")
        || asked["grant_type"] != "authorization_code"
        || asked["redirect_uri"] != format!("{ORIGIN}/oidc/callback")
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let message = format!(
        "{}.{}",
        part(&json!({"alg": "ES256", "kid": provider})),
        part(&granted.claims)
    );
    let signed = own.keys[&provider]
        .sign(&SystemRandom::new(), message.as_bytes())
        .unwrap();
    let token = format!("{message}.{}", URL_SAFE_NO_PAD.encode(signed.as_ref()));
    Ok(Json(json!({"token_type": "Bearer", "id_token": token})))
}

async fn directory() -> (Shared, String) {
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
    let directory = Arc::new(Directory {
        base,
        keys: ["one", "two"].map(|name| (name.to_owned(), key())).into(),
        codes: Mutex::default(),
    });
    let app = Router::new()
        .route(
            "/{provider}/.well-known/openid-configuration",
            get(description),
        )
        .route("/{provider}/keys", get(keys))
        .route("/{provider}/token", post(exchange))
        .with_state(directory.clone());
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
    (directory, root)
}

/// A browser at the panel: it starts, comes back and hands in the answer.
struct Visitor<'a> {
    app: &'a Router,
    directory: &'a Shared,
}

impl Visitor<'_> {
    async fn start(&self, login: &str) -> (String, String) {
        let (status, body, binding) = call(
            self.app,
            "POST",
            "/api/auth/oidc/start",
            None,
            Some(json!({ "login": login })),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{login}: {body}");
        (body["url"].as_str().unwrap().to_owned(), binding.unwrap())
    }

    async fn finish(
        &self,
        state: &str,
        code: &str,
        binding: Option<&str>,
    ) -> (StatusCode, Value, Option<Client>) {
        let cookies: Vec<(&str, &str)> = binding.map(|one| ("cookie", one)).into_iter().collect();
        let (status, body, cookie) = call(
            self.app,
            "POST",
            "/api/auth/oidc/finish",
            None,
            Some(json!({ "state": state, "code": code })),
            &cookies,
        )
        .await;
        let client = (status == StatusCode::OK)
            .then(|| Client::new(cookie.unwrap(), body["csrf_token"].as_str().unwrap()));
        (status, body, client)
    }

    async fn sign_in(&self, login: &str, claims: Value) -> (StatusCode, Value, Option<Client>) {
        let (page, binding) = self.start(login).await;
        let (state, code) = self.directory.sign_in(&page, claims);
        self.finish(&state, &code, Some(&binding)).await
    }
}

fn anna(groups: Value) -> Value {
    json!({
        "sub": "anna-in-one", "name": "Kovács Anna",
        "preferred_username": "Anna@One.example", "groups": groups,
    })
}

pub async fn verify(database: &Database, admin: &mut PgConnection) {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).unwrap();
    let mut config = AuthConfig::new(Url::parse(ORIGIN).unwrap(), Zeroizing::new(secret));
    config.account_attempts = 300;
    config.source_attempts = 1000;
    let web = Arc::new(
        WebAuth::new(database, config, SessionConfig::default(), 4)
            .await
            .unwrap(),
    );
    let app = router(web.clone());
    let (platform, mut own) = enroll(&web, "oidc-admin", "Provider Admin").await;
    Administration::new(database)
        .set_platform_admin(platform, true, Actor::SYSTEM)
        .await
        .unwrap();
    let manager = passkey(&app, "oidc-admin", &mut own).await;
    let api = async |method: &str, path: &str, body: Option<Value>| {
        let (status, answer, _) = call(&app, method, path, Some(&manager), body, &[]).await;
        (status, answer)
    };
    let mut tenants = Vec::new();
    for name in ["Customer one", "Customer two"] {
        let (status, tenant) =
            api("POST", "/api/admin/tenants", Some(json!({ "name": name }))).await;
        assert_eq!(status, StatusCode::CREATED, "{tenant}");
        tenants.push(tenant["id"].as_str().unwrap().to_owned());
    }
    let (directory, ca) = directory().await;
    let spec = |tenant: &str, provider: &str, domain: &str| {
        json!({
            "tenant": tenant, "kind": "entra", "domain": domain,
            "issuer": directory.issuer(provider), "client_id": format!("client-{provider}"),
            "client_secret": SECRET, "ca_pem": ca,
        })
    };
    let place = "/api/platform/providers";
    for (provider, what) in [
        ("common", "an address shared by every customer"),
        ("elsewhere", "a secret sent to another host"),
        ("missing/", "an issuer that is not the described one"),
    ] {
        let body = spec(&tenants[0], provider, "one.example");
        let (status, _) = api("POST", place, Some(body)).await;
        assert!(!status.is_success(), "{what}");
    }
    let mut providers = Vec::new();
    for (tenant, name) in tenants.iter().zip(["one", "two"]) {
        let body = spec(tenant, name, &format!("{name}.example"));
        let (status, added) = api("POST", place, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{added}");
        providers.push(added["id"].as_str().unwrap().to_owned());
    }
    let taken = spec(&tenants[1], "two", "one.example");
    assert_eq!(
        api("POST", place, Some(taken)).await.0,
        StatusCode::CONFLICT
    );
    let (_, listed) = api("GET", place, None).await;
    assert!(!listed.to_string().contains(SECRET));
    let sealed: Vec<u8> = sqlx::query_scalar(
        "SELECT client_secret FROM midas.directories WHERE client_id = 'client-one'",
    )
    .fetch_one(&mut *admin)
    .await
    .unwrap();
    assert!(
        !sealed
            .windows(8)
            .any(|part| part == &SECRET.as_bytes()[..8])
    );

    // The same group name in both customers, with another role in each.
    let mut mapped = Vec::new();
    for (index, role) in [BuiltinRole::Technician, BuiltinRole::Observer]
        .into_iter()
        .enumerate()
    {
        let groups = format!("/api/tenants/{}/directory-groups", tenants[index]);
        let new = json!({
            "directory": providers[index], "group": "Helpers",
            "role": role.id(), "scope": {"kind": "tenant"},
        });
        let (status, added) = api("POST", &groups, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{added}");
        mapped.push(added["id"].as_str().unwrap().to_owned());
        // A directory of another customer cannot be named.
        let foreign = json!({
            "directory": providers[1 - index], "group": "helpers",
            "role": role.id(), "scope": {"kind": "tenant"},
        });
        let (status, _) = api("POST", &groups, Some(foreign)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let visitor = Visitor {
        app: &app,
        directory: &directory,
    };
    let unknown = json!({ "login": "somebody@nowhere.example" });
    let (status, _, _) = call(
        &app,
        "POST",
        "/api/auth/oidc/start",
        None,
        Some(unknown),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The way there and back, with the provider's form coming from another site.
    let (page, binding) = visitor.start("anna@one.example").await;
    let (state, code) = directory.sign_in(&page, anna(json!(["helpers"])));
    let form = Request::post("/oidc/callback")
        .header("origin", &directory.base)
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(format!("state={state}&code={code}")))
        .unwrap();
    let back = app.clone().oneshot(form).await.unwrap();
    assert_eq!(back.status(), StatusCode::SEE_OTHER);
    assert_eq!(back.headers()["location"], format!("/#oidc={state}&{code}"));
    assert!(back.headers().get("set-cookie").is_none());
    let (status, body, client) = visitor.finish(&state, &code, Some(&binding)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["session"]["authentication_method"], "oidc");
    assert_eq!(body["operator"]["login"], "anna@one.example");
    let client = client.unwrap();
    let operator = body["session"]["operator_id"].clone();
    let sees = async |client: &Client| {
        let (_, listed, _) = call(&app, "GET", "/api/tenants", Some(client), None, &[]).await;
        let mut ids: Vec<String> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(sees(&client).await, [tenants[0].clone()]);
    // It is no passkey: what needs a fresh one stays closed.
    let stranger = spec(&tenants[0], "one", "three.example");
    let (status, _, _) = call(&app, "POST", place, Some(&client), Some(stranger), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Only the browser that began, only once, and only with an answer of its own provider.
    assert_eq!(
        visitor.finish(&state, &code, Some(&binding)).await.0,
        StatusCode::UNAUTHORIZED,
        "used twice"
    );
    for (what, use_binding) in [("no binding", None), ("another browser's", Some(&binding))] {
        let (page, _) = visitor.start("anna@one.example").await;
        let (state, code) = directory.sign_in(&page, anna(json!(["helpers"])));
        let result = visitor
            .finish(&state, &code, use_binding.map(String::as_str))
            .await;
        assert_eq!(result.0, StatusCode::UNAUTHORIZED, "{what}");
    }
    let (page_one, binding_one) = visitor.start("anna@one.example").await;
    let (page_two, _) = visitor.start("anna@two.example").await;
    let (state_one, _) = directory.sign_in(&page_one, anna(json!(["helpers"])));
    let (_, code_two) = directory.sign_in(&page_two, anna(json!(["helpers"])));
    assert_eq!(
        visitor
            .finish(&state_one, &code_two, Some(&binding_one))
            .await
            .0,
        StatusCode::UNAUTHORIZED,
        "a code of the other provider"
    );
    for (name, value) in [
        ("nonce", json!("another sign-in")),
        ("aud", json!("client-two")),
        ("iss", json!(directory.issuer("two"))),
        ("exp", json!(1000)),
        ("preferred_username", json!("anna@two.example")),
    ] {
        let mut wrong = anna(json!(["helpers"]));
        wrong[name] = value;
        let (status, _, _) = visitor.sign_in("anna@one.example", wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
    }

    // The other customer's provider knows the same subject, and gives another person there.
    let mut other = anna(json!(["helpers"]));
    other["preferred_username"] = json!("anna@two.example");
    let (status, body, second) = visitor.sign_in("anna@two.example", other).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["session"]["operator_id"], operator);
    assert_eq!(sees(&second.unwrap()).await, [tenants[1].clone()]);

    // A new address is the same person; the old address does not lead to their account.
    let mut renamed = anna(json!(["helpers"]));
    renamed["preferred_username"] = json!("anna.nagy@one.example");
    let (_, body, _) = visitor.sign_in("anna.nagy@one.example", renamed).await;
    assert_eq!(body["session"]["operator_id"], operator);
    let mut successor = anna(json!(["helpers"]));
    successor["sub"] = json!("somebody-else");
    let (status, _, _) = visitor.sign_in("anna@one.example", successor).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "an address given on");
    enroll(&web, "local@one.example", "Local Account").await;
    let mut local = anna(json!(["helpers"]));
    local["sub"] = json!("wants-the-local-one");
    local["preferred_username"] = json!("local@one.example");
    let (status, _, _) = visitor.sign_in("local@one.example", local).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a local account");

    // Left out groups neither give nor take; groups that are gone take the roles along.
    let roles = async |admin: &mut PgConnection| -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM midas.role_assignments WHERE operator_id = $1::uuid",
        )
        .bind(operator.as_str().unwrap())
        .fetch_one(admin)
        .await
        .unwrap()
    };
    let mut many = anna(Value::Null);
    many["_claim_names"] = json!({"groups": "src1"});
    let (status, body, _) = visitor.sign_in("anna@one.example", many).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::FORBIDDEN, &json!("too_many_groups"))
    );
    assert_eq!(roles(&mut *admin).await, 1);
    let (status, _, _) = visitor
        .sign_in("anna@one.example", anna(json!(["others"])))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(roles(&mut *admin).await, 0);
    let (status, _, again) = visitor
        .sign_in("anna@one.example", anna(json!("HELPERS")))
        .await;
    assert_eq!(status, StatusCode::OK);
    let again = again.unwrap();
    assert_eq!(sees(&again).await, [tenants[0].clone()]);

    // Taking the group away, and then the provider.
    let mapping = format!("/api/tenants/{}/directory-groups/{}", tenants[0], mapped[0]);
    let across = format!("/api/tenants/{}/directory-groups/{}", tenants[1], mapped[0]);
    assert_eq!(api("DELETE", &across, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        api("DELETE", &mapping, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(roles(&mut *admin).await, 0);
    let own = format!("{place}/{}", providers[0]);
    let renewed = json!({ "client_secret": "another" });
    let path = format!("{own}/secret");
    assert_eq!(
        api("PUT", &path, Some(renewed)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(api("DELETE", &own, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(api("DELETE", &own, None).await.0, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&app, "GET", "/api/session", Some(&again), None, &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "their sessions end");
    let logged: String = sqlx::query_scalar(
        "SELECT string_agg(details::text, '') FROM midas.tenant_audit WHERE tenant_id = $1::uuid",
    )
    .bind(&tenants[0])
    .fetch_one(&mut *admin)
    .await
    .unwrap();
    assert!(logged.contains("one.example") && !logged.contains(SECRET));
}
