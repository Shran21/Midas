//! The server's part of a session with a device's files, processes and services. It reads every
//! message on its way: a request passes only within the operator's rights, and each change, each
//! file and each action is audited with what the device made of it.

use std::collections::HashMap;

use midas_protocol::tools::{
    Action as ServiceAction, Broken, Frames, Message, Problem, Reply, Request, Scope, framed,
    read_reply, read_request, reply_bytes,
};
use serde_json::Value;

use crate::audit::{Action, Outcome};

/// Named values of an audit entry.
type Details = Vec<(&'static str, Value)>;

/// Requests that wait for the device at one time.
const MAX_PENDING: usize = 64;

/// Something worth an audit entry once it has a result.
pub(crate) struct Operation {
    pub action: Action,
    pub outcome: Outcome,
    pub details: Details,
}

pub(crate) struct Passing {
    pub scope: Scope,
    frames: Frames,
    pending: HashMap<u32, (Action, Details)>,
    /// Folders looked into; their names would only fill the audit.
    pub listed: u32,
}

/// What to do with a browser's message.
pub(crate) enum Asked {
    /// Pass it on; `check` asks for the operator's right first.
    Pass { bytes: Vec<u8>, check: bool },
    /// Answer it here.
    Refuse(Vec<u8>),
}

fn action_name(action: ServiceAction) -> &'static str {
    match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
    }
}

impl Passing {
    pub fn new(scope: Scope) -> Self {
        Self {
            scope,
            frames: Frames::default(),
            pending: HashMap::new(),
            listed: 0,
        }
    }

    /// `None` when the browser sent something no panel sends.
    pub fn asked(&mut self, message: &[u8]) -> Option<Asked> {
        let request = match read_request(message)? {
            Message::Data(_) if !self.scope.write => return None,
            Message::Data(_) => {
                return Some(Asked::Pass {
                    bytes: framed(message),
                    check: false,
                });
            }
            Message::Control(request) => request,
        };
        let id = request.id();
        let follow_up = matches!(
            request,
            Request::Ack { .. } | Request::UploadEnd { .. } | Request::Cancel { .. }
        );
        if !request.granted(self.scope) {
            let problem = Problem::NotGranted;
            let reply = Message::Control(Reply::Failed { id, problem });
            return Some(Asked::Refuse(reply_bytes(&reply)));
        }
        if !follow_up {
            if self.pending.len() >= MAX_PENDING || self.pending.contains_key(&id) {
                return None;
            }
            if let Some(noted) = note(&request) {
                self.pending.insert(id, noted);
            }
        }
        Some(Asked::Pass {
            bytes: framed(message),
            check: !follow_up,
        })
    }

    /// Takes the device's bytes; returns whole messages for the browser and what they settle.
    #[allow(clippy::type_complexity)]
    pub fn answered(
        &mut self,
        bytes: &[u8],
    ) -> Result<Vec<(Vec<u8>, bool, Option<Operation>)>, Broken> {
        self.frames.add(bytes);
        let mut messages = Vec::new();
        while let Some(message) = self.frames.take()? {
            let read = read_reply(&message).ok_or(Broken)?;
            let (text, operation) = match read {
                Message::Data(_) => (false, None),
                Message::Control(reply) => (true, self.settle(&reply)),
            };
            messages.push((message, text, operation));
        }
        Ok(messages)
    }

    fn settle(&mut self, reply: &Reply) -> Option<Operation> {
        let (outcome, mut added): (_, Details) = match reply {
            Reply::Listing { last: true, .. } => {
                self.listed = self.listed.saturating_add(1);
                return None;
            }
            Reply::Done { .. } => (Outcome::Success, vec![("result", "done".into())]),
            Reply::Sent { size, sha256, .. } | Reply::Stored { size, sha256, .. } => (
                Outcome::Success,
                vec![
                    ("result", "done".into()),
                    ("size", (*size).into()),
                    ("sha256", sha256.as_str().into()),
                ],
            ),
            Reply::Failed { problem, .. } => (
                match problem {
                    Problem::Denied | Problem::NotGranted | Problem::Protected => Outcome::Denied,
                    _ => Outcome::Failure,
                },
                vec![("result", problem.as_str().into())],
            ),
            _ => return None,
        };
        let (action, mut details) = self.pending.remove(&reply.id())?;
        details.append(&mut added);
        Some(Operation {
            action,
            outcome,
            details,
        })
    }

