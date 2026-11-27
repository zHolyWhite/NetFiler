use std::io;
use std::path::Path;
use std::sync::Arc;

use fuser::{Config, MountOption, Session};
use netfiles_client::Client;
use tokio::runtime::Handle;
use tokio::signal::unix::{SignalKind, signal};

use crate::attr::MountOwner;
use crate::filesystem::NetFilesystem;

const FILESYSTEM_NAME: &str = "netfiles";

fn read_only_options() -> Config {
    let mut config = Config::default();
    config.mount_options = vec![
        MountOption::FSName(FILESYSTEM_NAME.to_owned()),
        MountOption::Subtype(FILESYSTEM_NAME.to_owned()),
        MountOption::RO,
        MountOption::NoDev,
        MountOption::NoSuid,
        MountOption::NoAtime,
        MountOption::DefaultPermissions,
    ];
    config
}

pub async fn mount_until_unmounted(client: Arc<Client>, mountpoint: &Path) -> io::Result<()> {
    let owner = MountOwner::of_this_process()?;
    let filesystem = NetFilesystem::new(client, Handle::current(), owner);
    let mut session = Session::new(filesystem, mountpoint, &read_only_options())?;
    let mut unmounter = session.unmount_callable();
    let mut running = tokio::task::spawn_blocking(move || session.run());
    let mut terminate = signal(SignalKind::terminate())?;
    tracing::info!(mountpoint = %mountpoint.display(), "mounted");
    tokio::select! {
        finished = &mut running => return finished.map_err(io::Error::other)?,
        interrupted = tokio::signal::ctrl_c() => interrupted?,
        _ = terminate.recv() => {}
    }
    unmounter.unmount()?;
    running.await.map_err(io::Error::other)?
}
