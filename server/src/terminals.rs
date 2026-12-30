//! Interactive terminals between an operator's browser and a device. The operator picks a shell
//! and an account from what the agent offers; the server checks the right and the fresh passkey,
//! signs the grant and then passes bytes on, asking again every few seconds whether the operator
//! may still do so. It records who opened what and how it ended, never what was typed or printed.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use midas_protocol::{
    Body,
    terminal::{Close, Data, Ending, Open, PIECE, Refusal, Resize, Size, Taken, WINDOW},
};
use midas_remote_auth::{
    Connection,
    script::Language,
    terminal::{Claims, MAX_LIFETIME_SECONDS, MAX_OPEN_SECONDS, RunAs},
};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use crate::{
    audit::{self, Action, Actor, Event, Outcome},
    auth::sessions::{SessionInfo, SessionToken, Sessions},
    authorization::{AccessError, Permission, Target},
    database::driver as sqlx,
    enrollment::{AgentIdentity, Enrollment},
    script_runs::{Order, Reserved, asked},
};

type Result<T> = std::result::Result<T, AccessError>;

/// How long the agent may take to answer.
const ANSWER: Duration = Duration::from_secs(15);
/// How long the operator may think about what to open.
const CHOOSE: Duration = Duration::from_secs(120);
const RECHECK: Duration = Duration::from_secs(5);
const SEND: Duration = Duration::from_secs(30);
const LISTED: i64 = 20;

/// What the browser sends besides typed bytes.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Open {
        shell: String,
        run_as: String,
        columns: u32,
        rows: u32,
    },
    Resize {
        columns: u32,
        rows: u32,
    },
    /// The browser has shown this many bytes more.
    Taken {
        bytes: u32,
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Notice<'a> {
    Choices {
        choices: Vec<Offered>,
    },
    Opened,
    Ended {
        reason: &'a str,
        exit_code: Option<i32>,
    },
}

#[derive(Clone, Serialize)]
struct Offered {
    shell: &'static str,
    run_as: &'static str,
    identity: String,
    #[serde(skip)]
    parsed: (Language, RunAs),
}

#[derive(Debug, Serialize)]
pub struct TerminalView {
    pub id: Uuid,
    pub operator: Option<String>,
    pub shell: String,
    pub run_as: String,
    pub identity: String,
    /// `None` while it is open.
    pub ending: Option<String>,
    pub exit_code: Option<i32>,
    pub opened_at: i64,
    pub ended_at: Option<i64>,
}
crate::database::postgres_row!(TerminalView {
    id,
    operator,
    shell,
    run_as,
    identity,
    ending,
    exit_code,
    opened_at,
    ended_at
});

/// Who asked, and for which device.
pub struct Request {
    pub identity: SessionInfo,
    pub token: SessionToken,
    pub tenant: Uuid,
    pub device: Uuid,
}

impl Request {
    fn target(&self) -> Target {
        Target {
            tenant: self.tenant,
            device: Some(self.device),
        }
    }

    fn event(&self, action: Action, outcome: Outcome, terminal: Uuid, result: &str) -> Event {
        let mut event = Event::new(action, outcome, Actor::session(&self.identity))
            .detail("terminal_id", terminal.to_string())
            .detail("result", result);
        event.tenant = Some(self.tenant);
        event.device = Some(self.device);
        event
    }
}

/// How a terminal ended, as the operator and the record see it.
struct End {
    reason: &'static str,
    code: Option<i32>,
}

impl End {
    const fn new(reason: &'static str) -> Self {
        Self { reason, code: None }
    }
}

struct Opened {
    id: Uuid,
    choice: Offered,
    typed: u64,
    printed: u64,
}

fn label(error: AccessError) -> &'static str {
    match error {
        AccessError::FreshPasskeyRequired => "fresh_passkey_required",
        AccessError::Conflict => "busy",
        AccessError::Offline => "offline",
        AccessError::InvalidInput => "invalid_request",
        AccessError::Unavailable => "unavailable",
        _ => "denied",
    }
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND, socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn notify(socket: &mut WebSocket, notice: &Notice<'_>) -> bool {
    match serde_json::to_string(notice) {
        Ok(text) => send(socket, Message::Text(text.into())).await,
        Err(_) => false,
    }
}

async fn tell(reserved: &Reserved, body: Body) -> bool {
    reserved
        .orders
        .send(Order::Send(Box::new(body)))
        .await
        .is_ok()
}

impl Enrollment {
    /// Whether the operator may see that a terminal can be opened here; opening asks for more.
    pub(crate) async fn terminal_allowed(&self, request: &Request) -> Result<()> {
        self.authorizer
            .authorize_view(
                &request.identity,
                request.target(),
                Permission::TerminalExecute,
            )
            .await?;
        Ok(())
    }

