//! Signing in through Entra ID or AD FS. The provider answers with a one-time code; the server
//! exchanges it itself and believes only a token signed for this very sign-in. Who somebody is
//! comes from issuer and subject, never from an address, and groups count in one customer only.

use std::{net::IpAddr, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use ring::signature;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio_rustls::TlsConnector;
use uuid::Uuid;
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::{
    AuthError, AuthService, Authenticated, AuthenticationMethod, BrowserBinding, Result,
    challenges::{Ceremony, Pending},
    crypto::random,
    directory::{DirectoryUser, client_config},
    normalize_login,
};
use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    database::driver as sqlx,
};

const CALLBACK: &str = "/oidc/callback";
const TIMEOUT: Duration = Duration::from_secs(10);
const ANSWER: usize = 512 * 1024;
const TOKEN: usize = 128 * 1024;
/// Clocks of the provider and the server may differ by this many seconds.
const LEEWAY: i64 = 120;
const CODE: usize = 8 * 1024;
const GROUPS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Entra,
    Adfs,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Entra => "entra",
            Self::Adfs => "adfs",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Entra, Self::Adfs]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }

    const fn scope(self) -> &'static str {
        match self {
            Self::Entra => "openid profile",
            // Without it AD FS keeps the groups out of the token.
            Self::Adfs => "openid profile allatclaims",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderSpec {
    pub tenant: Uuid,
    pub kind: Kind,
    pub domain: String,
    pub issuer: String,
    pub client_id: String,
    #[serde(deserialize_with = "secret")]
    pub client_secret: Zeroizing<String>,
    /// Only for a provider whose certificate has a private root.
    #[serde(default)]
    pub ca_pem: Option<String>,
}

pub(crate) fn secret<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> std::result::Result<Zeroizing<String>, D::Error> {
    String::deserialize(from).map(Zeroizing::new)
}

struct Provider {
    tenant: Uuid,
    id: Uuid,
    kind: Kind,
    domain: String,
    issuer: String,
    client_id: String,
    secret: Zeroizing<Vec<u8>>,
    tls: Arc<ClientConfig>,
}

/// What the browser has to come back with.
pub(super) struct Attempt {
    tenant: Uuid,
    provider: Uuid,
    nonce: String,
    verifier: Zeroizing<String>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct Tokens {
    id_token: String,
}

#[derive(Deserialize)]
struct Keys {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    kty: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(rename = "use", default)]
    purpose: Option<String>,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
    #[serde(default)]
    crv: Option<String>,
    #[serde(default)]
    x: Option<String>,
    #[serde(default)]
    y: Option<String>,
}

#[derive(Deserialize)]
struct JoseHeader {
    alg: String,
    #[serde(default)]
    kid: Option<String>,
    /// Extensions that would have to be understood; none are.
    #[serde(default)]
    crit: Option<Value>,
}

struct Expected<'a> {
    issuer: &'a str,
    client: &'a str,
    nonce: &'a str,
    now: i64,
}

fn refused() -> AuthError {
    AuthError::InvalidCredentials
}

fn decode(text: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| refused())
}

impl Key {
    fn verifies(&self, algorithm: &str, message: &[u8], signed: &[u8]) -> bool {
        let part = |text: &Option<String>| text.as_deref().and_then(|text| decode(text).ok());
        if self
            .purpose
            .as_deref()
            .is_some_and(|purpose| purpose != "sig")
        {
            return false;
        }
        match (algorithm, self.kty.as_str()) {
            ("RS256", "RSA") => part(&self.n).zip(part(&self.e)).is_some_and(|(n, e)| {
                signature::RsaPublicKeyComponents { n, e }
                    .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, signed)
                    .is_ok()
            }),
            ("ES256", "EC") if self.crv.as_deref() == Some("P-256") => {
                part(&self.x).zip(part(&self.y)).is_some_and(|(x, y)| {
                    x.len() == 32
                        && y.len() == 32
                        && signature::UnparsedPublicKey::new(
                            &signature::ECDSA_P256_SHA256_FIXED,
                            [&[4], x.as_slice(), &y].concat(),
                        )
                        .verify(message, signed)
                        .is_ok()
                })
            }
            // Nothing else, above all not `none` or a shared secret.
            _ => false,
        }
    }
}

