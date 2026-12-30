use std::{sync::Arc, time::Duration};

use clap::CommandFactory;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};

use super::{Layout, certificate, now, ours, postgres, probe, relay, settings};
use crate::transport::{pem_resolver, server_config};
use settings::Settings;

const OWN: &str = r#"
web_host = "midas.example.com"
agent_host = "agents.example.com"
[certificate]
cert = "/root/cert.pem"
key = "/root/key.pem"
"#;

const BACKUP: &str = if cfg!(windows) {
    "[backup]\nfolder = 'C:\\backup'\n"
} else {
    "[backup]\nfolder = \"/mnt/backup\"\n"
};

fn with(extra: &str) -> Result<Settings, String> {
    Settings::parse(&format!("{OWN}{extra}"))
}

#[test]
fn settings_have_safe_defaults_and_refuse_mistakes() {
    let settings = with("").unwrap();
    assert_eq!((settings.web_port, settings.agent_port), (443, 8444));
    assert_eq!(settings.origin(), "https://midas.example.com");
    assert_eq!(settings.local(443).to_string(), "127.0.0.1:443");
    assert_eq!(settings.database.port, 5432);

    for (text, reason) in [
        (
            OWN.replace("midas.example.com", "https://midas.example.com"),
            "web_host",
        ),
        (
            OWN.replace("midas.example.com", "Midas.example.com"),
            "web_host",
        ),
        (OWN.replace("midas.example.com", "192.0.2.1"), "web_host"),
        (OWN.replace("midas.example.com", "midas"), "web_host"),
        (format!("web_port = 8444\n{OWN}"), "two different ports"),
        (format!("web_prot = 1\n{OWN}"), "unknown field"),
        (
            format!("{OWN}[acme]\ncontact = \"a@example.com\""),
            "either",
        ),
        (
            OWN.split("[certificate]").next().unwrap().to_owned(),
            "either",
        ),
        (
            format!("{OWN}[relay]\nhost = \"relay\"\naddress = \"192.0.2.1\""),
            "relay.host",
        ),
        (
            format!(
                "{OWN}[mail]\nhost = \"smtp.example.com\"\nfrom = \"a@example.com\"\nuser = \"a\""
            ),
            "belong together",
        ),
        (
            format!(
                "{OWN}[mail]\nhost = \"smtp.example.com\"\nfrom = \"a@example.com\"\nsecurity = \"none\""
            ),
            "only for a relay",
        ),
        (
            format!("{OWN}[mail]\nhost = \"smtp.example.com\"\nfrom = \"a$(id)@example.com\""),
            "not allowed",
        ),
        (
            format!("{OWN}[backup]\nfolder = \"backups\""),
            "backup.folder",
        ),
        (format!("{OWN}{BACKUP}at = \"24:00\""), "backup.at"),
        (format!("{OWN}{BACKUP}at = \"2:30\""), "backup.at"),
        (format!("{OWN}{BACKUP}at = \"02:3x\""), "backup.at"),
        (format!("{OWN}{BACKUP}daily = 0"), "backup.daily"),
    ] {
        let error = Settings::parse(&text).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let acme = "web_host = \"midas.example.com\"\nagent_host = \"midas.example.com\"\n[acme]\ncontact = \"admin@example.com\"\n";
    assert!(Settings::parse(acme).unwrap_err().contains("accept_terms"));
    let acme = Settings::parse(&format!("{acme}accept_terms = true")).unwrap();
    assert_eq!(acme.hosts(), ["midas.example.com"]);
    assert!(!acme.acme.unwrap().production);
}

#[test]
fn the_server_knows_every_setting_written_for_it() {
    let own = with(&format!(
        "[relay]\nhost = \"relay.example.com\"\naddress = \"192.0.2.1\"\n[mail]\nhost = \"smtp.example.com\"\nfrom = \"MIDAS <midas@example.com>\"\nuser = \"midas\"\npassword_file = \"/root/smtp\"\n{BACKUP}"
    ))
    .unwrap();
    let backup = own.backup.as_ref().unwrap();
    assert_eq!(
        (backup.at.as_str(), backup.daily, backup.weekly),
        ("02:30", 14, 8)
    );
    let acme = Settings::parse("web_host = \"midas.example.com\"\nagent_host = \"agents.example.com\"\n[acme]\ncontact = \"admin@example.com\"\naccept_terms = true\nproduction = true").unwrap();
    let command = crate::config::Arguments::command();
    let known: Vec<_> = command
        .get_arguments()
        .filter_map(|argument| argument.get_env()?.to_str())
        .chain(["MIDAS_DATABASE_URL", "MIDAS_DATABASE_LOCAL_PLAINTEXT"])
        .collect();
    // Joining paths on Windows, where only these tests run, uses the other slash.
    let environment = |settings: &Settings, database: &str| -> Vec<_> {
        let lines = Layout::default().environment(settings, database);
        lines
            .into_iter()
            .map(|(name, value)| (name, value.replace('\\', "/")))
            .collect()
    };
    for settings in [&own, &acme] {
        let lines = environment(settings, "postgres://database");
        for (name, _) in &lines {
            assert!(known.contains(name), "{name}");
        }
        let text = settings::render(&lines).unwrap();
        assert!(text.contains("MIDAS_AUTH_ORIGIN=\"https://midas.example.com\"\n"));
    }
    let text = settings::render(&environment(&own, "")).unwrap();
    assert!(text.contains("MIDAS_SMTP_SECURITY=\"starttls\"\n"));
    assert!(text.contains("MIDAS_SMTP_FROM=\"MIDAS <midas@example.com>\"\n"));
    assert!(!text.contains("MIDAS_ACME"));
    assert!(text.contains("/backup/revoked\"\n"), "{text}");
    let text = settings::render(&environment(&acme, "")).unwrap();
    assert!(text.contains("MIDAS_ACME_DOMAINS=\"midas.example.com,agents.example.com\"\n"));
    assert!(!text.contains("MIDAS_TLS"));
    assert!(settings::render(&[("NAME", "a\"\nOTHER=1".into())]).is_err());
}

#[test]
fn a_service_starts_from_the_same_file_as_the_systemd_unit() {
    let settings = with(
        "[relay]\nhost = \"relay.example.com\"\naddress = \"192.0.2.1\"\n[mail]\nhost = \"smtp.example.com\"\nfrom = \"MIDAS <midas@example.com>\"",
    )
    .unwrap();
    let url = "postgres://midas_server:secret@127.0.0.1:5432/midas";
    let text = settings::render(&Layout::default().environment(&settings, url)).unwrap();
    let mut lines = settings::parse(&text).unwrap();
    lines.extend(settings::parse("# more\n\nMIDAS_DATABASE_POOL_SIZE=20\n").unwrap());
    let (arguments, database) = crate::config::Arguments::from_settings(lines).unwrap();
    arguments.validate().unwrap();
    assert_eq!(arguments.bind.to_string(), "0.0.0.0:443");
    assert_eq!(arguments.turn_urls.len(), 2);
    assert_eq!(
        arguments.smtp_from.as_deref(),
        Some("MIDAS <midas@example.com>")
    );
    assert!(arguments.tls_key.unwrap().ends_with("tls.key"));
    let database = database.unwrap();
    assert_eq!((database.url.as_str(), database.connections), (url, 20));
    assert!(database.local_plaintext);

    let acme = Settings::parse("web_host = \"midas.example.com\"\nagent_host = \"agents.example.com\"\n[acme]\ncontact = \"admin@example.com\"\naccept_terms = true").unwrap();
    let text = settings::render(&Layout::default().environment(&acme, url)).unwrap();
    let (arguments, _) =
        crate::config::Arguments::from_settings(settings::parse(&text).unwrap()).unwrap();
    assert!(arguments.acme_accept_terms && !arguments.acme_production);
    assert_eq!(arguments.acme_domain.len(), 2);

    let wrong = |text: &str| {
        crate::config::Arguments::from_settings(settings::parse(text).unwrap())
            .err()
            .unwrap()
    };
    assert!(wrong("MIDAS_BNID=x").contains("MIDAS_BNID"));
    let error = wrong("MIDAS_SMTP_PORT=secret");
    assert!(!error.contains("secret"), "{error}");
    assert!(settings::parse("no sign").is_err());
}

#[test]
fn the_password_verifier_is_the_one_postgres_makes() {
    use base64::Engine;
    // The example exchange of RFC 7677, section 3.
    let salt = base64::engine::general_purpose::STANDARD
        .decode("W22ZaJ0SNY7soEsUEjb6gQ==")
        .unwrap();
    assert_eq!(
        postgres::verifier("pencil", &salt),
        "SCRAM-SHA-256$4096:W22ZaJ0SNY7soEsUEjb6gQ==$WG5d8oPm3OtcPnkdi4Uo7BkeZkBFzpcXkuLmtbsT4qY=:wfPLwcE6nTWhTAmQ7tl2KeoiWGPlZqQxSrmfPwDl2dU="
    );
}

#[test]
fn the_relay_keeps_its_forbidden_destinations() {
    let mut settings = with("[relay]\nhost = \"relay.example.com\"\naddress = \"192.0.2.10\"\n")
        .unwrap()
        .relay
        .unwrap();
    let text = relay::configuration(&settings, "0123456789abcdef").unwrap();
    assert!(text.starts_with(relay::MARK));
    assert!(text.contains("  secret: \"0123456789abcdef\"\n"));
    assert!(text.contains("  relay_ipv4_addr: \"192.0.2.10\"\n"));
    assert!(text.contains("  # relay_ipv6_addr:"));
    assert!(text.contains("    - \"127.0.0.0/8\"\n"));
    assert!(text.contains("  whitelist_peers: []\n"));
    settings.address6 = Some("2001:db8::1".parse().unwrap());
    let text = relay::configuration(&settings, "0123456789abcdef").unwrap();
    assert!(text.contains("  relay_ipv6_addr: \"2001:db8::1\"\n"));
    crate::turn::Relay::new(
        relay::urls(&settings).split(',').map(Into::into).collect(),
        "0123456789abcdef",
        300,
    )
    .unwrap();
}

#[test]
fn only_our_own_backups_are_cleaned_up() {
    assert!(ours("midas-1798613577.dump"));
    for name in [
        "midas-before-move.dump",
        "midas-1798613577.dump.partial",
        "other.dump",
    ] {
        assert!(!ours(name), "{name}");
    }
}

struct Authority {
    pem: String,
    issuer: Issuer<'static, KeyPair>,
}

impl Authority {
    fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let pem = params.self_signed(&key).unwrap().pem();
        Self {
            pem,
            issuer: Issuer::new(params, key),
        }
    }

    fn issue(&self, hosts: &[&str], days: std::ops::Range<i64>) -> (String, String) {
        let key = KeyPair::generate().unwrap();
        let mut params =
            CertificateParams::new(hosts.iter().map(|h| h.to_string()).collect::<Vec<_>>())
                .unwrap();
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now + time::Duration::days(days.start);
        params.not_after = now + time::Duration::days(days.end);
        let certificate = params.signed_by(&key, &self.issuer).unwrap();
        (certificate.pem(), key.serialize_pem())
    }
}

