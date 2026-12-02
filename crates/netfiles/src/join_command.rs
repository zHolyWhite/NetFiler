use std::net::SocketAddr;
use std::path::PathBuf;

use netfiles_identity::NodeKey;
use netfiles_net::{TlsCredentials, bind_client, connect_for_pairing};
use netfiles_proto::{PairReply, PairRequest, ShareAccess, ShareName, read_frame, write_frame};

use crate::catalog::{Catalog, Message};
use crate::config::{Config, NodeName};
use crate::config_writer::{ConfigWriter, NewPeer};
use crate::pairing_code::PairingCode;
use crate::paths::ConfigDir;
use crate::setup_command::ensure_config;

pub struct JoinOptions {
    pub code: PairingCode,
    pub mount: Option<PathBuf>,
    pub share: Option<ShareName>,
}

pub fn run(catalog: &Catalog, options: JoinOptions) -> anyhow::Result<()> {
    let (config_path, config) = ensure_config(catalog)?;
    let node_key = NodeKey::load_or_create(&ConfigDir::for_current_user()?.node_key_file())?;
    let credentials = TlsCredentials::from_node_key(&node_key)?;
    let code = &options.code;
    let runtime = tokio::runtime::Runtime::new()?;
    let reply = runtime.block_on(async {
        let unresolved = || {
            anyhow::anyhow!(catalog.text(
                Message::JoinUnresolvedAddress,
                &[("address", &code.address)]
            ))
        };
        let address = tokio::net::lookup_host(code.address.as_str())
            .await
            .map_err(|_| unresolved())?
            .next()
            .ok_or_else(unresolved)?;
        let pairing = SocketAddr::new(address.ip(), address.port() + 1);
        let endpoint = bind_client(pairing)?;
        let connection = connect_for_pairing(&endpoint, &credentials, code.host, pairing).await?;
        let (mut send, mut recv) = connection.open_bi().await?;
        let request = PairRequest {
            secret: code.secret.to_string(),
            name: config.node.name.to_string(),
        };
        write_frame(&mut send, &request).await?;
        let _ = send.finish();
        let reply: PairReply = read_frame(&mut recv).await?;
        connection.close(0u32.into(), b"paired");
        endpoint.wait_idle().await;
        anyhow::Ok(reply)
    })?;
    let PairReply::Accepted { host_name, shares } = reply else {
        anyhow::bail!(catalog.text(Message::JoinRefused, &[]));
    };
    let config = Config::load(&config_path, catalog)?;
    let writer = ConfigWriter::at(&config_path);
    let peer = match config.peer_with_id(&code.host) {
        Some(known) => known.name.clone(),
        None => {
            let wanted = NodeName::try_from(host_name.clone())
                .unwrap_or_else(|_| NodeName::from_host_name(&host_name));
            let name = config.unused_peer_name(&wanted);
            writer.add_peer(&NewPeer {
                name: &name,
                id: code.host,
                address: Some(&code.address),
                access: &[],
            })?;
            name
        }
    };
    let listed: Vec<String> = shares
        .iter()
        .map(|(share, access)| format!("{share} ({})", access_label(*access)))
        .collect();
    println!(
        "{}",
        catalog.text(
            Message::JoinPaired,
            &[("peer", &peer), ("shares", &listed.join(", "))]
        )
    );
    if let Some(path) = options.mount {
        let share = options
            .share
            .or_else(|| shares.first().map(|(share, _)| share.clone()))
            .ok_or_else(|| anyhow::anyhow!(catalog.text(Message::JoinNoShares, &[])))?;
        writer.add_mount(&peer, &share, &path)?;
        println!(
            "{}",
            catalog.text(
                Message::JoinMountAdded,
                &[
                    ("peer", &peer),
                    ("share", &share),
                    ("path", &path.display())
                ]
            )
        );
    }
    println!("{}", catalog.text(Message::JoinNext, &[]));
    Ok(())
}

fn access_label(access: ShareAccess) -> &'static str {
    match access {
        ShareAccess::ReadOnly => "read-only",
        ShareAccess::ReadWrite => "read-write",
    }
}
