use netfiles_identity::NodeKey;

use crate::catalog::{Catalog, Message};
use crate::config::Config;
use crate::paths::ConfigDir;

pub fn run(catalog: &Catalog) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load_if_present(&config_dir.config_file(), catalog)?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    if let Some(config) = config {
        println!(
            "{}",
            catalog.text(Message::NodeName, &[("name", &config.node.name)])
        );
    }
    println!(
        "{}",
        catalog.text(Message::NodeId, &[("id", &node_key.node_id())])
    );
    Ok(())
}