#[test]
fn a_certificate_nobody_would_accept_is_refused_before_it_is_used() {
    let hosts = ["midas.example.com", "agents.example.com"];
    let authority = Authority::new();
    let inspect = |(chain, key): &(String, String), own: Option<&str>| {
        certificate::inspect(
            chain.as_bytes(),
            key.as_bytes(),
            certificate::roots(own.map(str::as_bytes)).unwrap(),
            &hosts,
            now(),
        )
    };
    let good = authority.issue(&hosts, -1..90);
    let root = Some(authority.pem.as_str());
    assert_eq!(inspect(&good, root), Ok(None));
    assert!(inspect(&good, None).unwrap_err().contains("trusted root"));
    let ending = authority.issue(&hosts, -80..10);
    assert!(
        inspect(&ending, root)
            .unwrap()
            .unwrap()
            .contains("two weeks")
    );
    for (pair, reason) in [
        (authority.issue(&hosts, -90..-1), "expired"),
        (authority.issue(&hosts, 1..90), "not valid yet"),
        (
            authority.issue(&hosts[..1], -1..90),
            "does not cover agents.example.com",
        ),
        ((good.0.clone(), ending.1.clone()), "matching"),
        ((String::new(), good.1.clone()), "PEM"),
    ] {
        let error = inspect(&pair, root).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    assert!(certificate::roots(Some(b"nothing")).is_err());
}

#[test]
fn a_new_agent_authority_can_issue_device_certificates() {
    let (certificate, key) = super::agent_authority().unwrap();
    crate::enrollment::Authority::from_pem(&certificate, &key).unwrap();
}

#[tokio::test]
async fn the_probes_see_what_a_browser_and_a_stranger_see() {
    let host = "midas.example.com";
    let authority = Authority::new();
    let (chain, key) = authority.issue(&[host], -1..90);
    let resolver = pem_resolver(chain.as_bytes(), key.as_bytes()).unwrap();
    let web = server_config(resolver.clone(), None, None).unwrap();
    let devices = server_config(resolver, Some(authority.pem.as_bytes()), None).unwrap();
    let mut addresses = Vec::new();
    for config in [web, devices] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        addresses.push(listener.local_addr().unwrap());
        tokio::spawn(
            axum_server::from_tcp_rustls(
                listener,
                axum_server::tls_rustls::RustlsConfig::from_config(Arc::clone(&config)),
            )
            .unwrap()
            .serve(crate::web_router().into_make_service()),
        );
    }
    let roots = certificate::roots(Some(authority.pem.as_bytes())).unwrap();
    let page = |path| probe::page(addresses[0], host, roots.clone(), path);
    assert_eq!(page("/health/live").await.unwrap(), r#"{"status":"ok"}"#);
    assert!(page("/missing").await.unwrap_err().contains("404"));
    let public = certificate::roots(None).unwrap();
    assert!(
        probe::page(addresses[0], host, public, "/health/live")
            .await
            .unwrap_err()
            .contains("no trusted connection")
    );
    assert!(
        probe::page(
            addresses[0],
            "other.example.com",
            roots.clone(),
            "/health/live"
        )
        .await
        .is_err()
    );
    probe::device_listener(addresses[1], host, roots.clone())
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_secs(15),
            probe::device_listener(addresses[0], host, roots)
        )
        .await
        .unwrap()
        .is_err()
    );
}

#[tokio::test]
async fn the_relay_is_only_well_when_it_answers_our_question() {
    let relay = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = relay.local_addr().unwrap();
    let answers = tokio::spawn(async move {
        let mut request = [0u8; 64];
        // The first answer belongs to somebody else's question.
        for wrong in [true, false] {
            let (length, from) = relay.recv_from(&mut request).await.unwrap();
            assert_eq!(length, 20);
            assert_eq!(&request[..8], [0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42]);
            let mut answer = request[..20].to_vec();
            answer[0] = 1;
            answer[19] ^= u8::from(wrong);
            relay.send_to(&answer, from).await.unwrap();
        }
    });
    super::relay::probe(address).await.unwrap();
    answers.await.unwrap();
}