    /// Carries one terminal from the choice to its end; returns when the browser's socket is done.
    pub(crate) async fn terminal(
        self: Arc<Self>,
        mut socket: WebSocket,
        sessions: &Sessions,
        request: Request,
        revoked: broadcast::Receiver<Uuid>,
    ) {
        let id = Uuid::new_v4();
        let mut opened = None;
        let agent = AgentIdentity {
            tenant: request.tenant,
            device: request.device,
        };
        let end = match self.script_agents.reserve_terminal(agent) {
            Ok(reserved) => {
                let end = self
                    .carry(
                        &mut socket,
                        sessions,
                        &request,
                        id,
                        &reserved,
                        revoked,
                        &mut opened,
                    )
                    .await;
                // Repeated for a shell that has ended, it does nothing.
                let close = Close {
                    terminal: id.as_bytes().to_vec(),
                };
                tell(&reserved, Body::TerminalClose(close)).await;
                end
            }
            Err(error) => End::new(label(error)),
        };
        self.terminal_live.remove(id);
        if let Some(opened) = &opened
            && let Err(error) = self.record_terminal_end(&request, opened, &end).await
        {
            tracing::error!(terminal = %id, ?error, "terminal end not stored");
        }
        notify(
            &mut socket,
            &Notice::Ended {
                reason: end.reason,
                exit_code: end.code,
            },
        )
        .await;
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            socket.send(Message::Close(Some(CloseFrame {
                code: close_code::NORMAL,
                reason: "".into(),
            }))),
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn carry(
        &self,
        socket: &mut WebSocket,
        sessions: &Sessions,
        request: &Request,
        id: Uuid,
        reserved: &Reserved,
        mut revoked: broadcast::Receiver<Uuid>,
        opened: &mut Option<Opened>,
    ) -> End {
        let name = id.as_bytes().to_vec();
        let (_, choices, mut messages) = match offered(reserved, id).await {
            Ok(offered) => offered,
            Err(end) => return end,
        };
        if choices.is_empty() {
            return End::new("nothing_to_open");
        }
        let notice = Notice::Choices {
            choices: choices.clone(),
        };
        if !notify(socket, &notice).await {
            return End::new("closed");
        }
        let until = Instant::now() + CHOOSE;
        let (choice, size) = loop {
            let message = tokio::time::timeout_at(until.into(), socket.recv()).await;
            match message {
                Ok(Some(Ok(Message::Text(text)))) => match serde_json::from_str(&text) {
                    Ok(Command::Open {
                        shell,
                        run_as,
                        columns,
                        rows,
                    }) => {
                        let choice = choices
                            .iter()
                            .find(|choice| choice.shell == shell && choice.run_as == run_as);
                        match (choice, Size::new(columns, rows)) {
                            (Some(choice), Some(size)) => break (choice.clone(), size),
                            _ => return End::new("invalid_request"),
                        }
                    }
                    _ => return End::new("invalid_request"),
                },
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
                Err(_) => return End::new("idle"),
                _ => return End::new("closed"),
            }
        };
        // The first challenge may be old by now, and somebody else may have signed in.
        drop(messages);
        let (challenge, now_offered, fresh) = match offered(reserved, id).await {
            Ok(offered) => offered,
            Err(end) => return end,
        };
        messages = fresh;
        if !now_offered
            .iter()
            .any(|offer| offer.parsed == choice.parsed && offer.identity == choice.identity)
        {
            return End::new("changed");
        }
        let grant = match self
            .grant_terminal(request, reserved, id, challenge, &choice)
            .await
        {
            Ok(grant) => grant,
            Err(error) => {
                let event = request
                    .event(Action::TerminalOpen, Outcome::Denied, id, label(error))
                    .detail("shell", choice.shell)
                    .detail("run_as", choice.run_as);
                if let Err(error) = self.authorizer.record_decision(&event).await {
                    tracing::error!(?error, "terminal refusal not audited");
                }
                return End::new(label(error));
            }
        };
        let mut cancelled = self.terminal_live.add(id);
        *opened = Some(Opened {
            id,
            choice,
            typed: 0,
            printed: 0,
        });
        let Some(counted) = opened.as_mut() else {
            return End::new("unavailable");
        };
        let open = Body::TerminalOpen(Open {
            terminal: name.clone(),
            grant,
            columns: size.columns.into(),
            rows: size.rows.into(),
        });
        if !tell(reserved, open).await {
            return End::new("connection");
        }
        match tokio::time::timeout(ANSWER, messages.recv()).await {
            Ok(Some(Body::TerminalOpened(answer))) => match answer.refusal() {
                Refusal::None => {}
                Refusal::Grant => return End::new("grant"),
                Refusal::Expired => return End::new("expired"),
                Refusal::Unavailable => return End::new("changed"),
                Refusal::Failed => return End::new("failed"),
            },
            Ok(None) => return End::new("connection"),
            _ => return End::new("no_answer"),
        }
        if !notify(socket, &Notice::Opened).await {
            return End::new("closed");
        }
        let mut recheck = tokio::time::interval(RECHECK);
        recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let message = tokio::select! {
                biased;
                event = revoked.recv() => match event {
                    Ok(other) if other != request.identity.id => continue,
                    _ => return End::new("signed_out"),
                },
                () = asked(&mut cancelled) => return End::new("stopped"),
                _ = recheck.tick() => {
                    // Typing counts as activity; an open terminal alone does not.
                    if sessions.validate(&request.token, false).await.is_err() {
                        return End::new("signed_out");
                    }
                    if self.terminal_allowed(request).await.is_err() {
                        return End::new("denied");
                    }
                    continue;
                }
                message = socket.recv() => message,
                message = messages.recv() => {
                    match message {
                        Some(Body::TerminalOutput(output)) => {
                            counted.printed += output.data.len() as u64;
                            if !send(socket, Message::Binary(output.data.into())).await {
                                return End::new("closed");
                            }
                        }
                        Some(Body::TerminalEnded(ended)) => {
                            return End {
                                reason: match ended.ending() {
                                    Ending::Exited => "exited",
                                    Ending::Idle => "idle",
                                    Ending::TimedOut => "timed_out",
                                    Ending::Closed => "closed",
                                    Ending::Failed | Ending::Unspecified => "failed",
                                },
                                code: ended.exit_code,
                            };
                        }
                        Some(_) => {}
                        None => return End::new("connection"),
                    }
                    continue;
                }
            };
            let passed = match message {
                Some(Ok(Message::Binary(data))) => {
                    if sessions.validate(&request.token, true).await.is_err() {
                        return End::new("signed_out");
                    }
                    counted.typed += data.len() as u64;
                    let mut passed = true;
                    for piece in data.chunks(PIECE) {
                        let input = Data {
                            terminal: name.clone(),
                            data: piece.to_vec(),
                        };
                        passed &= tell(reserved, Body::TerminalInput(input)).await;
                    }
                    passed
                }
                Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                    Ok(Command::Resize { columns, rows }) if Size::new(columns, rows).is_some() => {
                        let resize = Resize {
                            terminal: name.clone(),
                            columns,
                            rows,
                        };
                        tell(reserved, Body::TerminalResize(resize)).await
                    }
                    Ok(Command::Taken { bytes }) if bytes as usize <= 2 * WINDOW => {
                        let taken = Taken {
                            terminal: name.clone(),
                            bytes,
                        };
                        tell(reserved, Body::TerminalTaken(taken)).await
                    }
                    _ => return End::new("invalid_request"),
                },
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => true,
                _ => return End::new("closed"),
            };
            if !passed {
                return End::new("connection");
            }
        }
    }

    /// Signs the terminal for the agent's challenge. No grant leaves the server without its row
    /// and audit entry.
    async fn grant_terminal(
        &self,
        request: &Request,
        reserved: &Reserved,
        id: Uuid,
        challenge: Uuid,
        choice: &Offered,
    ) -> Result<Vec<u8>> {
        self.authorizer
            .authorize_identity(
                &request.identity,
                request.target(),
                Permission::TerminalExecute,
            )
            .await?;
        let mut tx = self.tenant_tx(request.tenant).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let (shell, run_as) = choice.parsed;
        let claims = Claims {
            id: Uuid::new_v4(),
            challenge,
            terminal: id,
            operator: request.identity.operator_id,
            connection: Connection {
                tenant: request.tenant,
                device: request.device,
                id: reserved.connection,
            },
            shell,
            run_as,
            identity: choice.identity.clone(),
            open_seconds: MAX_OPEN_SECONDS,
            issued_at: now,
            expires_at: now + MAX_LIFETIME_SECONDS,
        };
        let grant = reserved.authority.sign_terminal(&claims)?;
        sqlx::query("INSERT INTO midas.terminals (tenant_id, id, device_id, operator_id, shell, run_as, identity) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(request.tenant).bind(id).bind(request.device).bind(request.identity.operator_id)
            .bind(choice.shell).bind(choice.run_as).bind(&choice.identity)
            .execute(&mut *tx).await?;
        let event = request
            .event(Action::TerminalOpen, Outcome::Success, id, "issued")
            .detail("grant_id", claims.id.to_string())
            .detail("shell", choice.shell)
            .detail("run_as", choice.run_as)
            .detail("identity", choice.identity.as_str());
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(grant.encode_to_vec())
    }

    async fn record_terminal_end(
        &self,
        request: &Request,
        opened: &Opened,
        end: &End,
    ) -> Result<()> {
        let mut tx = self.tenant_tx(request.tenant).await?;
        sqlx::query("UPDATE midas.terminals SET ending = $2, exit_code = $3, typed_bytes = $4, printed_bytes = $5, ended_at = clock_timestamp() WHERE id = $1 AND ending IS NULL")
            .bind(opened.id).bind(end.reason).bind(end.code)
            .bind(opened.typed as i64).bind(opened.printed as i64)
            .execute(&mut *tx).await?;
        let mut event = request
            .event(Action::TerminalEnd, Outcome::Success, opened.id, end.reason)
            .detail("shell", opened.choice.shell)
            .detail("identity", opened.choice.identity.as_str())
            .detail("typed_bytes", opened.typed as i64)
            .detail("printed_bytes", opened.printed as i64);
        if let Some(code) = end.code {
            event = event.detail("exit_code", code);
        }
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The device's open and latest terminals.
    pub async fn terminals(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
    ) -> Result<Vec<TerminalView>> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::TerminalExecute)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        // One this server does not carry was cut by its restart.
        let open: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM midas.terminals WHERE device_id = $1 AND ending IS NULL",
        )
        .bind(device)
        .fetch_all(&mut *tx)
        .await?;
        for id in open
            .into_iter()
            .filter(|id| !self.terminal_live.contains(*id))
        {
            sqlx::query("UPDATE midas.terminals SET ending = 'server', ended_at = clock_timestamp() WHERE id = $1 AND ending IS NULL AND opened_at < clock_timestamp() - interval '1 minute'")
                .bind(id).execute(&mut *tx).await?;
        }
        let terminals = sqlx::query_as("SELECT t.id, o.display_name AS operator, t.shell, t.run_as, t.identity, t.ending, t.exit_code, extract(epoch FROM t.opened_at)::bigint AS opened_at, extract(epoch FROM t.ended_at)::bigint AS ended_at FROM midas.terminals t LEFT JOIN midas.operators o ON o.id = t.operator_id WHERE t.device_id = $1 ORDER BY t.opened_at DESC, t.id LIMIT $2")
            .bind(device).bind(LISTED).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(terminals)
    }

    /// Ends an open terminal, also somebody else's; ending needs no fresh passkey.
    pub async fn stop_terminal(
        &self,
        sessions: &Sessions,
        token: &SessionToken,
        tenant: Uuid,
        device: Uuid,
        terminal: Uuid,
    ) -> Result<()> {
        let identity = sessions.validate(token, false).await?;
        let target = Target {
            tenant,
            device: Some(device),
        };
        self.authorizer
            .authorize_view(&identity, target, Permission::TerminalExecute)
            .await?;
        let mut tx = self.tenant_tx(tenant).await?;
        let open: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM midas.terminals WHERE id = $1 AND device_id = $2 AND ending IS NULL)")
            .bind(terminal).bind(device).fetch_one(&mut *tx).await?;
        if !open {
            return Err(AccessError::Denied);
        }
        let mut event = Event::new(
            Action::TerminalStop,
            Outcome::Success,
            Actor::session(&identity),
        )
        .detail("terminal_id", terminal.to_string());
        event.tenant = Some(tenant);
        event.device = Some(device);
        audit::append_tenant(&mut tx, &event).await?;
        tx.commit().await?;
        if self.terminal_live.cancel(terminal) {
            Ok(())
        } else {
            Err(AccessError::Conflict)
        }
    }
}

