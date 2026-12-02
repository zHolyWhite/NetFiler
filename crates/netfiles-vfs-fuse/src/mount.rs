use std::io;
use std::path::Path;
use std::sync::Arc;

use fuser::{Config, MountOption, Session, SessionUnmounter};
use netfiles_client::{Client, ShareAccess};
use tokio::runtime::Handle;

use crate::attr::MountOwner;
use crate::filesystem::NetFilesystem;
use crate::kernel_cache::forward_changes;

const FILESYSTEM_NAME: &str = "netfiles";

pub struct MountedShare {
    session: Session<NetFilesystem>,
    unmounter: SessionUnmounter,
}

fn mount_options(access: ShareAccess) -> Config {
    let mut config = Config::default();
    config.mount_options = vec![
        MountOption::FSName(FILESYSTEM_NAME.to_owned()),
        MountOption::Subtype(FILESYSTEM_NAME.to_owned()),
        MountOption::NoDev,
        MountOption::NoSuid,
        MountOption::NoAtime,
        MountOption::DefaultPermissions,
    ];
    if access == ShareAccess::ReadOnly {
        config.mount_options.push(MountOption::RO);
    }
    config
}

impl MountedShare {
    pub fn mount(client: Arc<Client>, mountpoint: &Path) -> io::Result<Self> {
        let runtime = Handle::try_current().map_err(io::Error::other)?;
        let owner = MountOwner::of_this_process()?;
        let options = mount_options(client.access());
        let filesystem = NetFilesystem::new(client.clone(), runtime, owner);
        let mut session = Session::new(filesystem, mountpoint, &options)?;
        forward_changes(&client, session.notifier());
        let unmounter = session.unmount_callable();
        Ok(Self { session, unmounter })
    }

    pub async fn serve_until(self, stop: impl Future<Output = ()>) -> io::Result<()> {
        let Self {
            session,
            mut unmounter,
        } = self;
        let mut running = tokio::task::spawn_blocking(move || session.run());
        tokio::select! {
            finished = &mut running => return finished.map_err(io::Error::other)?,
            () = stop => {}
        }
        unmounter.unmount()?;
        running.await.map_err(io::Error::other)?
    }
}
