use std::path::PathBuf;

use anyhow::Context;

const APP_DIR_NAME: &str = "netfiles";

pub struct ConfigDir(PathBuf);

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
