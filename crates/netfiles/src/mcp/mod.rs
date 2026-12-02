mod base64;
mod rpc;
mod share_paths;
mod tools;

use std::sync::Arc;

use netfiles_identity::NodeKey;
use netfiles_net::TlsCredentials;

use crate::catalog::{Catalog, Message};
use crate::cli::RemoteShare;
use crate::config::Config;
use crate::paths::ConfigDir;
use crate::remote::RemoteTarget;
use tools::{MountedShare, MountedShares};

pub fn run(catalog: &Catalog, targets: Vec<RemoteShare>) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load(&config_dir.config_file(), catalog)?;
    let wanted: Vec<RemoteShare> = if targets.is_empty() {
        config
            .mount
            .iter()
            .map(|m| RemoteShare {
                peer: m.peer.clone(),
                share: m.share.clone(),
            })
            .collect()
    } else {
        targets
    };
    if wanted.is_empty() {
        anyhow::bail!(catalog.text(Message::McpNothing, &[]));
    }
    let remotes = wanted
        .into_iter()
        .map(|remote| RemoteTarget::plan(&config, catalog, remote.peer, remote.share))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let credentials = Arc::new(TlsCredentials::from_node_key(&node_key)?);
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let mut shares = Vec::with_capacity(remotes.len());
        for remote in remotes {
            let (client, _) = remote.connect(catalog, credentials.clone(), None).await?;
            shares.push(MountedShare {
                label: remote.label(),
                client,
            });
        }
        let shares = MountedShares(shares);
        let served = rpc::serve_stdio(&shares).await;
        for mounted in &shares.0 {
            mounted.client.close();
        }
        served
    })
}