/// The claims of a token that this provider signed for this client and this sign-in.
fn verify(token: &str, keys: &Keys, expected: &Expected<'_>) -> Result<Value> {
    if token.len() > TOKEN {
        return Err(refused());
    }
    let (message, signed) = token.rsplit_once('.').ok_or_else(refused)?;
    let (header, claims) = message.split_once('.').ok_or_else(refused)?;
    let header: JoseHeader = serde_json::from_slice(&decode(header)?).map_err(|_| refused())?;
    let signed = decode(signed)?;
    let known = keys.keys.iter().any(|key| {
        (header.kid.is_none() || key.kid == header.kid)
            && key.verifies(&header.alg, message.as_bytes(), &signed)
    });
    if header.crit.is_some() || !known {
        return Err(refused());
    }
    let claims: Value = serde_json::from_slice(&decode(claims)?).map_err(|_| refused())?;
    let text = |name: &str| claims[name].as_str();
    let ours = match &claims["aud"] {
        Value::String(audience) => audience == expected.client,
        Value::Array(audiences) => {
            audiences.iter().any(|one| one == expected.client)
                && (audiences.len() == 1 || text("azp") == Some(expected.client))
        }
        _ => false,
    };
    let time = |name: &str| claims[name].as_i64();
    let current = time("exp").is_some_and(|at| at > expected.now - LEEWAY)
        && time("iat").is_some_and(|at| at <= expected.now + LEEWAY)
        && time("nbf").is_none_or(|at| at <= expected.now + LEEWAY);
    if text("iss") != Some(expected.issuer)
        || !ours
        || !current
        || text("nonce") != Some(expected.nonce)
    {
        return Err(refused());
    }
    Ok(claims)
}

/// The person as the rest of the sign-in knows people from directories.
fn person(claims: &Value, issuer: &str, domain: &str) -> Result<(String, DirectoryUser)> {
    let subject = claims["sub"]
        .as_str()
        .filter(|subject| (1..=255).contains(&subject.len()))
        .ok_or_else(refused)?;
    // The address only names the account; one of another domain would reach into its names.
    let login = ["preferred_username", "upn", "email"]
        .iter()
        .filter_map(|name| normalize_login(claims[*name].as_str()?).ok())
        .find(|login| {
            login
                .rsplit_once('@')
                .is_some_and(|(_, suffix)| suffix == domain)
        })
        .ok_or_else(refused)?;
    // With too many groups the provider leaves them all out. Going on would take rights away
    // that somebody has, so it is refused and said.
    if claims["_claim_names"]["groups"].is_string() || claims["hasgroups"] == true {
        return Err(AuthError::TooManyGroups);
    }
    let groups: Vec<String> = match &claims["groups"] {
        Value::Array(groups) => groups
            .iter()
            .filter_map(Value::as_str)
            .take(GROUPS)
            .map(str::to_lowercase)
            .collect(),
        Value::String(group) => vec![group.to_lowercase()],
        _ => Vec::new(),
    };
    let display_name = claims["name"]
        .as_str()
        .map(|name| name.trim().chars().take(200).collect::<String>())
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .unwrap_or_else(|| login.clone());
    let mut id = Sha256::new();
    id.update(issuer.as_bytes());
    id.update([0]);
    id.update(subject.as_bytes());
    Ok((
        login,
        DirectoryUser {
            external_id: id.finalize().to_vec(),
            display_name,
            groups,
        },
    ))
}

/// An address at the provider: the same host as its issuer, so that a changed description
/// cannot send the secret elsewhere.
fn at_provider(address: &str, issuer: &Url) -> Result<Url> {
    let url = Url::parse(address).map_err(|_| AuthError::Unavailable)?;
    let same = url.scheme() == "https"
        && url.host_str() == issuer.host_str()
        && url.port_or_known_default() == issuer.port_or_known_default()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none();
    same.then_some(url).ok_or(AuthError::Unavailable)
}

