use std::sync::Arc;

use netfiles_net::{Connection, Endpoint, RecvStream, SendStream, peer_node_id};
use netfiles_proto::{FsError, Hello, HelloReply, Request, Response, read_frame, write_frame};

use crate::{Host, PeerAccess};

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
    let Some(_control) = greet(&host, &access, &connection).await else {
        return;
    };
    tracing::info!(%peer, remote = %connection.remote_address(), "peer connected");
    let access = Arc::new(access);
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
    let access = host.access_of(&peer)?.clone();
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
