//! Remote-support requests started from the admin panel: attended ones, which the signed-in user
//! answers, and unattended ones on a vacant server session. Each runs in its own task, which owns
//! the grant session; the panel only reads the status and may cancel it.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use midas_protocol::remote as wire;
use serde::Serialize;
use tokio::sync::watch;
use uuid::Uuid;

use crate::{
    audit::{Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{
        AccessError, Permission, RemoteMode, Target, Transfer,
        attended::{Asked, AttendedRequest, CONSENT_TIMEOUT, Scope, refusal},
        unattended::UnattendedRequest,
    },
    enrollment::Enrollment,
    remote_grants::{Attended, Decision, FromAgent, Session},
};

type Result<T> = std::result::Result<T, AccessError>;
/// Transfers one session records in the audit.
const TRANSFER_AUDIT_LIMIT: usize = 1000;
/// Chat messages a session keeps; older ones fall off.
const CHAT_KEPT: usize = 200;
/// Chat messages each side may send per second.
const CHAT_RATE: usize = 5;

async fn next_inbound(
    inbound: &mut Option<tokio::sync::mpsc::Receiver<FromAgent>>,
) -> Option<FromAgent> {
    match inbound {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    Operator,
    /// The user signed in to the target session.
    User,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChatMessage {
    pub seq: u64,
    pub from: Speaker,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
}

/// One session's chat, while it runs; it closes and empties when the session ends.
#[derive(Default)]
struct Conversation {
    open: bool,
    messages: std::collections::VecDeque<ChatMessage>,
    next: u64,
    counts: [u64; 2],
    recent: [std::collections::VecDeque<Instant>; 2],
}

impl Conversation {
    fn push(&mut self, from: Speaker, text: String) -> Option<ChatMessage> {
        let side = from as usize;
        let now = Instant::now();
        let recent = &mut self.recent[side];
        while recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(1))
        {
            recent.pop_front();
        }
        if !self.open || recent.len() >= CHAT_RATE {
            return None;
        }
        recent.push_back(now);
        self.next += 1;
        self.counts[side] += 1;
        let message = ChatMessage {
            seq: self.next,
            from,
            text,
            at: unix_now(),
        };
        if self.messages.len() == CHAT_KEPT {
            self.messages.pop_front();
        }
        self.messages.push_back(message.clone());
        Some(message)
    }

    fn close(&mut self) -> [u64; 2] {
        self.open = false;
        self.messages.clear();
        self.counts
    }
}
/// Unfinished requests one operator may have at a time.
const OPERATOR_LIMIT: usize = 4;
/// Finished requests stay readable this long, so the panel sees the final state.
const RETAIN: Duration = Duration::from_secs(300);
/// How often an active attended session is renewed; well inside the 30-second grant lifetime.
const RENEW_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// The local window is open until `answer_by` (Unix seconds).
    Waiting {
        answer_by: i64,
    },
    /// The grant is acknowledged until `until` (Unix seconds).
    Active {
        until: i64,
    },
    Declined,
    Expired,
    /// Nobody could be asked: no signed-in user, no consent component or a session in progress.
    Unavailable,
    Cancelled,
    /// The session ended; `reason` says how when it was not the operator: the local user
    /// (`local`), a changed session (`desktop`), no renewal (`expired`, `offline`), lost
    /// authorization (`revoked`) or stopped workers (`stopped`).
    Ended {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<&'static str>,
    },
    Failed {
        reason: &'static str,
    },
}

impl Status {
    fn finished(self) -> bool {
        !matches!(self, Self::Waiting { .. } | Self::Active { .. })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RequestView {
    pub id: Uuid,
    pub mode: RemoteMode,
    pub uac: bool,
    pub transfer: Transfer,
    /// Started on a vacant server session under its policy, without a local answer.
    pub unattended: bool,
    pub os_session_id: String,
    /// The requester's name as the consent window shows it.
    pub requester: String,
    #[serde(flatten)]
    pub status: Status,
}

struct Tracked {
    tenant: Uuid,
    device: Uuid,
    operator: Uuid,
    scope: Scope,
    os_session_id: String,
    requester: String,
    status: watch::Receiver<Status>,
    cancel: watch::Sender<bool>,
    created: Instant,
    /// The granted session while it is active, for its single media setup.
    session: Option<Weak<Session>>,
    offered: bool,
    chat: Conversation,
}

impl Tracked {
    fn view(&self, id: Uuid) -> RequestView {
        RequestView {
            id,
            mode: self.scope.mode,
            uac: self.scope.uac,
            transfer: self.scope.transfer,
            unattended: self.scope.unattended,
            os_session_id: self.os_session_id.clone(),
            requester: self.requester.clone(),
            status: *self.status.borrow(),
        }
    }
}

/// How a followed session started, which decides how it renews and how its end is recorded.
enum Start<'a> {
    Attended(&'a Asked<'a>),
    Unattended {
        sessions: &'a Sessions,
        token: &'a SessionToken,
        request: &'a UnattendedRequest,
    },
}

#[derive(Clone, Default)]
pub(crate) struct Requests(Arc<Mutex<HashMap<Uuid, Tracked>>>);

impl Requests {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Tracked>> {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|_, entry| {
            !entry.status.borrow().finished() || entry.created.elapsed() < RETAIN
        });
        entries
    }

    /// Ends every request and session of the chosen customers; how many there were.
    pub(crate) fn end_all(&self, chosen: impl Fn(Uuid) -> bool) -> usize {
        self.entries()
            .values()
            .filter(|entry| chosen(entry.tenant) && !entry.status.borrow().finished())
            .inspect(|entry| {
                entry.cancel.send_replace(true);
            })
            .count()
    }

    fn unfinished(&self, operator: Uuid) -> usize {
        self.entries()
            .values()
            .filter(|entry| entry.operator == operator && !entry.status.borrow().finished())
            .count()
    }

    fn find(&self, id: Uuid, tenant: Uuid, device: Uuid, operator: Uuid) -> Option<RequestView> {
        self.entries()
            .get(&id)
            .filter(|e| e.tenant == tenant && e.device == device && e.operator == operator)
            .map(|entry| entry.view(id))
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

impl Enrollment {
    /// Starts an attended request; the device's single remote-support slot is reserved before
    /// this returns, so a busy or offline device is refused at once.
    pub async fn request_attended<S>(
        self: &Arc<Self>,
        sessions: Arc<S>,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        request: AttendedRequest,
    ) -> Result<RequestView>
    where
        S: AsRef<Sessions> + Send + Sync + 'static,
    {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let id = Uuid::new_v4();
        let requester = self
            .authorizer
            .prepare_attended_request((*sessions).as_ref(), token, target, &request, id)
            .await?;
        let operator = requester.identity.operator_id;
        let refuse = async |error: AccessError| {
            self.authorizer
                .record_attended(
                    &requester.identity,
                    target,
                    &request,
                    id,
                    (Action::RemoteRequest, Outcome::Denied, refusal(&error)),
                )
                .await?;
            Err(error)
        };
        if let Err(error) = self.halt.check(tenant) {
            return refuse(error).await;
        }
        if self.remote_requests.unfinished(operator) >= OPERATOR_LIMIT {
            return refuse(AccessError::Conflict).await;
        }
        if request.transfer.recording && !self.may_record(tenant, device).await? {
            return refuse(AccessError::InvalidInput).await;
        }
        let reserved = match self.reserve(target, &request.session) {
            Ok(reserved) => reserved,
            Err(error) => return refuse(error).await,
        };
        self.authorizer
            .record_attended(
                &requester.identity,
                target,
                &request,
                id,
                (Action::RemoteRequest, Outcome::Success, "requested"),
            )
            .await?;
        let (status, watched) = watch::channel(Status::Waiting {
            answer_by: unix_now() + CONSENT_TIMEOUT.as_secs() as i64,
        });
        let (cancel, mut stop) = watch::channel(false);
        let tracked = Tracked {
            tenant,
            device,
            operator,
            scope: request.scope(),
            os_session_id: request.session.os_session_id.clone(),
            requester: requester.operator_name.clone(),
            status: watched,
            cancel,
            created: Instant::now(),
            session: None,
            offered: false,
            chat: Conversation::default(),
        };
        let view = tracked.view(id);
        self.remote_requests.entries().insert(id, tracked);
        let enrollment = self.clone();
        let token = token.clone();
        tokio::spawn(async move {
            let sessions = (*sessions).as_ref();
            let started = Instant::now();
            let asked = Asked {
                sessions,
                token: &token,
                target,
                request: &request,
                id,
            };
            let outcome = tokio::select! {
                biased;
                () = cancelled(&mut stop) => None,
                result = enrollment.deliver_attended(&asked, &requester, reserved) => Some(result),
            };
            let session = match outcome {
                None => {
                    let _ = enrollment
                        .authorizer
                        .record_attended(
                            &requester.identity,
                            target,
                            &request,
                            id,
                            (Action::RemoteConsent, Outcome::Denied, "cancelled"),
                        )
                        .await;
                    status.send_replace(Status::Cancelled);
                    return;
                }
                Some(Ok(Attended::Granted(session))) => session,
                Some(Ok(Attended::Answered(answer))) => {
                    status.send_replace(match answer {
                        wire::Consent::Declined => Status::Declined,
                        wire::Consent::Expired => Status::Expired,
                        wire::Consent::Cancelled => Status::Cancelled,
                        _ => Status::Unavailable,
                    });
                    return;
                }
                // No answer reached the server before the window closed.
                Some(Err(AccessError::Offline)) if started.elapsed() >= CONSENT_TIMEOUT => {
                    status.send_replace(Status::Expired);
                    return;
                }
                Some(Err(error)) => {
                    status.send_replace(Status::Failed {
                        reason: refusal(&error),
                    });
                    return;
                }
            };
            enrollment
                .follow(
                    &Start::Attended(&asked),
                    &requester.identity,
                    target,
                    session,
                    &status,
                    &mut stop,
                )
                .await;
        });
        Ok(view)
    }

    /// Starts an unattended session on a vacant server session. It answers once the agent has
    /// applied the grant; `None` means that somebody is signed in and has to be asked instead.
    pub async fn request_unattended<S>(
        self: &Arc<Self>,
        sessions: Arc<S>,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        request: UnattendedRequest,
    ) -> Result<Option<RequestView>>
    where
        S: AsRef<Sessions> + Send + Sync + 'static,
    {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let identity = (*sessions).as_ref().validate(token, false).await?;
        if self.remote_requests.unfinished(identity.operator_id) >= OPERATOR_LIMIT {
            let error = AccessError::Conflict;
            self.authorizer
                .record_unattended_refusal(&identity, target, &request, &error)
                .await?;
            return Err(error);
        }
        let Decision::Granted(session) = self
            .authorize_remote((*sessions).as_ref(), token, tenant, device, &request)
            .await?
        else {
            return Ok(None);
        };
        let requester = self
            .authorizer
            .operator_name(tenant, identity.operator_id)
            .await?;
        let id = session.id();
        let (status, watched) = watch::channel(Status::Active {
            until: unix_now() + session.remaining().as_secs() as i64,
        });
        let (cancel, mut stop) = watch::channel(false);
        let tracked = Tracked {
            tenant,
            device,
            operator: identity.operator_id,
            scope: request.scope(),
            os_session_id: request.session.os_session_id.clone(),
            requester,
            status: watched,
            cancel,
            created: Instant::now(),
            session: None,
            offered: false,
            chat: Conversation::default(),
        };
        let view = tracked.view(id);
        self.remote_requests.entries().insert(id, tracked);
        let enrollment = self.clone();
        let token = token.clone();
        tokio::spawn(async move {
            let start = Start::Unattended {
                sessions: (*sessions).as_ref(),
                token: &token,
                request: &request,
            };
            enrollment
                .follow(&start, &identity, target, session, &status, &mut stop)
                .await;
        });
        Ok(Some(view))
    }

    async fn renew_started(
        &self,
        start: &Start<'_>,
        target: Target,
        session: &Session,
    ) -> Result<()> {
        match start {
            Start::Attended(asked) => self.renew_attended(asked, session).await,
            Start::Unattended {
                sessions,
                token,
                request,
            } => {
                self.renew_unattended(sessions, token, target, request, session)
                    .await
            }
        }
    }

    /// Owns a granted session until it ends: renews it, passes on what the agent reports, and
    /// records the end.
    async fn follow(
        &self,
        start: &Start<'_>,
        identity: &SessionInfo,
        target: Target,
        session: Session,
        status: &watch::Sender<Status>,
        stop: &mut watch::Receiver<bool>,
    ) {
        let id = session.id();
        let session = Arc::new(session);
        if let Some(entry) = self.remote_requests.entries().get_mut(&id) {
            entry.session = Some(Arc::downgrade(&session));
            // Without a signed-in user there is nobody to chat with.
            entry.chat.open = matches!(start, Start::Attended(_));
        }
        if let (Start::Attended(asked), Some(device)) = (start, target.device)
            && asked.request.transfer.recording
            && let Err(error) = self
                .expect_recording((target.tenant, device, identity.operator_id), id)
                .await
        {
            tracing::error!(?error, "the recording of a session cannot be kept");
        }
        status.send_replace(Status::Active {
            until: unix_now() + session.remaining().as_secs() as i64,
        });
        // Each renewal checks the operator's authorization again; without one the agent ends
        // the session within a grant lifetime.
        let mut renew =
            tokio::time::interval_at(tokio::time::Instant::now() + RENEW_EVERY, RENEW_EVERY);
        let mut reason = None;
        let mut inbound = session.take_inbound();
        let mut recorded = 0;
        while session.is_active() {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
                Some(message) = next_inbound(&mut inbound) => match message {
                    // A session cannot flood the audit: beyond the limit reports are counted.
                    FromAgent::Transfer(report) => {
                        recorded += 1;
                        if recorded <= TRANSFER_AUDIT_LIMIT {
                            let _ = self
                                .authorizer
                                .record_transfer(identity, target, id, &report)
                                .await;
                        }
                    }
                    FromAgent::Chat(text) => {
                        if let Some(entry) = self.remote_requests.entries().get_mut(&id) {
                            entry.chat.push(Speaker::User, text);
                        }
                    }
                },
                () = cancelled(stop) => {
                    reason = Some("operator");
                    session.revoke();
                }
                _ = renew.tick() => match self.renew_started(start, target, &session).await {
                    Ok(()) => {
                        status.send_replace(Status::Active {
                            until: unix_now() + session.remaining().as_secs() as i64,
                        });
                    }
                    Err(error) => {
                        reason = Some(match error {
                            AccessError::Offline
                            | AccessError::Unavailable
                            | AccessError::Conflict => "offline",
                            _ => "revoked",
                        });
                        session.revoke();
                    }
                },
            }
        }
        let reason = reason.or_else(|| {
            session.ended_by_agent().map(|ended| match ended {
                wire::EndReason::Local => "local",
                wire::EndReason::Desktop => "desktop",
                wire::EndReason::Expired => "expired",
                _ => "stopped",
            })
        });
        drop(session);
        // The chat ends with the session; the audit learns only how much was said.
        let counts = self
            .remote_requests
            .entries()
            .get_mut(&id)
            .map(|entry| entry.chat.close())
            .unwrap_or_default();
        if counts != [0, 0] {
            let _ = self
                .authorizer
                .record_chat(identity, target, id, counts)
                .await;
        }
        let label = reason.unwrap_or("expired");
        let outcome = if matches!(label, "operator" | "local") {
            Outcome::Success
        } else {
            Outcome::Failure
        };
        let _ = match start {
            Start::Attended(asked) => {
                self.authorizer
                    .record_attended(
                        identity,
                        target,
                        asked.request,
                        id,
                        (Action::RemoteSessionEnd, outcome, label),
                    )
                    .await
            }
            Start::Unattended { request, .. } => {
                self.authorizer
                    .record_unattended_end(identity, target, request, id, (outcome, label))
                    .await
            }
        };
        status.send_replace(Status::Ended {
            reason: reason.filter(|reason| *reason != "operator"),
        });
    }

    /// Sends the operator's chat message to the signed-in user of the active request. Checked
    /// like the picture: the requester only, with every permission of the session's mode.
    pub async fn remote_chat_send(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
        text: String,
    ) -> Result<Option<ChatMessage>> {
        if !wire::chat_valid(&text) {
            return Err(AccessError::InvalidInput);
        }
        let target = Target {
            tenant,
            device: Some(device),
        };
        let decision = self
            .authorizer
            .authorize(sessions, token, target, Permission::RemoteControl)
            .await?;
        let Some(scope) = self
            .remote_requests
            .entries()
            .get(&id)
            .filter(|e| {
                e.tenant == tenant && e.device == device && e.operator == decision.operator_id
            })
            .map(|e| e.scope)
        else {
            return Ok(None);
        };
        self.authorizer
            .authorize_session_operation(sessions, token, target, scope)
            .await?;
        let mut entries = self.remote_requests.entries();
        let Some(entry) = entries.get_mut(&id) else {
            return Ok(None);
        };
        let session = entry
            .session
            .as_ref()
            .and_then(Weak::upgrade)
            .filter(|session| session.is_active() && entry.chat.open)
            .ok_or(AccessError::Offline)?;
        let message = entry
            .chat
            .push(Speaker::Operator, text.clone())
            .ok_or(AccessError::Conflict)?;
        if let Err(error) = session.chat(text) {
            entry.chat.messages.pop_back();
            entry.chat.counts[Speaker::Operator as usize] -= 1;
            return Err(error);
        }
        Ok(Some(message))
    }

    /// The chat of an active request after `after`, for the requester only.
    pub async fn remote_chat_read(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
        after: u64,
    ) -> Result<Option<Vec<ChatMessage>>> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let decision = self
            .authorizer
            .authorize(sessions, token, target, Permission::RemoteControl)
            .await?;
        Ok(self
            .remote_requests
            .entries()
            .get(&id)
            .filter(|e| {
                e.tenant == tenant && e.device == device && e.operator == decision.operator_id
            })
            .map(|e| {
                e.chat
                    .messages
                    .iter()
                    .filter(|message| message.seq > after)
                    .cloned()
                    .collect()
            }))
    }

    /// The relays the browser may use for an active request, with short-lived credentials; an
    /// empty list without a configured relay. Checked like the picture: the whole mode's
    /// permissions, for the requester only.
    pub async fn remote_ice(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
    ) -> Result<Option<Vec<crate::turn::IceServer>>> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let decision = self
            .authorizer
            .authorize(sessions, token, target, Permission::RemoteControl)
            .await?;
        let Some((scope, active)) = self
            .remote_requests
            .entries()
            .get(&id)
            .filter(|e| {
                e.tenant == tenant && e.device == device && e.operator == decision.operator_id
            })
            .map(|e| {
                let active = e
                    .session
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_some_and(|session| session.is_active());
                (e.scope, active)
            })
        else {
            return Ok(None);
        };
        self.authorizer
            .authorize_session_operation(sessions, token, target, scope)
            .await?;
        if !active {
            return Err(AccessError::Offline);
        }
        Ok(Some(
            self.turn
                .get()
                .map(|relay| relay.credentials(id, unix_now()))
                .into_iter()
                .collect(),
        ))
    }

    /// The status of the caller's own request; other operators' requests are not visible.
    pub async fn remote_request(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
    ) -> Result<Option<RequestView>> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let decision = self
            .authorizer
            .authorize(sessions, token, target, Permission::RemoteView)
            .await?;
        Ok(self
            .remote_requests
            .find(id, tenant, device, decision.operator_id))
    }

    /// Passes the browser's WebRTC offer to the agent for the caller's own active request, once.
    pub async fn remote_media(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
        sdp: String,
    ) -> Result<Option<String>> {
        let target = Target {
            tenant,
            device: Some(device),
        };
        let decision = self
            .authorizer
            .authorize(sessions, token, target, Permission::RemoteControl)
            .await?;
        let own = |e: &Tracked| {
            e.tenant == tenant && e.device == device && e.operator == decision.operator_id
        };
        let Some(scope) = self
            .remote_requests
            .entries()
            .get(&id)
            .filter(|e| own(e))
            .map(|e| e.scope)
        else {
            return Ok(None);
        };
        // The picture starts control: the session's whole mode must still be granted.
        self.authorizer
            .authorize_session_operation(sessions, token, target, scope)
            .await?;
        let session = {
            let mut entries = self.remote_requests.entries();
            let Some(entry) = entries.get_mut(&id).filter(|e| own(e)) else {
                return Ok(None);
            };
            if entry.offered {
                return Err(AccessError::Conflict);
            }
            let session = entry
                .session
                .as_ref()
                .and_then(Weak::upgrade)
                .ok_or(AccessError::Offline)?;
            entry.offered = true;
            session
        };
        let relays = self
            .turn
            .get()
            .map(|relay| {
                let server = relay.credentials(id, unix_now());
                wire::Relay {
                    urls: server.urls,
                    username: server.username,
                    credential: server.credential,
                }
            })
            .into_iter()
            .collect();
        let answer = session.media(sdp, relays).await;
        drop(session);
        let identity = sessions.validate(token, false).await?;
        let mut event = Event::new(
            Action::RemoteMedia,
            if answer.is_ok() {
                Outcome::Success
            } else {
                Outcome::Failure
            },
            Actor::session(&identity),
        )
        .detail("request_id", id.to_string())
        .detail(
            "result",
            if answer.is_ok() {
                "answered"
            } else {
                "refused"
            },
        );
        event.tenant = Some(tenant);
        event.device = Some(device);
        self.authorizer.record_decision(&event).await?;
        answer.map(Some)
    }

    /// Cancels a waiting request or ends an active one; the request task records the outcome.
    pub async fn cancel_remote_request(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        id: Uuid,
    ) -> Result<bool> {
        let operator = sessions.validate(token, false).await?.operator_id;
        let entries = self.remote_requests.entries();
        let Some(entry) = entries
            .get(&id)
            .filter(|e| e.tenant == tenant && e.device == device && e.operator == operator)
        else {
            return Ok(false);
        };
        if entry.status.borrow().finished() {
            return Ok(false);
        }
        entry.cancel.send_replace(true);
        Ok(true)
    }
}
