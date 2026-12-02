use std::sync::Arc;

use netfiles_net::{Connection, Endpoint, RecvStream, SendStream, peer_node_id};
use netfiles_proto::{
    FsError, Hello, HelloReply, HostMessage, Invalidation, Request, Response, read_frame,
    write_frame,
};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};

use crate::{Change, Host, PeerAccess};

const MAX_BATCHED_CHANGES: usize = 256;

const CLOSE_UNSUPPORTED_VERSION: u32 = 1;
const CLOSE_UNKNOWN_PEER: u32 = 2;
const CLOSE_BAD_HELLO: u32 = 3;

pub async fn serve(host: Arc<Host>, endpoint: Endpoint) {
    while let Some(incoming) = endpoint.accept().await {
        let host = host.clone();
        tokio::spawn(async move {
            match incoming.await {
                Ok(connection) => serve_connection(host, connection).await,
                Err(error) => tracing::debug!(%error, "handshake failed"),
            }
        });
    }
}

async fn serve_connection(host: Arc<Host>, connection: Connection) {
    let Some((peer, access)) = peer_access(&host, &connection) else {
        connection.close(CLOSE_UNKNOWN_PEER.into(), b"unknown peer");
        return;
    };
    let changes = host.subscribe();
    let Some(control) = greet(&host, &access, &connection).await else {
        return;
    };
    tracing::info!(%peer, remote = %connection.remote_address(), "peer connected");
    let access = Arc::new(access);
    tokio::spawn(forward_changes(
        connection.clone(),
        control,
        changes,
        access.clone(),
    ));
    loop {
        match connection.accept_bi().await {
            Ok((send, recv)) => {
                tokio::spawn(answer(host.clone(), access.clone(), send, recv));
            }
            Err(reason) => {
                tracing::info!(%peer, %reason, "peer disconnected");
                return;
            }
        }
    }
}

fn peer_access(
    host: &Host,
    connection: &Connection,
) -> Option<(netfiles_identity::NodeId, PeerAccess)> {
    let peer = peer_node_id(connection).ok()?;
    let access = host.access_of(&peer)?;
    Some((peer, access))
}

async fn greet(host: &Host, access: &PeerAccess, connection: &Connection) -> Option<SendStream> {
    let (mut send, mut recv) = connection.accept_bi().await.ok()?;
    let Ok(hello) = read_frame::<Hello>(&mut recv).await else {
        connection.close(CLOSE_BAD_HELLO.into(), b"bad hello");
        return None;
    };
    let reply = host.greet(access, &hello);
    write_frame(&mut send, &reply).await.ok()?;
    if let HelloReply::Unsupported { .. } = reply {
        let _ = send.finish();
        let _ = send.stopped().await;
        connection.close(CLOSE_UNSUPPORTED_VERSION.into(), b"unsupported version");
        return None;
    }
    Some(send)
}

async fn answer(
    host: Arc<Host>,
    access: Arc<PeerAccess>,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let request = match read_frame::<Request>(&mut recv).await {
        Ok(request) => request,
        Err(error) => {
            tracing::debug!(%error, "unreadable request");
            return;
        }
    };
    let response: Response = tokio::task::spawn_blocking(move || host.respond(&access, request))
        .await
        .unwrap_or(Err(FsError::Io));
    if write_frame(&mut send, &response).await.is_ok() {
        let _ = send.finish();
    }
}

async fn forward_changes(
    connection: Connection,
    mut control: SendStream,
    mut changes: broadcast::Receiver<Change>,
    access: Arc<PeerAccess>,
) {
    loop {
        let first = tokio::select! {
            received = changes.recv() => received,
            _ = connection.closed() => return,
        };
        let message = match first {
            Ok(change) => batch(change, &mut changes, &access),
            Err(RecvError::Lagged(_)) => Some(HostMessage::InvalidateAll),
            Err(RecvError::Closed) => return,
        };
        if let Some(message) = message
            && write_frame(&mut control, &message).await.is_err()
        {
            return;
        }
    }
}

fn batch(
    first: Change,
    pending: &mut broadcast::Receiver<Change>,
    access: &PeerAccess,
) -> Option<HostMessage> {
    let mut invalidations: Vec<Invalidation> = Vec::new();
    let mut next = Some(first);
    let mut taken = 0;
    while let Some(change) = next.take() {
        match change {
            Change::Everything => return Some(HostMessage::InvalidateAll),
            Change::Files {
                share,
                invalidations: changed,
            } => {
                if access.level(&share).is_some() {
                    invalidations.extend(changed);
                }
            }
        }
        taken += 1;
        if taken == MAX_BATCHED_CHANGES {
            break;
        }
        next = match pending.try_recv() {
            Ok(change) => Some(change),
            Err(TryRecvError::Lagged(_)) => return Some(HostMessage::InvalidateAll),
            Err(TryRecvError::Empty | TryRecvError::Closed) => None,
        };
    }
    invalidations.sort_by_key(|i| (i.file, i.scope as u8));
    invalidations.dedup();
    (!invalidations.is_empty()).then_some(HostMessage::Invalidate(invalidations))
}
