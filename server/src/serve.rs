//! The server's life from its settings to an orderly stop.

use std::{sync::Arc, time::Duration};

use axum_server::{
    Handle,
    tls_rustls::{RustlsAcceptor, RustlsConfig},
};
use futures_util::StreamExt;

use crate::{
    agent::AgentProtocol,
    agent_router_with,
    config::Arguments,
    database::Database,
    enrollment::{Authority, Enrollment},
    limits::{Limited, patient},
    router,
    transport::{PeerCertificates, TransportError, pem_resolver, server_config},
    web_router_with,
};

pub async fn run(
    args: Arguments,
    database: Option<Database>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), TransportError> {
    args.validate()?;
    if database.is_some() {
        tracing::info!("runtime database connected");
    }
    let enrollment = match (&database, &args.agent_ca_key) {
        (Some(database), Some(key)) => {
            let certificate =
                std::fs::read_to_string(args.agent_ca.as_ref().ok_or("missing agent CA")?)?;
            let key = crate::config::private_pem(key)?;
            Some(Arc::new(Enrollment::new(
                database,
                Authority::from_pem(&certificate, &key)?,
            )))
        }
        (None, Some(_)) => return Err("device enrollment requires a database".into()),
        _ => None,
    };
    if let Some(enrollment) = &enrollment {
        enrollment.load_halt().await?;
    }
    if args.agent_bind.is_some() && enrollment.is_none() {
        return Err("the agent listener requires a database and --agent-ca-key".into());
    }
    if let (Some(enrollment), Some(file)) = (&enrollment, &args.turn_secret_file) {
        let secret = zeroize::Zeroizing::new(std::fs::read_to_string(file)?);
        enrollment.set_turn(crate::turn::Relay::new(
            args.turn_urls.clone(),
            &secret,
            args.turn_credential_seconds,
        )?);
    }
    let mailer = Arc::new(mailer(&args)?);
    if let (Some(database), Some(key)) = (&database, &args.audit_key_file) {
        let checkpoints = checkpoints(&args, database, key, mailer.clone())?;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(error) = checkpoints.tick().await {
                    tracing::error!(%error, "audit checkpoint failed");
                }
            }
        });
    }
    if let (Some(database), Some(enrollment), Some(folder)) =
        (&database, &enrollment, &args.revocation_dir)
    {
        let revoked = enrollment.revoked.clone();
        let journal = crate::revocations::Journal::new(database, folder.clone(), revoked);
        tokio::spawn(journal.run());
    }
    if let Some(enrollment) = enrollment.clone() {
        let mailer = mailer.clone();
        let reports = mailer.clone();
        let delivering = enrollment.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tick.tick().await;
                if let Err(error) = delivering.deliver(&mailer).await {
                    tracing::error!(%error, "alert delivery failed");
                }
                if let Err(error) = delivering.deliver_webhooks().await {
                    tracing::error!(%error, "alert webhook delivery failed");
                }
            }
        });
        let reporting = enrollment.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(error) = reporting.deliver_reports(&reports).await {
                    tracing::error!(?error, "report delivery failed");
                }
            }
        });
        let telling = enrollment.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(crate::push::EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(error) = telling.deliver_push().await {
                    tracing::error!(?error, "push delivery failed");
                }
            }
        });
        let updating = enrollment.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(error) = updating.update_tick().await {
                    tracing::error!(?error, "agent updates failed");
                }
            }
        });
        let scheduling = enrollment.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(crate::script_jobs::TICK);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(error) = scheduling.script_tick().await {
                    tracing::error!(?error, "script scheduling failed");
                }
            }
        });
        tokio::spawn(async move {
            let keepalive = AgentProtocol::default().keepalive;
            let mut tick = tokio::time::interval(keepalive);
            let mut maintained: Option<std::time::Instant> = None;
            loop {
                tick.tick().await;
                if let Err(error) = enrollment.sweep(keepalive.saturating_mul(3)).await {
                    tracing::error!(%error, "offline sweep failed");
                }
                if let Err(error) = enrollment.quick_sweep().await {
                    tracing::error!(%error, "ending quick support failed");
                }
                if let Err(error) = enrollment.alert_sweep().await {
                    tracing::error!(%error, "alert sweep failed");
                }
                if maintained.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600)) {
                    enrollment.maintain().await;
                    // What went wrong is in the log already.
                    let _ = enrollment.retain().await;
                    maintained = Some(std::time::Instant::now());
                }
            }
        });
    }
    let mut web = web_router_with(enrollment.clone());
    if let Some(origin) = &args.auth_origin {
        use crate::auth::{AuthConfig, http::WebAuth, sessions::SessionConfig};
        let database = database
            .as_ref()
            .ok_or("browser authentication requires a database")?;
        let key = crate::config::authentication_key(
            args.auth_key_file
                .as_deref()
                .ok_or("missing authentication key file")?,
        )?;
        if let Some(enrollment) = &enrollment {
            enrollment.set_webhooks(Arc::new(crate::channels::Webhooks::new(&key)));
            enrollment.set_push(crate::push::Pusher::new(&key, origin)?);
            if let Some(agents) = &args.quick_agents {
                let (host, port) = agents
                    .rsplit_once(':')
                    .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
                    .filter(|(host, _)| !host.is_empty())
                    .ok_or("quick-agents must be host:port")?;
                enrollment.set_quick(crate::quick::Quick {
                    agents: midas_protocol::quick::Agents { host, port },
                    program: args.quick_program.clone(),
                    origin: origin.clone(),
                });
            }
            if let Some(directory) = &args.recording_dir {
                enrollment.set_recordings(crate::recordings::Store::open(
                    directory.clone(),
                    &key,
                    args.recording_total_mib << 20,
                )?);
            }
            if let Some(directory) = &args.package_dir {
                enrollment.set_packages(crate::packages::Store::open(
                    directory.clone(),
                    args.package_max_mib << 20,
                    args.package_total_mib << 20,
                )?);
                let publishers = midas_release::publishers();
                if !publishers.is_empty() {
                    enrollment.set_releases(publishers, directory)?;
                }
            }
        }
        let mut auth = WebAuth::new(
            database,
            AuthConfig::new(origin.clone(), key),
            SessionConfig {
                absolute_lifetime: Duration::from_secs(args.session_seconds),
                idle_lifetime: Duration::from_secs(args.session_idle_seconds),
            },
            args.session_socket_capacity,
        )
        .await?;
        if let Some(enrollment) = &enrollment {
            auth = auth.with_enrollment(enrollment.clone());
        }
        web = web.merge(crate::auth::http::router(Arc::new(auth)));
        tracing::info!("browser authentication enabled");
    }
    if let Some(directory) = &args.web_dir {
        web = web.merge(crate::panel::Panel::open(directory)?.router());
    }
    if args.tls_cert.is_none() && args.acme_domain.is_empty() {
        let listener = tokio::net::TcpListener::bind(args.bind).await?;
        tracing::info!(address = %listener.local_addr()?, "development server listening");
        axum::serve(listener, router())
            .with_graceful_shutdown(stop)
            .await?;
        return Ok(());
    }
    let handle = Handle::new();
    let web_listener = std::net::TcpListener::bind(args.bind)?;
    web_listener.set_nonblocking(true)?;
    let agent_listener = args
        .agent_bind
        .map(std::net::TcpListener::bind)
        .transpose()?;
    if let Some(listener) = &agent_listener {
        listener.set_nonblocking(true)?;
    }
    let ca = args.agent_ca.as_ref().map(std::fs::read).transpose()?;
    let crl = args.agent_crl.as_ref().map(std::fs::read).transpose()?;
    let mut acme = if let Some(cache) = &args.acme_cache {
        if !cache.is_dir() {
            return Err("ACME cache must be an existing private directory".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if std::fs::metadata(cache)?.permissions().mode() & 0o077 != 0 {
                return Err("ACME cache permissions must exclude group and other users".into());
            }
        }
        Some(
            rustls_acme::AcmeConfig::new(args.acme_domain.clone())
                .contact([format!(
                    "mailto:{}",
                    args.acme_contact.as_deref().unwrap_or_default()
                )])
                .cache(rustls_acme::caches::DirCache::new(cache.clone()))
                .directory_lets_encrypt(args.acme_production)
                .state(),
        )
    } else {
        None
    };
    let resolver: Arc<dyn rustls::server::ResolvesServerCert> = if let Some(state) = &acme {
        state.resolver()
    } else {
        pem_resolver(
            &std::fs::read(args.tls_cert.as_ref().ok_or("missing TLS certificate")?)?,
            &std::fs::read(args.tls_key.as_ref().ok_or("missing TLS key")?)?,
        )?
    };
    let public_config = server_config(resolver.clone(), None, None)?;
    let operational_config = ca
        .as_deref()
        .map(|ca| server_config(resolver, Some(ca), crl.as_deref()))
        .transpose()?;
    let acme_acceptor = acme
        .as_ref()
        .map(|state| state.axum_acceptor(public_config.clone()));
    let worker = acme.take().map(|mut state| {
        tokio::spawn(async move {
            while let Some(event) = state.next().await {
                match event {
                    Ok(event) => tracing::info!(?event, "ACME state updated"),
                    Err(_) => {
                        tracing::warn!("ACME operation failed; automatic retry remains active")
                    }
                }
            }
        })
    });
    let public_handle = handle.clone();
    let public = async move {
        tracing::info!(address = %web_listener.local_addr()?, "HTTPS listener started");
        if let Some(acceptor) = acme_acceptor {
            let mut server = axum_server::from_tcp(web_listener)?.acceptor(Limited::new(acceptor));
            patient(&mut server);
            server
                .handle(public_handle)
                .serve(web.into_make_service_with_connect_info::<std::net::SocketAddr>())
                .await
        } else {
            let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(public_config));
            let mut server = axum_server::from_tcp(web_listener)?.acceptor(Limited::new(acceptor));
            patient(&mut server);
            server
                .handle(public_handle)
                .serve(web.into_make_service_with_connect_info::<std::net::SocketAddr>())
                .await
        }
    };
    let agent_handle = handle.clone();
    let operational = async move {
        if let (Some(listener), Some(config)) = (agent_listener, operational_config) {
            tracing::info!(address = %listener.local_addr()?, "mTLS listener started");
            let protocol = AgentProtocol {
                identities: enrollment,
                ..AgentProtocol::default()
            };
            let mut server =
                axum_server::from_tcp(listener)?.acceptor(PeerCertificates::new(config));
            patient(&mut server);
            server
                .handle(agent_handle)
                .serve(agent_router_with(protocol).into_make_service())
                .await
        } else {
            std::future::pending::<std::io::Result<()>>().await
        }
    };
    tokio::pin!(public, operational);
    let result = tokio::select! {
        result = &mut public => result,
        result = &mut operational => result,
        () = stop => {
            handle.graceful_shutdown(Some(Duration::from_secs(10)));
            if args.agent_bind.is_some() { tokio::try_join!(&mut public, &mut operational).map(|_| ()) }
            else { public.await }
        }
    };
    handle.shutdown();
    if let Some(worker) = worker {
        worker.abort();
    }
    result?;
    tracing::info!("server stopped");
    Ok(())
}

