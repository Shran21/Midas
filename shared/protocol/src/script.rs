//! One script run on one device. The server announces the run, the agent answers with a
//! single-use challenge and the account it runs scripts as; the grant signed for both arrives
//! with the parameters, and the text follows in pieces. Output comes back while the script runs.

use prost::Message;

/// Offered only by an agent whose configuration turns scripts on.
pub const CAPABILITY: &str = "scripts.run";
/// Script text per message, well below the message limit.
/// The agent keeps every run across restarts, never starts one twice and answers queries.
pub const STATE_CAPABILITY: &str = "scripts.state";
pub const PIECE: usize = 32 * 1024;
pub const MAX_BODY: usize = 64 * 1024;
pub const MAX_PARAMETERS: usize = 32;
/// Names and values of a run together.
pub const MAX_PARAMETER_BYTES: usize = 16 * 1024;
/// Output kept per run, both streams together; the rest is counted but not sent.
pub const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Clone, PartialEq, Message)]
pub struct Prepare {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Challenge {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    /// Empty when the agent cannot take the run now.
    #[prost(bytes = "vec", tag = "2")]
    pub challenge: Vec<u8>,
    /// The account scripts run as, such as `SYSTEM` or `root`.
    #[prost(string, tag = "3")]
    pub identity: String,
}

/// A value may be secret, so it never appears in debug output.
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct Parameter {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub value: String,
}

impl std::fmt::Debug for Parameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parameter")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Deliver {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    /// The encoded signed grant.
    #[prost(bytes = "vec", tag = "2")]
    pub grant: Vec<u8>,
    #[prost(message, repeated, tag = "3")]
    pub parameters: Vec<Parameter>,
    /// Size of the text that follows in `Piece` messages.
    #[prost(uint32, tag = "4")]
    pub size: u32,
}

/// The next part of the text; parts arrive in order.
#[derive(Clone, PartialEq, Message)]
pub struct Piece {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
}

/// The script has started, or why it has not.
#[derive(Clone, PartialEq, Message)]
pub struct Started {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Refusal", tag = "2")]
    pub refusal: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Refusal {
    /// Not refused.
    None = 0,
    /// The grant is not valid for this run, device, connection, text or parameters.
    Grant = 1,
    Expired = 2,
    /// This device has no interpreter for the script's language.
    Interpreter = 3,
    /// The script could not be stored or started.
    Failed = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct Output {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(bool, tag = "2")]
    pub error: bool,
    #[prost(bytes = "vec", tag = "3")]
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Ending {
    Unspecified = 0,
    /// The script ended by itself; `exit_code` says how.
    Exited = 1,
    TimedOut = 2,
    Cancelled = 3,
    /// The agent lost track of the script.
    Lost = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ended {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Ending", tag = "2")]
    pub ending: i32,
    #[prost(int32, optional, tag = "3")]
    pub exit_code: Option<i32>,
    /// Output beyond the limit was dropped.
    #[prost(bool, tag = "4")]
    pub truncated: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Cancel {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

/// Splits a text into messages that fit; the size check belongs to the caller.
pub fn pieces(run: &[u8], body: &str) -> Vec<Piece> {
    body.as_bytes()
        .chunks(PIECE)
        .map(|data| Piece {
            run: run.to_vec(),
            data: data.to_vec(),
        })
        .collect()
}

pub fn parameters_fit(parameters: &[Parameter]) -> bool {
    parameters.len() <= MAX_PARAMETERS
        && parameters
            .iter()
            .map(|parameter| parameter.name.len() + parameter.value.len())
            .sum::<usize>()
            <= MAX_PARAMETER_BYTES
}

/// Server to agent: what became of this run?
#[derive(Clone, PartialEq, Message)]
pub struct Query {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
}

/// Agent to server: the answer to a query, or to the announcement of a run it already knows.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(bytes = "vec", tag = "1")]
    pub run: Vec<u8>,
    #[prost(enumeration = "Phase", tag = "2")]
    pub phase: i32,
    /// With `Ended`.
    #[prost(enumeration = "Ending", tag = "3")]
    pub ending: i32,
    #[prost(int32, optional, tag = "4")]
    pub exit_code: Option<i32>,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
    /// With `Refused`.
    #[prost(enumeration = "Refusal", tag = "6")]
    pub refusal: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Phase {
    /// The agent never started this run.
    Unknown = 0,
    Running = 1,
    Ended = 2,
    /// It started, and its end is not known; it must not be repeated by itself.
    Interrupted = 3,
    /// It was accepted but the script did not start.
    Refused = 4,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, MAX_MESSAGE_BYTES, decode, encode};

    #[test]
    fn every_message_of_a_run_round_trips_within_the_limit() {
        let run = vec![7; 16];
        let largest = Parameter {
            name: "Value".into(),
            value: "x".repeat(MAX_PARAMETER_BYTES - 5),
        };
        assert!(parameters_fit(std::slice::from_ref(&largest)));
        assert!(!parameters_fit(&[largest.clone(), largest.clone()]));
        let body = "ő".repeat(MAX_BODY / 2);
        let pieces = pieces(&run, &body);
        let joined: Vec<u8> = pieces.iter().flat_map(|piece| piece.data.clone()).collect();
        assert_eq!(joined, body.as_bytes());
        let mut messages = vec![
            Body::ScriptPrepare(Prepare { run: run.clone() }),
            Body::ScriptChallenge(Challenge {
                run: run.clone(),
                challenge: vec![9; 16],
                identity: "SYSTEM".into(),
            }),
            Body::ScriptDeliver(Deliver {
                run: run.clone(),
                grant: vec![1; 592],
                parameters: vec![largest],
                size: body.len() as u32,
            }),
            Body::ScriptStarted(Started {
                run: run.clone(),
                refusal: Refusal::Grant as i32,
            }),
            Body::ScriptOutput(Output {
                run: run.clone(),
                error: true,
                data: vec![b'x'; PIECE],
            }),
            Body::ScriptEnded(Ended {
                run: run.clone(),
                ending: Ending::Exited as i32,
                exit_code: Some(-1),
                truncated: true,
            }),
            Body::ScriptCancel(Cancel { run: run.clone() }),
            Body::ScriptQuery(Query { run: run.clone() }),
            Body::ScriptState(State {
                run,
                phase: Phase::Ended as i32,
                ending: Ending::TimedOut as i32,
                exit_code: Some(1),
                truncated: true,
                refusal: Refusal::None as i32,
            }),
        ];
        messages.extend(pieces.into_iter().map(Body::ScriptPiece));
        for message in messages {
            let encoded = encode(message.clone());
            assert!(encoded.len() <= MAX_MESSAGE_BYTES);
            assert_eq!(decode(&encoded).unwrap(), Some(message));
        }
    }

    #[test]
    fn parameter_values_stay_out_of_debug_output() {
        let secret = Parameter {
            name: "ApiKey".into(),
            value: "hunter2".into(),
        };
        let shown = format!(
            "{:?}",
            Deliver {
                parameters: vec![secret],
                ..Deliver::default()
            }
        );
        assert!(shown.contains("ApiKey") && !shown.contains("hunter2"));
    }
}
