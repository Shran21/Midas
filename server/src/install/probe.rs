use std::{net::SocketAddr, sync::Arc, time::Duration};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use rustls::{AlertDescription, ClientConfig, RootCertStore, pki_types::ServerName};
use tokio::io::AsyncReadExt;
use tokio_rustls::{TlsConnector, client::TlsStream};

async fn connect(
    address: SocketAddr,
    host: &str,
    roots: RootCertStore,
) -> Result<TlsStream<tokio::net::TcpStream>, String> {
    let config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|error| error.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(|_| "invalid host name")?;
    let tcp = tokio::net::TcpStream::connect(address)
        .await
        .map_err(|error| format!("nothing answers on {address}: {error}"))?;
    TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|error| format!("no trusted connection to {host}: {error}"))
}

/// Fetches a path as a browser would: with the real name and a verified certificate.
pub async fn page(
    address: SocketAddr,
    host: &str,
    roots: RootCertStore,
    path: &str,
) -> Result<String, String> {
    let exchange = async {
        let tls = connect(address, host, roots).await?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|error| error.to_string())?;
        let driver = tokio::spawn(connection);
        let request = Request::get(path)
            .header(header::HOST, host)
            .body(Empty::<Bytes>::new())
            .map_err(|error| error.to_string())?;
        let response = sender
            .send_request(request)
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status();
        let body = Limited::new(response.into_body(), 1 << 20)
            .collect()
            .await
            .map_err(|error| error.to_string())?
            .to_bytes();
        driver.abort();
        if !status.is_success() {
            return Err(format!("{path} answers with {status}"));
        }
        String::from_utf8(body.to_vec()).map_err(|_| format!("{path} is not text"))
    };
    tokio::time::timeout(Duration::from_secs(10), exchange)
        .await
        .map_err(|_| "no answer within ten seconds".to_owned())?
}

/// The agents' listener has to turn away whoever has no device certificate.
pub async fn device_listener(
    address: SocketAddr,
    host: &str,
    roots: RootCertStore,
) -> Result<(), String> {
    let exchange = async {
        let mut tls = connect(address, host, roots).await?;
        // With TLS 1.3 the refusal arrives only after the client's side of the handshake.
        match tls.read(&mut [0u8; 1]).await {
            Err(error)
                if error.get_ref().is_some_and(|error| {
                    matches!(
                        error.downcast_ref::<rustls::Error>(),
                        Some(rustls::Error::AlertReceived(
                            AlertDescription::CertificateRequired
                        ))
                    )
                }) =>
            {
                Ok(())
            }
            other => Err(format!(
                "the agents' listener did not ask for a certificate: {other:?}"
            )),
        }
    };
    tokio::time::timeout(Duration::from_secs(10), exchange)
        .await
        .map_err(|_| "no answer within ten seconds".to_owned())?
}
