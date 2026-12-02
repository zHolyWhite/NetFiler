use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use netfiles_identity::NodeId;
use netfiles_proto::ALPN;
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{
    ClientConfig, Connection, Endpoint, IdleTimeout, ServerConfig, TransportConfig, VarInt,
};
use rustls::crypto::{CryptoProvider, ring};
use rustls::pki_types::CertificateDer;
use rustls::server::danger::ClientCertVerifier;
use rustls::version::TLS13;

use crate::certificate::node_id_of;
use crate::verifier::{AnyClient, KnownClients, PinnedHost};
use crate::{KnownPeers, NetError, TlsCredentials};

pub const PAIRING_ALPN: &[u8] = b"netfiles-pair/1";

const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(4);
const MAX_IDLE_TIMEOUT_MS: u32 = 15_000;
const MAX_REQUESTS_IN_FLIGHT: u32 = 256;
const CERTIFICATE_SERVER_NAME: &str = "netfiles";

fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

fn transport() -> Arc<TransportConfig> {
    let mut transport = TransportConfig::default();
    transport
        .keep_alive_interval(Some(KEEP_ALIVE_INTERVAL))
        .max_idle_timeout(Some(IdleTimeout::from(VarInt::from_u32(
            MAX_IDLE_TIMEOUT_MS,
        ))))
        .max_concurrent_bidi_streams(MAX_REQUESTS_IN_FLIGHT.into())
        .max_concurrent_uni_streams(0u32.into());
    Arc::new(transport)
}

pub fn bind_host(
    credentials: &TlsCredentials,
    known_clients: KnownPeers,
    listen: SocketAddr,
) -> Result<Endpoint, NetError> {
    let verifier = KnownClients::new(known_clients, &provider());
    bind_server(credentials, verifier, ALPN, listen)
}

pub fn bind_pairing_host(
    credentials: &TlsCredentials,
    listen: SocketAddr,
) -> Result<Endpoint, NetError> {
    let verifier = AnyClient::new(&provider());
    bind_server(credentials, verifier, PAIRING_ALPN, listen)
}

fn bind_server(
    credentials: &TlsCredentials,
    verifier: Arc<dyn ClientCertVerifier>,
    alpn: &[u8],
    listen: SocketAddr,
) -> Result<Endpoint, NetError> {
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(credentials.chain(), credentials.private_key())?;
    tls.alpn_protocols = vec![alpn.to_vec()];
    let mut config = ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    config.transport_config(transport());
    Endpoint::server(config, listen).map_err(NetError::Socket)
}

pub fn bind_client(peer_address: SocketAddr) -> Result<Endpoint, NetError> {
    let local = match peer_address {
        SocketAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        SocketAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    };
    Endpoint::client(local).map_err(NetError::Socket)
}

pub async fn connect(
    endpoint: &Endpoint,
    credentials: &TlsCredentials,
    host: NodeId,
    address: SocketAddr,
) -> Result<Connection, NetError> {
    connect_with_alpn(endpoint, credentials, (host, address), ALPN).await
}

pub async fn connect_for_pairing(
    endpoint: &Endpoint,
    credentials: &TlsCredentials,
    host: NodeId,
    address: SocketAddr,
) -> Result<Connection, NetError> {
    connect_with_alpn(endpoint, credentials, (host, address), PAIRING_ALPN).await
}

async fn connect_with_alpn(
    endpoint: &Endpoint,
    credentials: &TlsCredentials,
    (host, address): (NodeId, SocketAddr),
    alpn: &[u8],
) -> Result<Connection, NetError> {
    let provider = provider();
    let mut tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(PinnedHost::new(host, &provider))
        .with_client_auth_cert(credentials.chain(), credentials.private_key())?;
    tls.alpn_protocols = vec![alpn.to_vec()];
    let mut config = ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    config.transport_config(transport());
    let connection = endpoint
        .connect_with(config, address, CERTIFICATE_SERVER_NAME)?
        .await?;
    Ok(connection)
}

