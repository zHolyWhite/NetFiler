use std::path::PathBuf;

use anyhow::Context;
use netfiles_identity::NodeId;
use netfiles_proto::ShareName;

const APP_DIR_NAME: &str = "netfiles";

pub struct ConfigDir(PathBuf);

pub struct StateDir(PathBuf);

pub struct CacheDir(PathBuf);

impl ConfigDir {
    pub fn for_current_user() -> anyhow::Result<Self> {
        let system_config = dirs::config_dir()
            .context("cannot determine the configuration directory of this system")?;
        Ok(Self(system_config.join(APP_DIR_NAME)))
    }

    pub fn config_file(&self) -> PathBuf {
        self.0.join("config.toml")
    }

    pub fn node_key_file(&self) -> PathBuf {
        self.0.join("node.key")
    }
}

impl StateDir {
    pub fn for_current_user() -> anyhow::Result<Self> {
        let system_data = dirs::data_local_dir()
            .context("cannot determine the local data directory of this system")?;
        Ok(Self(system_data.join(APP_DIR_NAME)))
    }

    pub fn file_table(&self) -> PathBuf {
        self.0.join("files.redb")
    }

    pub fn status_dir(&self) -> PathBuf {
        self.0.join("status")
    }
}

impl CacheDir {
    pub fn for_current_user() -> anyhow::Result<Self> {
        let system_cache =
            dirs::cache_dir().context("cannot determine the cache directory of this system")?;
        Ok(Self(system_cache.join(APP_DIR_NAME)))
    }

    pub fn blocks_of(&self, host: &NodeId, share: &ShareName) -> PathBuf {
        self.0.join(host.to_string()).join(share.as_str())
    }
}
