use std::net::SocketAddr;

use axum::{Json, Router, routing::get};
use serde::Serialize;

pub mod administration;
pub mod agent;
pub mod agent_updates;
pub mod alerts;
pub mod audit;
pub mod auth;
pub mod authorization;
pub mod channels;
pub mod checkpoints;
pub mod config;
pub mod connector;
pub mod database;
pub mod devices;
pub mod discovery;
pub mod domain_join;
pub mod domain_package;
pub mod enrollment;
pub mod halt;
pub mod health;
pub mod install;
pub mod inventory;
pub mod limits;
pub mod maintenance;
pub mod metrics;
pub mod operators;
pub mod outgoing;
pub mod packages;
pub mod panel;
pub mod patches;
pub mod policy;
pub mod providers;
pub mod push;
pub mod quick;
pub mod recordings;
pub mod remediation;
pub mod remote_grants;
pub mod remote_requests;
pub mod remote_sessions;
pub mod reports;
pub mod restarts;
pub mod retention;
pub mod revocations;
pub mod script_jobs;
pub mod script_runs;
pub mod scripts;
pub mod serve;
#[cfg(windows)]
pub mod service;
pub mod terminals;
pub(crate) mod tools;
pub mod transport;
pub mod turn;

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

pub fn router() -> Router {
    Router::new().route(
        "/health/live",
        get(|| async { Json(Health { status: "ok" }) }),
    )
}

pub fn validate_development_address(address: SocketAddr) -> Result<SocketAddr, &'static str> {
    if !address.ip().is_loopback() {
        return Err("the development server must bind to a loopback address");
    }
    Ok(address)
}

pub fn web_router() -> Router {
    web_router_with(None)
}

pub fn web_router_with(enrollment: Option<std::sync::Arc<enrollment::Enrollment>>) -> Router {
    let agent = match enrollment {
        Some(enrollment) => enrollment::router(enrollment.clone()).merge(quick::router(enrollment)),
        None => Router::new().route(
            midas_protocol::enrollment::ENROLL_PATH,
            axum::routing::post(unavailable),
        ),
    };
    router()
        .merge(agent)
        .layer(axum::middleware::from_fn(observe))
}

pub fn agent_router() -> Router {
    agent_router_with(agent::AgentProtocol::default())
}

pub fn agent_router_with(protocol: agent::AgentProtocol) -> Router {
    agent::router(protocol).layer(axum::middleware::from_fn(observe))
}

async fn unavailable() -> axum::http::StatusCode {
    axum::http::StatusCode::SERVICE_UNAVAILABLE
}

async fn observe(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let started = std::time::Instant::now();
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or("unmatched", axum::extract::MatchedPath::as_str)
        .to_owned();
    let response = next.run(limits::punctual(request)).await;
    tracing::info!(
        route,
        status = response.status().as_u16(),
        duration_ms = started.elapsed().as_millis() as u64,
        "request completed"
    );
    response
}
