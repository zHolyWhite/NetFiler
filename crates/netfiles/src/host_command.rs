use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use netfiles_host::{Host, PeerAccess, Share, ShareAccess};
use netfiles_identity::{NodeId, NodeKey};
use netfiles_net::{KnownPeers, TlsCredentials, bind_host};

use crate::catalog::{Catalog, Message};
use crate::config::{AccessLevel, Config};
use crate::paths::{ConfigDir, StateDir};
use crate::shutdown;
use crate::status::{REPORT_INTERVAL, Report, StatusBoard};

const CONFIG_CHECK_INTERVAL: Duration = Duration::from_secs(2);

pub fn run(catalog: &Catalog, listen: SocketAddr) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config_path = config_dir.config_file();
    let config = Config::load(&config_path, catalog)?;
    if config.share.is_empty() {
        anyhow::bail!(catalog.text(Message::HostNoShares, &[("path", &config_path.display())]));
    }
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let shares = config
        .share
        .iter()
        .map(|share| Share::open(share.name.clone(), share.path.clone()))
        .collect::<Result<Vec<_>, _>>()?;
    let share_names: Vec<String> = config.share.iter().map(|s| s.name.to_string()).collect();
    let state_dir = StateDir::for_current_user()?;
    let host = Arc::new(Host::new(
        shares,
        peer_access(&config),
        &state_dir.file_table(),
    )?);
    if host.known_peers().is_empty() {
        println!(
            "{}",
            catalog.text(Message::HostNoPeers, &[("path", &config_path.display())])
        );
    }
    let _watchers = match host.watch_shares() {
        Ok(watchers) => Some(watchers),
        Err(error) => {
            tracing::warn!(error = %error, "local changes on the host will not reach clients right away");
            None
        }
    };
    let credentials = TlsCredentials::from_node_key(&node_key)?;
    let status = StatusBoard::new(&state_dir.status_dir(), "host");
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let known = KnownPeers::new(host.known_peers());
        let endpoint = bind_host(&credentials, known.clone(), listen)?;
        let local = endpoint.local_addr()?;
        println!(
            "{}",
            catalog.text(
                Message::HostListening,
                &[
                    ("shares", &share_names.join(", ")),
                    ("address", &local),
                    ("id", &node_key.node_id()),
                ]
            )
        );
        let report = Report::Host {
            listen: local.to_string(),
            shares: share_names,
        };
        tokio::select! {
            () = netfiles_host::serve(host.clone(), endpoint.clone()) => {}
            () = follow_config(&config_path, catalog, &host, &known) => {}
            () = keep_reporting(&status, report) => {}
            stop = shutdown::requested() => stop?,
        }
        status.withdraw();
        endpoint.close(0u32.into(), b"host stopping");
        endpoint.wait_idle().await;
        println!("{}", catalog.text(Message::HostStopped, &[]));
        Ok(())
    })
}

async fn keep_reporting(status: &StatusBoard, report: Report) {
    loop {
        status.publish(report.clone());
        tokio::time::sleep(REPORT_INTERVAL).await;
    }
}

async fn follow_config(path: &Path, catalog: &Catalog, host: &Host, known: &KnownPeers) {
    let mut seen = modified(path);
    loop {
        tokio::time::sleep(CONFIG_CHECK_INTERVAL).await;
        let current = modified(path);
        if current == seen {
            continue;
        }
        seen = current;
        match Config::load(path, catalog) {
            Ok(config) => {
                let peers = peer_access(&config);
                known.replace(peers.keys().copied().collect());
                host.replace_peers(peers);
                tracing::info!("peers reloaded from the configuration");
            }
            Err(error) => {
                tracing::warn!(error = %format!("{error:#}"), "configuration not reloaded")
            }
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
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
