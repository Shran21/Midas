//! Windows agent: service host, protected status pipe and enrollment state.

pub use midas_agent_core::host::{config, runner};

pub mod capture;
pub mod consent;
pub mod input;
pub mod ipc;
pub mod sessions;
pub mod status;
#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub async fn run_agent(
    paths: config::Paths,
    shutdown: tokio::sync::watch::Receiver<bool>,
    rule: ipc::SessionRule,
    pipe: String,
    sessions: Option<midas_agent_core::sessions::Probe>,
    remote: Option<std::sync::Arc<dyn midas_agent_core::remote::transport::Native>>,
) {
    let (state, observed) = tokio::sync::watch::channel(runner::State::Starting);
    let status = match std::env::current_exe() {
        Ok(image) => {
            let policy = ipc::Policy::for_program(rule, image);
            Some(tokio::spawn(ipc::serve(
                pipe,
                policy,
                observed,
                shutdown.clone(),
            )))
        }
        Err(error) => {
            tracing::error!(%error, "status pipe disabled: program path unknown");
            None
        }
    };
    runner::serve(
        paths,
        midas_protocol::enrollment::Platform::Windows,
        runner::Probes {
            remote,
            scripts: Some(|root| Ok(std::sync::Arc::new(win::scripts::Scripts::new(root)?))),
            terminal: Some(|| Ok(std::sync::Arc::new(win::terminal::Terminals::new()?))),
            tools: Some(|| Ok(std::sync::Arc::new(win::tools::Tools::new()?))),
            domain: Some(std::sync::Arc::new(win::domain::Computer)),
            provisioner: Some(std::sync::Arc::new(win::domain::Directory)),
            restarter: Some(std::sync::Arc::new(win::restart::Windows)),
            uptime: Some(win::restart::uptime),
            installer: Some(std::sync::Arc::new(win::packages::Packages)),
            package: "windows-x64-msi",
            replacer: Some(|folder| {
                let updates = win::update::open(folder)?;
                Ok(updates.map(|updates| {
                    updates as std::sync::Arc<dyn midas_agent_core::update::Backend>
                }))
            }),
            updater: Some(|root, windows, applications| {
                std::sync::Arc::new(win::patches::Sources {
                    windows,
                    applications: applications.then_some(root),
                })
            }),
            sessions,
            inventory: Some(std::sync::Arc::new(win::inventory::collect)),
            health: Some(std::sync::Arc::new(win::health::check)),
            checks: win::health::CHECKS.to_vec(),
            profile: midas_agent_core::profile::Profile::windows(
                win::inventory::installation_type().as_deref(),
            ),
        },
        state,
        shutdown,
    )
    .await;
    if let Some(status) = status
        && let Ok(Err(error)) = status.await
    {
        tracing::error!(%error, "status pipe stopped");
    }
}
