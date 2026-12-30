//! Looking before a device joins a domain: the device's side, and the connector's. Both only read.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use midas_protocol::{
    Body,
    domain::{Checked, Units},
};
use tokio::{net::TcpStream, sync::mpsc, time::timeout};

use crate::directory::Credentials;

/// Kerberos and SMB, which joining uses beside LDAP.
const PORTS: [u16; 3] = [88, 389, 445];
const REACH: Duration = Duration::from_secs(5);

/// What the platform tells; `Checked::clock_ahead` and the ports are added here.
pub struct Local {
    pub checked: Checked,
    /// The address of the domain controller that was found.
    pub controller: Option<std::net::IpAddr>,
}

/// A device that can be joined to a domain.
pub trait Target: Send + Sync + 'static {
    fn look(&self, domain: &str) -> Local;
}

#[derive(Clone, Default)]
pub struct Host {
    /// Present when this device may be joined.
    pub target: Option<Arc<dyn Target>>,
    /// The account that creates computers; never the one that only reads the directory.
    pub account: Option<Credentials>,
}

/// Works on one question at a time; the server does not ask another before it is answered.
pub(crate) struct Asked {
    host: Host,
    answers: mpsc::Sender<Body>,
    waiting: mpsc::Receiver<Body>,
}

impl Asked {
    pub fn new(host: Host) -> Self {
        let (answers, waiting) = mpsc::channel(4);
        Self {
            host,
            answers,
            waiting,
        }
    }

    pub async fn next(&mut self) -> Body {
        match self.waiting.recv().await {
            Some(body) => body,
            None => std::future::pending().await,
        }
    }

    pub fn receive(&self, message: Body) {
        let answers = self.answers.clone();
        match message {
            Body::DomainCheck(asked) => {
                let Some(target) = self.host.target.clone() else {
                    return;
                };
                if midas_protocol::directory::domain_dn(&asked.domain).is_none() {
                    return;
                }
                tokio::spawn(async move {
                    let look = tokio::task::spawn_blocking(move || target.look(&asked.domain));
                    let Ok(Local {
                        mut checked,
                        controller,
                    }) = look.await
                    else {
                        return;
                    };
                    checked.run = asked.run;
                    if let Some(controller) = controller {
                        reach(controller, &mut checked).await;
                    }
                    let _ = answers.send(Body::DomainChecked(checked)).await;
                });
            }
            Body::DomainUnits(asked) => {
                let Some(account) = self.host.account.clone() else {
                    return;
                };
                tokio::spawn(async move {
                    let found = units(&asked, &account).await;
                    let _ = answers.send(Body::DomainUnitsFound(found)).await;
                });
            }
            _ => {}
        }
    }
}

async fn units(asked: &Units, account: &Credentials) -> midas_protocol::domain::UnitsFound {
    let mut found = crate::directory::units(asked, account)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(error, "organizational unit not checked");
            midas_protocol::domain::UnitsFound {
                error: error.into(),
                ..Default::default()
            }
        });
    found.run = asked.run.clone();
    found
}

async fn reach(controller: std::net::IpAddr, checked: &mut Checked) {
    let tries = PORTS.map(|port| async move {
        let address = SocketAddr::new(controller, port);
        matches!(timeout(REACH, TcpStream::connect(address)).await, Ok(Ok(_))).then_some(port)
    });
    let open = futures_util::future::join_all(tries).await;
    checked.closed_ports = PORTS
        .into_iter()
        .filter(|port| !open.contains(&Some(*port)))
        .map(u32::from)
        .collect();
    let address = SocketAddr::new(controller, 389);
    checked.clock_ahead = crate::directory::clock_ahead(&format!("ldap://{address}")).await;
}
