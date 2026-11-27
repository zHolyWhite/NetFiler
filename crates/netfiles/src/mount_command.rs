use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use netfiles_client::Client;
use netfiles_identity::{NodeId, NodeKey};
use netfiles_net::{TlsCredentials, bind_client};
use netfiles_proto::ShareName;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::catalog::{Catalog, Message};
use crate::cli::RemoteShare;
use crate::config::{Config, NodeName};
use crate::mount_adapter;
use crate::paths::ConfigDir;
use crate::shutdown;

struct PlannedMount {
    peer: NodeName,
    peer_id: NodeId,
    address: String,
    share: ShareName,
    path: PathBuf,
}

pub fn run(catalog: Arc<Catalog>, target: Option<(RemoteShare, PathBuf)>) -> anyhow::Result<()> {
    mount_adapter::ensure_supported(&catalog)?;
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load(&config_dir.config_file(), &catalog)?;
    let plans = plan(&config, &catalog, target)?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let credentials = Arc::new(TlsCredentials::from_node_key(&node_key)?);
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let (stop_sender, stop) = watch::channel(false);
        let mut mounts = JoinSet::new();
        for planned in plans {
            mounts.spawn(mount_one(
                planned,
                credentials.clone(),
                catalog.clone(),
                stop.clone(),
            ));
        }
        let mut outcome = Ok(());
        loop {
            tokio::select! {
                finished = mounts.join_next() => match finished {
                    Some(result) => {
                        if let Err(error) = result.context("mount task stopped")? {
                            eprintln!("{}", catalog.text(Message::Error, &[("details", &format!("{error:#}"))]));
                            outcome = Err(error);
                        }
                    }
                    None => return outcome,
                },
                stopped = shutdown::requested() => {
                    stopped?;
                    let _ = stop_sender.send(true);
                }
            }
        }
    })
}

fn plan(
    config: &Config,
    catalog: &Catalog,
    target: Option<(RemoteShare, PathBuf)>,
) -> anyhow::Result<Vec<PlannedMount>> {
    let wanted: Vec<(NodeName, ShareName, PathBuf)> = match target {
        Some((remote, path)) => vec![(remote.peer, remote.share, path)],
        None => config
            .mount
            .iter()
            .map(|m| (m.peer.clone(), m.share.clone(), m.path.clone()))
            .collect(),
    };
    if wanted.is_empty() {
        anyhow::bail!(catalog.text(Message::MountNothing, &[]));
    }
    wanted
        .into_iter()
        .map(|(peer_name, share, path)| {
            let peer = config.peer_named(&peer_name).ok_or_else(|| {
                anyhow::anyhow!(catalog.text(Message::MountUnknownPeer, &[("peer", &peer_name)]))
            })?;
            let address = peer.address.clone().ok_or_else(|| {
                anyhow::anyhow!(
                    catalog.text(Message::MountPeerWithoutAddress, &[("peer", &peer_name)])
                )
            })?;
            Ok(PlannedMount {
                peer_id: peer.id,
                peer: peer_name,
                address,
                share,
                path,
            })
        })
        .collect()
}

async fn mount_one(
    planned: PlannedMount,
    credentials: Arc<TlsCredentials>,
    catalog: Arc<Catalog>,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let address = resolve(&planned, &catalog).await?;
    let endpoint = bind_client(address)?;
    let client = Arc::new(
        Client::connect(
            &endpoint,
            &credentials,
            planned.peer_id,
            address,
            &planned.share,
        )
        .await?,
    );
    let announce = || {
        println!(
            "{}",
            catalog.text(
                Message::MountMounted,
                &[
                    ("peer", &planned.peer),
                    ("share", &planned.share),
                    ("path", &planned.path.display()),
                ]
            )
        );
    };
    let stopped = async move {
        let _ = stop.wait_for(|stop| *stop).await;
    };
    let served = mount_adapter::serve(client.clone(), &planned.path, announce, stopped).await;
    client.close();
    endpoint.wait_idle().await;
    served?;
    println!(
        "{}",
        catalog.text(
            Message::MountUnmounted,
            &[("path", &planned.path.display())]
        )
    );
    Ok(())
}

async fn resolve(planned: &PlannedMount, catalog: &Catalog) -> anyhow::Result<SocketAddr> {
    let unresolved = || {
        anyhow::anyhow!(catalog.text(
            Message::MountUnresolvedAddress,
            &[("address", &planned.address), ("peer", &planned.peer)]
        ))
    };
    tokio::net::lookup_host(planned.address.as_str())
        .await
        .map_err(|_| unresolved())?
        .next()
        .ok_or_else(unresolved)
}
