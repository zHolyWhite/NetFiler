use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::Duration;

use netfiles_identity::{NodeId, NodeKey, PairingSecret};
use netfiles_net::{Endpoint, TlsCredentials, bind_pairing_host, peer_node_id};
use netfiles_proto::{PairReply, PairRequest, ShareAccess, ShareName, read_frame, write_frame};

use crate::catalog::{Catalog, Message};
use crate::config::{AccessLevel, Config, NodeName};
use crate::config_writer::{ConfigWriter, NewPeer};
use crate::pairing_code::PairingCode;
use crate::paths::ConfigDir;

const PAIRING_WINDOW: Duration = Duration::from_secs(5 * 60);
const MAX_WRONG_SECRETS: u32 = 5;

pub struct PairOptions {
    pub shares: Vec<ShareName>,
    pub read_only: bool,
    pub address: Option<String>,
    pub listen: SocketAddr,
}

struct Invitation<'a> {
    secret: PairingSecret,
    config_path: &'a Path,
    host_name: String,
    granted: Vec<(ShareName, AccessLevel)>,
}

pub fn run(catalog: &Catalog, options: PairOptions) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config_path = config_dir.config_file();
    let config = Config::load(&config_path, catalog)?;
    if config.share.is_empty() {
        anyhow::bail!(catalog.text(Message::HostNoShares, &[("path", &config_path.display())]));
    }
    let granted = granted_shares(&config, catalog, &options)?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let credentials = TlsCredentials::from_node_key(&node_key)?;
    let address = options
        .address
        .clone()
        .unwrap_or_else(|| advertised_address(options.listen));
    let invitation = Invitation {
        secret: PairingSecret::generate()?,
        config_path: &config_path,
        host_name: config.node.name.to_string(),
        granted,
    };
    let code = PairingCode {
        host: node_key.node_id(),
        address,
        secret: invitation.secret.clone(),
    };
    println!("{}", catalog.text(Message::PairCode, &[("code", &code)]));
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let listen = SocketAddr::new(options.listen.ip(), options.listen.port() + 1);
        let endpoint = bind_pairing_host(&credentials, listen)?;
        println!(
            "{}",
            catalog.text(Message::PairWaiting, &[("port", &listen.port())])
        );
        let accepted =
            tokio::time::timeout(PAIRING_WINDOW, accept(&endpoint, &invitation, catalog)).await;
        endpoint.close(0u32.into(), b"pairing over");
        endpoint.wait_idle().await;
        match accepted {
            Ok(Ok((name, _))) => {
                println!(
                    "{}",
                    catalog.text(Message::PairAccepted, &[("peer", &name)])
                );
                Ok(())
            }
            Ok(Err(error)) => Err(error),
            Err(_) => anyhow::bail!(catalog.text(Message::PairExpired, &[])),
        }
    })
}

fn granted_shares(
    config: &Config,
    catalog: &Catalog,
    options: &PairOptions,
) -> anyhow::Result<Vec<(ShareName, AccessLevel)>> {
    let level = if options.read_only {
        AccessLevel::ReadOnly
    } else {
        AccessLevel::ReadWrite
    };
    let chosen: Vec<ShareName> = if options.shares.is_empty() {
        config
            .share
            .iter()
            .map(|share| share.name.clone())
            .collect()
    } else {
        options.shares.clone()
    };
    chosen
        .into_iter()
        .map(|share| {
            if config.share.iter().any(|known| known.name == share) {
                Ok((share, level))
            } else {
                anyhow::bail!(catalog.text(Message::PairUnknownShare, &[("share", &share)]))
            }
        })
        .collect()
}

async fn accept(
    endpoint: &Endpoint,
    invitation: &Invitation<'_>,
    catalog: &Catalog,
) -> anyhow::Result<(NodeName, NodeId)> {
    let mut wrong_secrets = 0;
    while let Some(incoming) = endpoint.accept().await {
        let Ok(connection) = incoming.await else {
            continue;
        };
        let Ok(peer) = peer_node_id(&connection) else {
            continue;
        };
        let Ok((mut send, mut recv)) = connection.accept_bi().await else {
            continue;
        };
        let Ok(request) = read_frame::<PairRequest>(&mut recv).await else {
            continue;
        };
        let matches = request
            .secret
            .parse::<PairingSecret>()
            .is_ok_and(|secret| secret.matches(&invitation.secret));
        if !matches {
            wrong_secrets += 1;
            let _ = write_frame(&mut send, &PairReply::Refused).await;
            let _ = send.finish();
            if wrong_secrets >= MAX_WRONG_SECRETS {
                anyhow::bail!(catalog.text(Message::PairTooManyAttempts, &[]));
            }
            continue;
        }
        let name = remember(invitation, catalog, peer, &request.name)?;
        let reply = PairReply::Accepted {
            host_name: invitation.host_name.clone(),
            shares: invitation
                .granted
                .iter()
                .map(|(share, level)| (share.clone(), share_access(*level)))
                .collect(),
        };
        write_frame(&mut send, &reply).await?;
        let _ = send.finish();
        let _ = send.stopped().await;
        return Ok((name, peer));
    }
    anyhow::bail!(catalog.text(Message::PairExpired, &[]))
}

fn remember(
    invitation: &Invitation<'_>,
    catalog: &Catalog,
    peer: NodeId,
    requested_name: &str,
) -> anyhow::Result<NodeName> {
    let config = Config::load(invitation.config_path, catalog)?;
    if let Some(known) = config.peer_with_id(&peer) {
        if known.access.is_empty() {
            println!(
                "{}",
                catalog.text(Message::PairKnownWithoutAccess, &[("peer", &known.name)])
            );
        }
        return Ok(known.name.clone());
    }
    let wanted = NodeName::try_from(requested_name.to_owned())
        .unwrap_or_else(|_| NodeName::from_host_name(requested_name));
    let name = config.unused_peer_name(&wanted);
    ConfigWriter::at(invitation.config_path).add_peer(&NewPeer {
        name: &name,
        id: peer,
        address: None,
        access: &invitation.granted,
    })?;
    Ok(name)
}

fn share_access(level: AccessLevel) -> ShareAccess {
    match level {
        AccessLevel::ReadOnly => ShareAccess::ReadOnly,
        AccessLevel::ReadWrite => ShareAccess::ReadWrite,
    }
}

fn advertised_address(listen: SocketAddr) -> String {
    let ip = if listen.ip().is_unspecified() {
        local_ip().unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
    } else {
        listen.ip()
    };
    SocketAddr::new(ip, listen.port()).to_string()
}

fn local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}