async fn ask(tls: &Arc<ClientConfig>, url: &Url, form: Option<String>) -> Result<Bytes> {
    let host = url.host_str().ok_or(AuthError::Unavailable)?.to_owned();
    let port = url.port_or_known_default().unwrap_or(443);
    let name = ServerName::try_from(host.clone()).map_err(|_| AuthError::Unavailable)?;
    let path = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    };
    let authority = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let exchange = async {
        let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
            .await
            .map_err(|_| "connect")?;
        let tls = TlsConnector::from(tls.clone())
            .connect(name, tcp)
            .await
            .map_err(|_| "tls")?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| "http")?;
        let driver = tokio::spawn(connection);
        let request = match &form {
            Some(_) => Request::post(path)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded"),
            None => Request::get(path),
        }
        .header(header::HOST, authority)
        .header(header::ACCEPT, "application/json")
        .body(Full::new(Bytes::from(form.unwrap_or_default())))
        .map_err(|_| "http")?;
        let answer = async {
            let response = sender.send_request(request).await.map_err(|_| "http")?;
            let status = response.status();
            let body = Limited::new(response.into_body(), ANSWER)
                .collect()
                .await
                .map_err(|_| "too_large")?
                .to_bytes();
            if status.is_success() {
                Ok(body)
            } else if status.is_client_error() {
                Err("refused")
            } else {
                Err("server_error")
            }
        }
        .await;
        driver.abort();
        answer
    };
    match tokio::time::timeout(TIMEOUT, exchange).await {
        Ok(Ok(body)) => Ok(body),
        Ok(Err("refused")) => Err(refused()),
        other => {
            let reason = other.map_or("timeout", |result| result.err().unwrap_or_default());
            tracing::warn!(host, reason, "the sign-in provider did not answer");
            Err(AuthError::Unavailable)
        }
    }
}

async fn describe(tls: &Arc<ClientConfig>, issuer: &str) -> Result<(Url, Discovery)> {
    let own = Url::parse(issuer).map_err(|_| AuthError::InvalidInput)?;
    let place = Url::parse(&format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    ))
    .map_err(|_| AuthError::InvalidInput)?;
    let found: Discovery = serde_json::from_slice(&ask(tls, &place, None).await?)
        .map_err(|_| AuthError::Unavailable)?;
    // This also turns away addresses shared by every customer of a provider, such as `common`.
    if found.issuer != issuer {
        return Err(AuthError::InvalidInput);
    }
    for address in [
        &found.authorization_endpoint,
        &found.token_endpoint,
        &found.jwks_uri,
    ] {
        at_provider(address, &own)?;
    }
    Ok((own, found))
}

fn tls(ca_pem: Option<&str>) -> Result<Arc<ClientConfig>> {
    match ca_pem {
        Some(ca) => client_config(ca),
        None => {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let config = ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(|_| AuthError::Unavailable)?
            .with_root_certificates(roots)
            .with_no_client_auth();
            Ok(Arc::new(config))
        }
    }
}

fn token() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

