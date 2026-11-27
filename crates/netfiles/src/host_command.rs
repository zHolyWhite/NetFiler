use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use netfiles_host::{Host, PeerAccess, Share, ShareAccess};
use netfiles_identity::{NodeId, NodeKey};
use netfiles_net::{TlsCredentials, bind_host};

use crate::catalog::{Catalog, Message};
use crate::config::{AccessLevel, Config};
use crate::paths::{ConfigDir, StateDir};
use crate::shutdown;

pub fn run(catalog: &Catalog, listen: SocketAddr) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config_path = config_dir.config_file();
    let config = Config::load(&config_path, catalog)?;
    if config.share.is_empty() {
        anyhow::bail!(catalog.text(Message::HostNoShares, &[("path", &config_path.display())]));
    }
    let peers = peer_access(&config);
    if peers.is_empty() {
        anyhow::bail!(catalog.text(Message::HostNoPeers, &[("path", &config_path.display())]));
    }
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let shares = config
        .share
        .iter()
        .map(|share| Share::open(share.name.clone(), share.path.clone()))
        .collect::<Result<Vec<_>, _>>()?;
    let share_names: Vec<String> = config.share.iter().map(|s| s.name.to_string()).collect();
    let host = Host::new(shares, peers, &StateDir::for_current_user()?.file_table())?;
    let credentials = TlsCredentials::from_node_key(&node_key)?;
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let endpoint = bind_host(&credentials, host.known_peers(), listen)?;
        println!(
            "{}",
            catalog.text(
                Message::HostListening,
                &[
                    ("shares", &share_names.join(", ")),
                    ("address", &endpoint.local_addr()?),
                    ("id", &node_key.node_id()),
                ]
            )
        );
        tokio::select! {
            () = netfiles_host::serve(Arc::new(host), endpoint.clone()) => {}
            stop = shutdown::requested() => stop?,
        }
        endpoint.close(0u32.into(), b"host stopping");
        endpoint.wait_idle().await;
        println!("{}", catalog.text(Message::HostStopped, &[]));
        Ok(())
    })
}

fn peer_access(config: &Config) -> HashMap<NodeId, PeerAccess> {
    config
        .peer
        .iter()
        .filter(|peer| !peer.access.is_empty())
        .map(|peer| {
            let shares = peer
                .access
                .iter()
                .map(|(share, level)| (share.clone(), access_of(*level)))
                .collect();
            (peer.id, PeerAccess::new(shares))
        })
        .collect()
}

fn access_of(level: AccessLevel) -> ShareAccess {
    match level {
        AccessLevel::ReadOnly => ShareAccess::ReadOnly,
        AccessLevel::ReadWrite => ShareAccess::ReadWrite,
    }
}
