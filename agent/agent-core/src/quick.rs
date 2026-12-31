//! The conversation of a program without installation with its server, before it is a device.

use midas_protocol::{
    enrollment::PollAnswer,
    quick::{END_PATH, Finish, POLL_PATH, START_PATH, Start, Started},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::enrollment::{EnrollError, Identity, Server, post, refusal};

async fn ask<T: DeserializeOwned>(
    server: &Server,
    path: &str,
    body: &impl Serialize,
) -> Result<T, EnrollError> {
    let body = serde_json::to_vec(body).map_err(|_| EnrollError::Invalid)?;
    let (status, body) = post(server, path, body).await?;
    match status {
        200..=202 => serde_json::from_slice(&body).map_err(|_| EnrollError::Protocol),
        status => Err(refusal(status)),
    }
}

/// Asks for a code to read out. The key never leaves this process.
pub async fn start(
    server: &Server,
    identity: &Identity,
    computer: &str,
) -> Result<Started, EnrollError> {
    let request = Start {
        csr: identity
            .signing_request()
            .map_err(|_| EnrollError::Invalid)?,
        name: computer.to_owned(),
    };
    ask(server, START_PATH, &request).await
}

fn own(started: &Started) -> Finish {
    Finish {
        id: started.id,
        secret: started.secret.clone(),
    }
}

/// Whether a technician has used the code.
pub async fn poll(server: &Server, started: &Started) -> Result<PollAnswer, EnrollError> {
    ask(server, POLL_PATH, &own(started)).await
}

/// Ends everything the server has for this program.
pub async fn end(server: &Server, started: &Started) -> Result<(), EnrollError> {
    ask::<serde_json::Value>(server, END_PATH, &own(started))
        .await
        .map(|_| ())
}