impl AuthService {
    /// Checks the provider before anything is stored. The caller must be a platform
    /// administrator: a domain leads everybody who types it to this provider.
    pub async fn add_provider(&self, spec: &ProviderSpec, actor: Actor) -> Result<Uuid> {
        let domain = spec.domain.trim().to_ascii_lowercase();
        let issuer = spec.issuer.trim();
        let client = spec.client_id.trim();
        let ca = spec
            .ca_pem
            .as_deref()
            .map(str::trim)
            .filter(|ca| !ca.is_empty());
        let label = |part: &str| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if !domain.contains('.')
            || domain.len() > 253
            || !domain.split('.').all(label)
            || !issuer.starts_with("https://")
            || issuer.contains(['?', '#', '@'])
            || client.is_empty()
            || client.len() > 200
            || !client.bytes().all(|byte| byte.is_ascii_graphic())
            || spec.client_secret.is_empty()
            || spec.client_secret.len() > 1024
            || issuer.len() > 500
        {
            return Err(AuthError::InvalidInput);
        }
        describe(&tls(ca)?, issuer).await?;
        let id = Uuid::new_v4();
        let sealed = self.vault.seal_secret(id, spec.client_secret.as_bytes())?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('midas.tenant_id', $1, true)")
            .bind(spec.tenant.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO midas.directories (tenant_id, id, domain, kind, issuer, client_id, client_secret, ca_pem) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(spec.tenant).bind(id).bind(&domain).bind(spec.kind.as_str()).bind(issuer)
            .bind(client).bind(&sealed).bind(ca).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO midas.directory_domains (domain, tenant_id, directory_id) VALUES ($1, $2, $3)")
            .bind(&domain).bind(spec.tenant).bind(id).execute(&mut *tx).await?;
        let mut event = Event::new(Action::DirectoryConfigure, Outcome::Success, actor)
            .detail("directory_id", id.to_string())
            .detail("domain", domain.as_str())
            .detail("kind", spec.kind.as_str())
            .detail("issuer", issuer);
        event.tenant = Some(spec.tenant);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Replaces the secret before the provider lets the old one expire.
    pub async fn renew_provider(
        &self,
        tenant: Uuid,
        id: Uuid,
        secret: &Zeroizing<String>,
        actor: Actor,
    ) -> Result<bool> {
        if secret.is_empty() || secret.len() > 1024 {
            return Err(AuthError::InvalidInput);
        }
        let sealed = self.vault.seal_secret(id, secret.as_bytes())?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('midas.tenant_id', $1, true)")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query("UPDATE midas.directories SET client_secret = $3 WHERE tenant_id = $1 AND id = $2 AND kind <> 'ldap'")
            .bind(tenant).bind(id).bind(&sealed).execute(&mut *tx).await?.rows_affected() == 1;
        if changed {
            let mut event = Event::new(Action::DirectoryConfigure, Outcome::Success, actor)
                .detail("directory_id", id.to_string())
                .detail("change", "secret");
            event.tenant = Some(tenant);
            audit::append_tenant(&mut tx, &event).await?;
        }
        tx.commit().await?;
        Ok(changed)
    }

    async fn provider(&self, tenant: Uuid, id: Uuid) -> Result<Provider> {
        type Stored = (String, String, String, String, Vec<u8>, Option<String>);
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('midas.tenant_id', $1, true)")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await?;
        let row: Option<Stored> = sqlx::query_as("SELECT kind, domain, issuer, client_id, client_secret, ca_pem FROM midas.directories WHERE tenant_id = $1 AND id = $2 AND enabled AND kind <> 'ldap'")
            .bind(tenant).bind(id).fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        let (kind, domain, issuer, client_id, sealed, ca) = row.ok_or_else(refused)?;
        Ok(Provider {
            tenant,
            id,
            kind: Kind::parse(&kind).ok_or(AuthError::Unavailable)?,
            domain,
            issuer,
            client_id,
            secret: self.vault.open_secret(id, &sealed)?,
            tls: tls(ca.as_deref())?,
        })
    }

    fn callback(&self) -> String {
        format!("{}{CALLBACK}", self.origin)
    }

    /// Where the browser has to go to sign in, for the provider of this login's domain.
    pub async fn begin_oidc(
        &self,
        login: &str,
        binding: &BrowserBinding,
        source: IpAddr,
    ) -> Result<String> {
        self.limit(source).await?;
        let login = normalize_login(login).map_err(|_| refused())?;
        let domain = login.rsplit_once('@').map_or(login.as_str(), |(_, d)| d);
        let route: Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT tenant_id, directory_id FROM midas.directory_domains WHERE domain = $1",
        )
        .bind(domain)
        .fetch_optional(&self.pool)
        .await?;
        let (tenant, id) = route.ok_or_else(refused)?;
        let provider = self.provider(tenant, id).await?;
        let (_, found) = describe(&provider.tls, &provider.issuer).await?;
        let (nonce, verifier) = (token()?, Zeroizing::new(token()?));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = self.challenges.insert(
            binding,
            Pending {
                user: None,
                version: 0,
                ceremony: Ceremony::Oidc(Attempt {
                    tenant,
                    provider: id,
                    nonce: nonce.clone(),
                    verifier,
                }),
            },
        )?;
        let mut url =
            Url::parse(&found.authorization_endpoint).map_err(|_| AuthError::Unavailable)?;
        url.query_pairs_mut()
            .append_pair("client_id", &provider.client_id)
            .append_pair("response_type", "code")
            .append_pair("response_mode", "form_post")
            .append_pair("redirect_uri", &self.callback())
            .append_pair("scope", provider.kind.scope())
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if login.contains('@') {
            url.query_pairs_mut().append_pair("login_hint", &login);
        }
        Ok(url.into())
    }

    /// Ends the sign-in in the browser that began it.
    pub async fn finish_oidc(
        &self,
        state: &str,
        code: &str,
        binding: &BrowserBinding,
    ) -> Result<Authenticated> {
        let Ceremony::Oidc(attempt) = self.challenges.take(state, binding)?.ceremony else {
            return Err(refused());
        };
        if code.is_empty() || code.len() > CODE {
            return Err(refused());
        }
        let provider = self.provider(attempt.tenant, attempt.provider).await?;
        let (_, found) = describe(&provider.tls, &provider.issuer).await?;
        let secret = std::str::from_utf8(&provider.secret).map_err(|_| AuthError::Unavailable)?;
        // Built by the same rules as a query.
        let mut form = Url::parse("https://form.invalid/").map_err(|_| AuthError::Unavailable)?;
        form.query_pairs_mut()
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", &self.callback())
            .append_pair("client_id", &provider.client_id)
            .append_pair("client_secret", secret)
            .append_pair("code_verifier", &attempt.verifier);
        let place = Url::parse(&found.token_endpoint).map_err(|_| AuthError::Unavailable)?;
        let answer = ask(
            &provider.tls,
            &place,
            Some(form.query().unwrap_or_default().to_owned()),
        )
        .await?;
        let tokens: Tokens = serde_json::from_slice(&answer).map_err(|_| refused())?;
        let place = Url::parse(&found.jwks_uri).map_err(|_| AuthError::Unavailable)?;
        let keys: Keys = serde_json::from_slice(&ask(&provider.tls, &place, None).await?)
            .map_err(|_| AuthError::Unavailable)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| AuthError::Unavailable)?
            .as_secs() as i64;
        let claims = verify(
            &tokens.id_token,
            &keys,
            &Expected {
                issuer: &provider.issuer,
                client: &provider.client_id,
                nonce: &attempt.nonce,
                now,
            },
        )?;
        let (login, user) = person(&claims, &provider.issuer, &provider.domain)?;
        self.synchronise(
            (provider.tenant, provider.id),
            &login,
            user,
            AuthenticationMethod::Oidc,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use ring::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
    };
    use serde_json::json;

    use super::*;

    const ISSUER: &str = "https://login.example.com/one/v2.0";

    struct Signer(EcdsaKeyPair);

    impl Signer {
        fn new() -> Self {
            let random = SystemRandom::new();
            let key =
                EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
            Self(
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, key.as_ref(), &random)
                    .unwrap(),
            )
        }

        fn keys(&self, kid: &str) -> Keys {
            let point = self.0.public_key().as_ref();
            serde_json::from_value(json!({"keys": [{
                "kty": "EC", "crv": "P-256", "kid": kid, "use": "sig",
                "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
                "y": URL_SAFE_NO_PAD.encode(&point[33..]),
            }]}))
            .unwrap()
        }

        fn sign(&self, header: Value, claims: &Value) -> String {
            let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
            let message = format!("{}.{}", part(&header), part(claims));
            let signed = self
                .0
                .sign(&SystemRandom::new(), message.as_bytes())
                .unwrap();
            format!("{message}.{}", URL_SAFE_NO_PAD.encode(signed.as_ref()))
        }
    }

