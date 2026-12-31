//! Platform-independent agent logic shared by the Windows and Linux agents.

pub mod applications;
pub mod backoff;
#[cfg(unix)]
pub mod companion;
pub mod connection;
pub mod directory;
pub mod domain;
pub mod enrollment;
pub mod health;
pub mod host;
pub mod inventory;
pub mod media;
pub mod metrics;
pub mod packages;
pub mod patches;
pub mod profile;
pub mod quick;
pub mod quiet;
pub mod recordings;
pub mod remote;

pub mod restart;
pub mod script;
pub mod sessions;
pub mod terminal;
pub mod tools;
pub mod update;
