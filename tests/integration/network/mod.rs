use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use netfiles_client::{Client, ClientError};
use netfiles_host::{Host, PeerAccess, Share, ShareAccess};
use netfiles_identity::NodeKey;
use netfiles_net::{TlsCredentials, bind_client, bind_host};
use netfiles_proto::ShareName;

pub struct Network {
    _keys: tempfile::TempDir,
    pub share_dir: tempfile::TempDir,
    host_key: NodeKey,
    client_credentials: TlsCredentials,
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
    let host = Host::new(
        vec![Share::open(storage(), share_dir.path().to_path_buf()).unwrap()],
        HashMap::from([(client_key.node_id(), access)]),
        &keys.path().join("files.redb"),
    )
    .unwrap();
    let endpoint = bind_host(
        &TlsCredentials::from_node_key(&host_key).unwrap(),
        host.known_peers(),
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
    )
    .unwrap();
    let address = endpoint.local_addr().unwrap();
    tokio::spawn(netfiles_host::serve(Arc::new(host), endpoint));
    Network {
        _keys: keys,
        share_dir,
        client_credentials: TlsCredentials::from_node_key(&client_key).unwrap(),
        host_key,
        address,
    }
}

impl Network {
    pub async fn mount(&self, share: &ShareName) -> Result<Client, ClientError> {
        let endpoint = bind_client(self.address).unwrap();
        Client::connect(
            &endpoint,
            &self.client_credentials,
            self.host_key.node_id(),
            self.address,
            share,
        )
        .await
    }
}