    fn claims() -> Value {
        json!({
            "iss": ISSUER, "aud": "client", "sub": "subject", "nonce": "once",
            "iat": 1000, "nbf": 1000, "exp": 4600,
            "name": "Kovács Anna", "preferred_username": "Anna@Example.com",
            "groups": ["AAAA-1", "bbbb-2"],
        })
    }

    fn check(token: &str, keys: &Keys) -> Result<Value> {
        verify(
            token,
            keys,
            &Expected {
                issuer: ISSUER,
                client: "client",
                nonce: "once",
                now: 2000,
            },
        )
    }

    #[test]
    fn only_a_token_for_this_sign_in_is_believed() {
        let signer = Signer::new();
        let keys = signer.keys("k1");
        let header = json!({"alg": "ES256", "kid": "k1"});
        let good = signer.sign(header.clone(), &claims());
        assert!(check(&good, &keys).is_ok());
        assert!(
            check(&good, &Signer::new().keys("k1")).is_err(),
            "another key"
        );
        assert!(check(&good, &signer.keys("k2")).is_err(), "an unknown key");
        for (name, value) in [
            ("iss", json!("https://login.example.com/two/v2.0")),
            ("iss", Value::Null),
            ("aud", json!("other")),
            ("aud", json!(["client", "other"])),
            ("aud", json!([])),
            ("nonce", json!("twice")),
            ("nonce", Value::Null),
            ("exp", json!(1800)),
            ("exp", Value::Null),
            ("iat", json!(2500)),
            ("nbf", json!(2500)),
        ] {
            let mut wrong = claims();
            wrong[name] = value.clone();
            let token = signer.sign(header.clone(), &wrong);
            assert!(check(&token, &keys).is_err(), "{name}: {value}");
        }
        let mut several = claims();
        several["aud"] = json!(["client", "other"]);
        several["azp"] = json!("client");
        assert!(check(&signer.sign(header.clone(), &several), &keys).is_ok());
        for header in [
            json!({"alg": "none"}),
            json!({"alg": "HS256", "kid": "k1"}),
            json!({"alg": "RS256", "kid": "k1"}),
            json!({"alg": "ES256", "kid": "k1", "crit": ["x"]}),
        ] {
            assert!(check(&signer.sign(header.clone(), &claims()), &keys).is_err());
        }
        let (message, _) = good.rsplit_once('.').unwrap();
        assert!(check(&format!("{message}."), &keys).is_err());
        assert!(check("a.b.c", &keys).is_err());
    }

