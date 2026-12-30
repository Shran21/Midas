use clap::Parser;
use midas_server::{config::Arguments, database::Database, serve, transport::TransportError};
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), TransportError> {
    #[cfg(windows)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|word| word == "service")
    {
        return midas_server::service::dispatch().map_err(Into::into);
    }
    let args = Arguments::parse();
    args.validate()?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let database = Database::from_env().await?;
            serve::run(args, database, shutdown_signal()).await
        })
}

async fn shutdown_signal() {
    let interrupt = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to install interrupt handler");
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => tracing::error!(%error, "failed to install termination handler"),
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = interrupt => {},
        () = terminate => {},
    }
}
