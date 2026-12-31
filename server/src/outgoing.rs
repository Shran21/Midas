//! One request to a named host over TLS, for the few places the server itself speaks to others.

use std::{sync::Arc, time::Duration};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use tokio_rustls::TlsConnector;
use webauthn_rs::prelude::Url;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Trusts what the public web trusts.
pub fn public_roots() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

pub fn client(roots: RootCertStore) -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

pub struct Ask<'a> {
    pub method: Method,
    pub url: &'a Url,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// The longest answer that is read.
    pub limit: usize,
}

/// The status and body of the answer, or a short word for what went wrong. Redirects are not
/// followed, so nothing goes to a host that was not named.
pub async fn send(tls: &Arc<ClientConfig>, ask: Ask<'_>) -> Result<(u16, Bytes), &'static str> {
    let host = ask.url.host_str().ok_or("invalid_url")?.to_owned();
    let port = ask.url.port_or_known_default().unwrap_or(443);
    if ask.url.scheme() != "https" {
        return Err("invalid_url");
    }
    let name = ServerName::try_from(host.clone()).map_err(|_| "invalid_url")?;
    let path = match ask.url.query() {
        Some(query) => format!("{}?{query}", ask.url.path()),
        None => ask.url.path().to_owned(),
    };
    let authority = match ask.url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let mut request = Request::builder()
        .method(ask.method)
        .uri(path)
        .header(header::HOST, authority);
    for (name, value) in ask.headers {
        request = request.header(name, value);
    }
    let request = request
        .body(Full::new(Bytes::from(ask.body)))
        .map_err(|_| "http")?;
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
        let answer = async {
            let response = sender.send_request(request).await.map_err(|_| "http")?;
            let status = response.status().as_u16();
            let body = Limited::new(response.into_body(), ask.limit)
                .collect()
                .await
                .map_err(|_| "too_large")?
                .to_bytes();
            Ok((status, body))
        }
        .await;
        driver.abort();
        answer
    };
    tokio::time::timeout(TIMEOUT, exchange)
        .await
        .map_err(|_| "timeout")?
}