    /// What was still under way when the session ended; nobody knows how far it got.
    pub fn left(&mut self) -> Vec<Operation> {
        self.pending
            .drain()
            .map(|(_, (action, mut details))| {
                details.push(("result", "interrupted".into()));
                Operation {
                    action,
                    outcome: Outcome::Failure,
                    details,
                }
            })
            .collect()
    }
}

/// How a request appears in the audit; `None` for looking around.
fn note(request: &Request) -> Option<(Action, Details)> {
    let text = |value: &str| Value::from(value);
    Some(match request {
        Request::Download { path, .. } => (Action::FileDownload, vec![("path", text(path))]),
        Request::Upload {
            folder,
            name,
            overwrite,
            ..
        } => (
            Action::FileUpload,
            vec![
                ("folder", text(folder)),
                ("name", text(name)),
                ("overwrite", (*overwrite).into()),
            ],
        ),
        Request::MakeFolder { path, .. } => (
            Action::FileChange,
            vec![("change", text("make_folder")), ("path", text(path))],
        ),
        Request::Rename { path, name, .. } => (
            Action::FileChange,
            vec![
                ("change", text("rename")),
                ("path", text(path)),
                ("name", text(name)),
            ],
        ),
        Request::Remove {
            path, recursive, ..
        } => (
            Action::FileChange,
            vec![
                ("change", text("remove")),
                ("path", text(path)),
                ("recursive", (*recursive).into()),
            ],
        ),
        Request::EndProcess { pid, started, .. } => (
            Action::ProcessEnd,
            vec![("pid", (*pid).into()), ("started", (*started).into())],
        ),
        Request::Service { name, action, .. } => (
            Action::ServiceChange,
            vec![
                ("service", text(name)),
                ("change", text(action_name(*action))),
            ],
        ),
        Request::List { .. }
        | Request::Ack { .. }
        | Request::UploadEnd { .. }
        | Request::Cancel { .. }
        | Request::Processes { .. }
        | Request::Services { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use midas_protocol::tools::request_bytes;

    use super::*;

    fn ask(passing: &mut Passing, request: Request) -> Option<Asked> {
        passing.asked(&request_bytes(&Message::Control(request)))
    }
    fn answer(passing: &mut Passing, reply: Reply) -> Option<Operation> {
        let bytes = framed(&reply_bytes(&Message::Control(reply)));
        passing.answered(&bytes).unwrap().remove(0).2
    }

    #[test]
    fn a_change_is_settled_by_its_answer_and_by_nothing_else() {
        let mut passing = Passing::new(Scope::parse("rw").unwrap());
        let remove = |id| Request::Remove {
            id,
            path: "/srv/a".into(),
            recursive: false,
        };
        assert!(matches!(
            ask(&mut passing, remove(1)),
            Some(Asked::Pass { check: true, .. })
        ));
        assert!(ask(&mut passing, remove(1)).is_none(), "one id at a time");
        assert!(answer(&mut passing, Reply::Done { id: 2 }).is_none());
        let settled = answer(
            &mut passing,
            Reply::Failed {
                id: 1,
                problem: Problem::Denied,
            },
        )
        .unwrap();
        assert!(matches!(settled.outcome, Outcome::Denied));
        assert!(settled.details.contains(&("path", "/srv/a".into())));
        assert!(settled.details.contains(&("result", "denied".into())));
        assert!(ask(&mut passing, remove(3)).is_some());
        let left = passing.left();
        assert_eq!(left.len(), 1);
        assert!(left[0].details.contains(&("result", "interrupted".into())));
    }

    #[test]
    fn what_the_operator_may_not_do_never_reaches_the_device() {
        let mut passing = Passing::new(Scope::parse("r").unwrap());
        let refused = ask(&mut passing, Request::Processes { id: 1 });
        assert!(matches!(refused, Some(Asked::Refuse(_))));
        assert!(passing.left().is_empty());
        assert!(passing.asked(b"{\"type\":\"format\"}").is_none());
        let mut data = vec![1];
        data.extend_from_slice(&[0; 12]);
        data.push(1);
        assert!(passing.asked(&data).is_none());
    }
}
