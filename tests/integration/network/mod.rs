use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use netfiles_client::{BlockCacheSettings, CacheLimit, Client, ClientError, HostTarget};
use netfiles_host::{Host, PeerAccess, Share, ShareAccess, ShareWatchers};
use netfiles_identity::NodeKey;
use netfiles_net::{Endpoint, KnownPeers, TlsCredentials, bind_client, bind_host};
use netfiles_proto::ShareName;

const TEST_CACHE_LIMIT: CacheLimit = CacheLimit(64 * 1024 * 1024);

pub struct Network {
    _keys: tempfile::TempDir,
    pub share_dir: tempfile::TempDir,
    pub cache_dir: tempfile::TempDir,
    host: Arc<Host>,
    _watchers: ShareWatchers,
    host_credentials: TlsCredentials,
    host_key: NodeKey,
    client_credentials: Arc<TlsCredentials>,
    endpoint: Option<Endpoint>,
    address: SocketAddr,
}

pub fn storage() -> ShareName {
    ShareName::try_from("storage".to_string()).unwrap()
}

pub async fn start_host(level: ShareAccess) -> Network {
    let keys = tempfile::tempdir().unwrap();
    let share_dir = tempfile::tempdir().unwrap();
    let host_key = NodeKey::load_or_create(&keys.path().join("host.key")).unwrap();
    let client_key = NodeKey::load_or_create(&keys.path().join("client.key")).unwrap();
    let access = PeerAccess::new(HashMap::from([(storage(), level)]));
    let host = Arc::new(
        Host::new(
            vec![Share::open(storage(), share_dir.path().to_path_buf()).unwrap()],
            HashMap::from([(client_key.node_id(), access)]),
            &keys.path().join("files.redb"),
        )
        .unwrap(),
    );
    let watchers = host.watch_shares().unwrap();
    let host_credentials = TlsCredentials::from_node_key(&host_key).unwrap();
    let endpoint = serve(
        &host,
        &host_credentials,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
    );
    let address = endpoint.local_addr().unwrap();
    Network {
        _keys: keys,
        share_dir,
        cache_dir: tempfile::tempdir().unwrap(),
        host,
        _watchers: watchers,
        host_credentials,
        client_credentials: Arc::new(TlsCredentials::from_node_key(&client_key).unwrap()),
        host_key,
        endpoint: Some(endpoint),
        address,
    }
}

fn serve(host: &Arc<Host>, credentials: &TlsCredentials, address: SocketAddr) -> Endpoint {
    let endpoint = bind_host(credentials, KnownPeers::new(host.known_peers()), address).unwrap();
    tokio::spawn(netfiles_host::serve(host.clone(), endpoint.clone()));
    endpoint
}

#[allow(dead_code)]
impl Network {
    pub async fn mount(&self, share: &ShareName) -> Result<Client, ClientError> {
        let cache = BlockCacheSettings {
            dir: self.cache_dir.path().join(share.as_str()),
            limit: TEST_CACHE_LIMIT,
        };
        self.connect(share, Some(cache)).await
    }

    pub async fn mount_uncached(&self, share: &ShareName) -> Result<Client, ClientError> {
        self.connect(share, None).await
    }

    pub async fn stop_host(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close(0u32.into(), b"host stopping");
            endpoint.wait_idle().await;
        }
    }

    pub async fn restart_host(&mut self) {
        for _ in 0..100 {
            let bound = bind_host(
                &self.host_credentials,
                KnownPeers::new(self.host.known_peers()),
                self.address,
            );
            if let Ok(endpoint) = bound {
                tokio::spawn(netfiles_host::serve(self.host.clone(), endpoint.clone()));
                self.endpoint = Some(endpoint);
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("cannot bind the host address again");
    }

    async fn connect(
        &self,
        share: &ShareName,
        cache: Option<BlockCacheSettings>,
    ) -> Result<Client, ClientError> {
        let target = HostTarget {
            endpoint: bind_client(self.address).unwrap(),
            credentials: self.client_credentials.clone(),
            host: self.host_key.node_id(),
            address: self.address,
            share: share.clone(),
        };
        Client::connect(target, cache).await
    }
}
