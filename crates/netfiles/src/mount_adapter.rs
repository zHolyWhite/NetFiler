#[cfg(target_os = "linux")]
mod fuse {
    use std::path::Path;
    use std::sync::Arc;

    use netfiles_client::Client;
    use netfiles_vfs_fuse::MountedShare;

    pub async fn serve(
        client: Arc<Client>,
        mountpoint: &Path,
        on_mounted: impl FnOnce(),
        stop: impl Future<Output = ()>,
    ) -> anyhow::Result<()> {
        let mounted = MountedShare::mount(client, mountpoint)?;
        on_mounted();
        mounted.serve_until(stop).await?;
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod unsupported {
    use std::io;
    use std::path::Path;
    use std::sync::Arc;

    use netfiles_client::Client;

    pub async fn serve(
        _client: Arc<Client>,
        _mountpoint: &Path,
        _on_mounted: impl FnOnce(),
        _stop: impl Future<Output = ()>,
    ) -> anyhow::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported).into())
    }
}

use crate::catalog::{Catalog, Message};

#[cfg(target_os = "linux")]
pub use fuse::serve;
#[cfg(not(target_os = "linux"))]
pub use unsupported::serve;

pub fn ensure_supported(catalog: &Catalog) -> anyhow::Result<()> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        anyhow::bail!(catalog.text(Message::MountUnsupportedSystem, &[]))
    }
}
