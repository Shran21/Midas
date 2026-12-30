use std::{sync::Arc, time::Duration};

use rustls::{
    CertificateError, RootCertStore,
    client::{WebPkiServerVerifier, danger::ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject},
};

/// Public roots, and the administrator's own root when there is one.
pub fn roots(own: Option<&[u8]>) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(pem) = own {
        let mut found = false;
        for certificate in CertificateDer::pem_slice_iter(pem) {
            let certificate = certificate.map_err(|_| "the CA file is not a PEM certificate")?;
            roots
                .add(certificate)
                .map_err(|_| "the CA file has a certificate that cannot be used as a root")?;
            found = true;
        }
        if !found {
            return Err("the CA file has no certificate".into());
        }
    }
    Ok(roots)
}

/// Whether browsers and agents will accept this certificate for every name, now and in two weeks.
pub fn inspect(
    chain: &[u8],
    key: &[u8],
    roots: RootCertStore,
    hosts: &[&str],
    now: Duration,
) -> Result<Option<&'static str>, String> {
    crate::transport::pem_resolver(chain, key)
        .map_err(|_| "the certificate and its private key are not a matching PEM pair")?;
    let chain = CertificateDer::pem_slice_iter(chain)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "the certificate is not in PEM form")?;
    let (first, rest) = chain.split_first().ok_or("the certificate file is empty")?;
    let verifier = WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(rustls::crypto::ring::default_provider()),
    )
    .build()
    .map_err(|error| error.to_string())?;
    let verify = |host: &str, at: Duration| {
        let name = ServerName::try_from(host.to_owned())
            .map_err(|_| rustls::Error::General("name".into()))?;
        verifier
            .verify_server_cert(first, rest, &name, &[], UnixTime::since_unix_epoch(at))
            .map(|_| ())
    };
    for host in hosts {
        verify(host, now).map_err(|error| match error {
            rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            ) => format!("the certificate does not cover {host}"),
            rustls::Error::InvalidCertificate(
                CertificateError::Expired | CertificateError::ExpiredContext { .. },
            ) => "the certificate has expired".into(),
            rustls::Error::InvalidCertificate(
                CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
            ) => "the certificate is not valid yet; check the clock of this machine".into(),
            rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
                "the certificate does not lead to a trusted root; add the intermediate \
                 certificates to its file, or give your own root in certificate.ca"
                    .into()
            }
            other => format!("the certificate cannot be used: {other}"),
        })?;
    }
    let soon = now + Duration::from_secs(14 * 86_400);
    Ok(hosts
        .iter()
        .any(|host| verify(host, soon).is_err())
        .then_some("the certificate expires within two weeks"))
}
