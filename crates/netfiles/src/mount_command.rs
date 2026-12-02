use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use netfiles_client::{BlockCacheSettings, CacheLimit, Client, LinkState};
use netfiles_identity::NodeKey;
use netfiles_net::TlsCredentials;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::byte_size::ByteSize;
use crate::catalog::{Catalog, Message};
use crate::cli::RemoteShare;
use crate::config::Config;
use crate::mount_adapter;
use crate::paths::{CacheDir, ConfigDir, StateDir};
use crate::remote::RemoteTarget;
use crate::shutdown;
use crate::status::{REPORT_INTERVAL, Report, StatusBoard};

const DEFAULT_CACHE_LIMIT: ByteSize = ByteSize(2 << 30);

struct PlannedMount {
    remote: RemoteTarget,
    path: PathBuf,
    cache: BlockCacheSettings,
}

pub fn run(catalog: Arc<Catalog>, target: Option<(RemoteShare, PathBuf)>) -> anyhow::Result<()> {
    mount_adapter::ensure_supported(&catalog)?;
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load(&config_dir.config_file(), &catalog)?;
    let plans = plan(&config, &catalog, target)?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    let credentials = Arc::new(TlsCredentials::from_node_key(&node_key)?);
    let status_dir = StateDir::for_current_user()?.status_dir();
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let (stop_sender, stop) = watch::channel(false);
        let mut mounts = JoinSet::new();
        for planned in plans {
            let status = StatusBoard::new(
                &status_dir,
                &format!("mount-{}-{}", planned.remote.peer, planned.remote.share),
            );
            mounts.spawn(mount_one(
                planned,
                credentials.clone(),
                catalog.clone(),
                status,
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
    let wanted: Vec<_> = match target {
        Some((remote, path)) => vec![(remote.peer, remote.share, path, None)],
        None => config
            .mount
            .iter()
            .map(|m| {
                (
                    m.peer.clone(),
                    m.share.clone(),
                    m.path.clone(),
                    m.cache_limit,
                )
            })
            .collect(),
    };
    if wanted.is_empty() {
        anyhow::bail!(catalog.text(Message::MountNothing, &[]));
    }
    let cache_dir = CacheDir::for_current_user()?;
    wanted
        .into_iter()
        .map(|(peer, share, path, limit)| {
            let remote = RemoteTarget::plan(config, catalog, peer, share)?;
            let cache = BlockCacheSettings {
                dir: cache_dir.blocks_of(&remote.peer_id, &remote.share),
                limit: CacheLimit(limit.unwrap_or(DEFAULT_CACHE_LIMIT).0),
            };
            Ok(PlannedMount {
                remote,
                path,
                cache,
            })
        })
        .collect()
}

async fn mount_one(
    planned: PlannedMount,
    credentials: Arc<TlsCredentials>,
    catalog: Arc<Catalog>,
    status: StatusBoard,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let (client, address) = planned
        .remote
        .connect(&catalog, credentials, Some(planned.cache.clone()))
        .await?;
    let client = Arc::new(client);
    let announce = || {
        println!(
            "{}",
            catalog.text(
                Message::MountMounted,
                &[
                    ("peer", &planned.remote.peer),
                    ("share", &planned.remote.share),
                    ("path", &planned.path.display()),
                ]
            )
        );
    };
    let stopped = async move {
        let _ = stop.wait_for(|stop| *stop).await;
    };
    let served = tokio::select! {
        served = mount_adapter::serve(client.clone(), &planned.path, announce, stopped) => served,
        () = keep_reporting(&status, &client, &planned, address) => Ok(()),
    };
    status.withdraw();
    client.close();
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

async fn keep_reporting(
    status: &StatusBoard,
    client: &Client,
    planned: &PlannedMount,
    address: SocketAddr,
) {
    let mut link = client.watch_link();
    loop {
        let usage = client.cache_usage();
        status.publish(Report::Mount {
            peer: planned.remote.peer.to_string(),
            share: planned.remote.share.to_string(),
            path: planned.path.display().to_string(),
            address: address.to_string(),
            connected: *link.borrow_and_update() == LinkState::Connected,
            cache_used: usage.map(|usage| usage.used),
            cache_limit: usage.map(|usage| usage.limit.0),
        });
        let _ = tokio::time::timeout(REPORT_INTERVAL, link.changed()).await;
    }
}