    #[test]
    fn people_are_known_by_issuer_and_subject_and_stay_in_their_domain() {
        let (login, one) = person(&claims(), ISSUER, "example.com").unwrap();
        assert_eq!(login, "anna@example.com");
        assert_eq!(one.display_name, "Kovács Anna");
        assert_eq!(one.groups, ["aaaa-1", "bbbb-2"]);
        let mut renamed = claims();
        renamed["preferred_username"] = json!("anna.nagy@example.com");
        let (_, same) = person(&renamed, ISSUER, "example.com").unwrap();
        assert_eq!(same.external_id, one.external_id);
        let (_, other) = person(&claims(), "https://other.example.com", "example.com").unwrap();
        assert_ne!(other.external_id, one.external_id);
        assert!(person(&claims(), ISSUER, "other.com").is_err());
        assert!(person(&claims(), ISSUER, "ample.com").is_err());
        for (name, value) in [
            ("hasgroups", json!(true)),
            ("_claim_names", json!({"groups": "src1"})),
        ] {
            let mut many = claims();
            many[name] = value;
            assert!(matches!(
                person(&many, ISSUER, "example.com"),
                Err(AuthError::TooManyGroups)
            ));
        }
    }

    #[test]
    fn the_secret_goes_only_to_the_issuers_host() {
        let issuer = Url::parse(ISSUER).unwrap();
        assert!(at_provider("https://login.example.com/token", &issuer).is_ok());
        for wrong in [
            "http://login.example.com/token",
            "https://evil.example.com/token",
            "https://login.example.com:8443/token",
            "https://login.example.com@evil.example.com/token",
            "https://user@login.example.com/token",
            "token",
        ] {
            assert!(at_provider(wrong, &issuer).is_err(), "{wrong}");
        }
    }
}