fn mailer(args: &Arguments) -> Result<crate::alerts::Mailer, TransportError> {
    match &args.smtp_host {
        Some(host) => {
            let credentials = match (&args.smtp_user, &args.smtp_password_file) {
                (Some(user), Some(file)) => Some((
                    user.clone(),
                    zeroize::Zeroizing::new(std::fs::read_to_string(file)?.trim_end().to_owned()),
                )),
                _ => None,
            };
            let settings = crate::alerts::SmtpSettings {
                host: host.clone(),
                port: args.smtp_port,
                security: match args.smtp_security.as_str() {
                    "tls" => crate::alerts::SmtpSecurity::Tls,
                    "none" => crate::alerts::SmtpSecurity::None,
                    _ => crate::alerts::SmtpSecurity::Starttls,
                },
                credentials,
                from: args.smtp_from.clone().unwrap_or_default(),
            };
            crate::alerts::Mailer::smtp(&settings).map_err(Into::into)
        }
        None => {
            tracing::warn!("no SMTP relay configured; alert e-mail stays queued");
            Ok(crate::alerts::Mailer::Disabled)
        }
    }
}

fn checkpoints(
    args: &Arguments,
    database: &Database,
    key: &std::path::Path,
    mailer: Arc<crate::alerts::Mailer>,
) -> Result<crate::checkpoints::Checkpoints, TransportError> {
    use crate::checkpoints::{Checkpoints, Receiver, Signer, Sink};
    let mut sinks = Vec::new();
    if let Some(folder) = &args.audit_folder {
        sinks.push(Sink::Folder(folder.clone()));
    }
    if let Some(url) = &args.audit_url {
        let token = match &args.audit_token_file {
            Some(file) => Some(zeroize::Zeroizing::new(std::fs::read_to_string(file)?)),
            None => None,
        };
        let own = args.audit_ca.as_ref().map(std::fs::read).transpose()?;
        let roots = crate::install::certificate::roots(own.as_deref())?;
        sinks.push(Sink::Https(Box::new(Receiver::new(url, token, roots)?)));
    }
    if let Some(address) = &args.audit_mail {
        sinks.push(Sink::Mail(address.clone()));
    }
    if sinks.is_empty() {
        tracing::warn!("audit checkpoints stay on this server; a shortened log could go unnoticed");
    }
    Ok(Checkpoints::new(
        database,
        Signer::new(&*crate::config::authentication_key(key)?)?,
        args.auth_origin
            .as_ref()
            .map(|origin| origin.origin().ascii_serialization())
            .unwrap_or_default(),
        Duration::from_secs(u64::from(args.audit_minutes) * 60),
        sinks,
        mailer,
    ))
}