/// The agent's challenge and what it can open right now.
async fn offered(
    reserved: &Reserved,
    id: Uuid,
) -> std::result::Result<(Uuid, Vec<Offered>, mpsc::UnboundedReceiver<Body>), End> {
    let (inbound, mut messages) = mpsc::unbounded_channel();
    let order = Order::Terminal {
        terminal: id,
        inbound,
    };
    if reserved.orders.send(order).await.is_err() {
        return Err(End::new("connection"));
    }
    let answer = match tokio::time::timeout(ANSWER, messages.recv()).await {
        Ok(Some(Body::TerminalChallenge(answer))) => answer,
        Ok(None) => return Err(End::new("connection")),
        _ => return Err(End::new("no_answer")),
    };
    if answer.challenge.is_empty() {
        return Err(End::new("busy"));
    }
    let challenge = Uuid::from_slice(&answer.challenge).map_err(|_| End::new("invalid_request"))?;
    let choices = answer
        .choices
        .into_iter()
        .filter_map(|choice| {
            let parsed = (
                Language::parse(&choice.shell)?,
                RunAs::parse(&choice.run_as)?,
            );
            midas_remote_auth::script::identity_valid(&choice.identity).then_some(Offered {
                shell: parsed.0.as_str(),
                run_as: parsed.1.as_str(),
                identity: choice.identity,
                parsed,
            })
        })
        .collect();
    Ok((challenge, choices, messages))
}