pub fn peer_node_id(connection: &Connection) -> Result<NodeId, NetError> {
    let identity = connection
        .peer_identity()
        .ok_or(NetError::MissingPeerCertificate)?;
    let chain = identity
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| NetError::MissingPeerCertificate)?;
    let end_entity = chain.first().ok_or(NetError::MissingPeerCertificate)?;
    node_id_of(end_entity).map_err(|_| NetError::MissingPeerCertificate)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::net::{Ipv4Addr, SocketAddr};

    use netfiles_identity::NodeKey;

    use super::{
        bind_client, bind_host, bind_pairing_host, connect, connect_for_pairing, peer_node_id,
    };
    use crate::{KnownPeers, TlsCredentials};

    struct TestNode {
        _dir: tempfile::TempDir,
        key: NodeKey,
        credentials: TlsCredentials,
    }

    fn node() -> TestNode {
        let dir = tempfile::tempdir().unwrap();
        let key = NodeKey::load_or_create(&dir.path().join("node.key")).unwrap();
        let credentials = TlsCredentials::from_node_key(&key).unwrap();
        TestNode {
            _dir: dir,
            key,
            credentials,
        }
    }

    fn loopback() -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
    }

    #[tokio::test]
    async fn known_peers_connect_and_see_each_other() {
        let (host, client) = (node(), node());
        let known = KnownPeers::new(HashSet::from([client.key.node_id()]));
        let host_endpoint = bind_host(&host.credentials, known, loopback()).unwrap();
        let address = host_endpoint.local_addr().unwrap();
        let accepting = tokio::spawn(async move {
            let incoming = host_endpoint.accept().await.unwrap();
            let connection = incoming.await.unwrap();
            peer_node_id(&connection).unwrap()
        });
        let client_endpoint = bind_client(address).unwrap();
        let connection = connect(
            &client_endpoint,
            &client.credentials,
            host.key.node_id(),
            address,
        )
        .await
        .unwrap();
        assert_eq!(peer_node_id(&connection).unwrap(), host.key.node_id());
        assert_eq!(accepting.await.unwrap(), client.key.node_id());
    }

    #[tokio::test]
    async fn host_rejects_unknown_client() {
        let (host, stranger, known) = (node(), node(), node());
        let host_endpoint = bind_host(
            &host.credentials,
            KnownPeers::new(HashSet::from([known.key.node_id()])),
            loopback(),
        )
        .unwrap();
        let address = host_endpoint.local_addr().unwrap();
        tokio::spawn(async move {
            while let Some(incoming) = host_endpoint.accept().await {
                let _ = incoming.await;
            }
        });
        let client_endpoint = bind_client(address).unwrap();
        let attempt = connect(
            &client_endpoint,
            &stranger.credentials,
            host.key.node_id(),
            address,
        )
        .await;
        let failed = match attempt {
            Err(_) => true,
            Ok(connection) => connection.accept_bi().await.is_err(),
        };
        assert!(failed);
    }

    #[tokio::test]
    async fn client_rejects_host_with_unexpected_identity() {
        let (host, impostor_expected, client) = (node(), node(), node());
        let host_endpoint = bind_host(
            &host.credentials,
            KnownPeers::new(HashSet::from([client.key.node_id()])),
            loopback(),
        )
        .unwrap();
        let address = host_endpoint.local_addr().unwrap();
        tokio::spawn(async move {
            while let Some(incoming) = host_endpoint.accept().await {
                let _ = incoming.await;
            }
        });
        let client_endpoint = bind_client(address).unwrap();
        let attempt = connect(
            &client_endpoint,
            &client.credentials,
            impostor_expected.key.node_id(),
            address,
        )
        .await;
        assert!(attempt.is_err());
    }

    #[tokio::test]
    async fn peers_added_later_are_accepted() {
        let (host, client) = (node(), node());
        let known = KnownPeers::default();
        let host_endpoint = bind_host(&host.credentials, known.clone(), loopback()).unwrap();
        let address = host_endpoint.local_addr().unwrap();
        let accepting = tokio::spawn(async move {
            let incoming = host_endpoint.accept().await.unwrap();
            let connection = incoming.await.unwrap();
            peer_node_id(&connection).unwrap()
        });
        known.replace(HashSet::from([client.key.node_id()]));
        let client_endpoint = bind_client(address).unwrap();
        connect(
            &client_endpoint,
            &client.credentials,
            host.key.node_id(),
            address,
        )
        .await
        .unwrap();
        assert_eq!(accepting.await.unwrap(), client.key.node_id());
    }

    #[tokio::test]
    async fn pairing_accepts_strangers_but_pins_the_host() {
        let (host, stranger, impostor) = (node(), node(), node());
        let host_endpoint = bind_pairing_host(&host.credentials, loopback()).unwrap();
        let address = host_endpoint.local_addr().unwrap();
        let accepting = tokio::spawn(async move {
            loop {
                let incoming = host_endpoint.accept().await.unwrap();
                if let Ok(connection) = incoming.await {
                    return peer_node_id(&connection).unwrap();
                }
            }
        });
        let client_endpoint = bind_client(address).unwrap();
        let wrong_host = connect_for_pairing(
            &client_endpoint,
            &stranger.credentials,
            impostor.key.node_id(),
            address,
        )
        .await;
        assert!(wrong_host.is_err());
        connect_for_pairing(
            &client_endpoint,
            &stranger.credentials,
            host.key.node_id(),
            address,
        )
        .await
        .unwrap();
        assert_eq!(accepting.await.unwrap(), stranger.key.node_id());
    }
}
