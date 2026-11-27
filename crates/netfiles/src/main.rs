mod config;
mod paths;

use netfiles_identity::NodeKey;

use crate::config::Config;
use crate::paths::ConfigDir;

fn main() -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load_if_present(&config_dir.config_file())?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    if let Some(config) = config {
        println!("{}", config.node.name);
    }
    println!("{}", node_key.node_id());
    Ok(())
}
