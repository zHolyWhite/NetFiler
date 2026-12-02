use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use netfiles_identity::NodeId;
use netfiles_net::{Connection, Endpoint, RecvStream, SendStream, TlsCredentials, connect};
use netfiles_proto::{
    Hello, HelloReply, PROTOCOL_VERSION, Reply, Request, Response, ShareName, ShareRoot, Welcome,
    read_frame, write_frame,
};
use tokio::sync::watch;

use crate::ClientError;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub struct HostTarget {
    pub endpoint: Endpoint,
    pub credentials: Arc<TlsCredentials>,
    pub host: NodeId,
    pub address: SocketAddr,
    pub share: ShareName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Connected,
    Reconnecting,
    Closed,
}

pub(crate) struct Session {
    pub connection: Connection,
    pub share: ShareRoot,
    pub welcome: Welcome,
    pub control: RecvStream,
    pub _control_send: SendStream,
}

pub(crate) struct Link {
    target: HostTarget,
    current: Mutex<Option<Connection>>,
    state: watch::Sender<LinkState>,
}

impl Link {
    pub fn new(target: HostTarget, connection: Connection) -> Self {
        Self {
            target,
            current: Mutex::new(Some(connection)),
            state: watch::Sender::new(LinkState::Connected),
        }
    }

    pub fn state(&self) -> LinkState {
        *self.state.borrow()
    }

    pub fn is_connected(&self) -> bool {
        self.state() == LinkState::Connected
    }

    pub fn watch_state(&self) -> watch::Receiver<LinkState> {
        self.state.subscribe()
    }

    pub async fn open(target: &HostTarget) -> Result<Session, ClientError> {
        let connection = connect(
            &target.endpoint,
            &target.credentials,
            target.host,
            target.address,
        )
        .await?;
        let (mut send, mut recv) = connection.open_bi().await?;
        write_frame(
            &mut send,
            &Hello {
                version: PROTOCOL_VERSION,
            },
        )
        .await?;
        let welcome = match read_frame::<HelloReply>(&mut recv).await? {
            HelloReply::Welcome(welcome) => welcome,
            HelloReply::Unsupported { version } => {
                return Err(ClientError::VersionMismatch {
                    ours: PROTOCOL_VERSION,
                    host: version,
                });
            }
        };
        let share = welcome
            .shares
            .iter()
            .find(|offered| offered.name == target.share)
            .cloned()
            .ok_or_else(|| ClientError::ShareNotOffered(target.share.clone()))?;
        Ok(Session {
            connection,
            share,
            welcome,
            control: recv,
            _control_send: send,
        })
    }

    pub async fn reopen(&self) -> Result<Session, ClientError> {
        Self::open(&self.target).await
    }

    pub fn resume(&self, connection: Connection) {
        if self.state() == LinkState::Closed {
            connection.close(0u32.into(), b"unmounted");
            return;
        }
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = Some(connection);
        self.state.send_replace(LinkState::Connected);
    }

    pub fn lose(&self) {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.state.send_if_modified(|state| {
            let changed = *state == LinkState::Connected;
            if changed {
                *state = LinkState::Reconnecting;
            }
            changed
        });
    }

    pub fn close(&self) {
        self.state.send_replace(LinkState::Closed);
        if let Some(connection) = self
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            connection.close(0u32.into(), b"unmounted");
        }
    }

    pub async fn call(&self, request: Request) -> Result<Reply, ClientError> {
        let connection = self
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(ClientError::Offline)?;
        match tokio::time::timeout(REQUEST_TIMEOUT, exchange(&connection, request)).await {
            Ok(Ok(response)) => Ok(response?),
            Ok(Err(error)) => {
                if connection.close_reason().is_some() {
                    self.lose();
                }
                Err(error)
            }
            Err(_) => Err(ClientError::TimedOut),
        }
    }
}

async fn exchange(connection: &Connection, request: Request) -> Result<Response, ClientError> {
    let (mut send, mut recv) = connection.open_bi().await?;
    write_frame(&mut send, &request).await?;
    let _ = send.finish();
    Ok(read_frame(&mut recv).await?)
}
