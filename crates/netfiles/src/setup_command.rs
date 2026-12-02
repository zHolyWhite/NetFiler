use std::path::{Path, PathBuf};

use netfiles_identity::NodeKey;
use netfiles_proto::ShareName;

use crate::catalog::{Catalog, Message};
use crate::config::{Config, NodeName};
use crate::config_writer::ConfigWriter;
use crate::paths::ConfigDir;

pub fn init(catalog: &Catalog, name: Option<NodeName>) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let path = config_dir.config_file();
    match Config::load_if_present(&path, catalog)? {
        Some(config) => println!(
            "{}",
            catalog.text(
                Message::InitExisting,
                &[("path", &path.display()), ("name", &config.node.name)]
            )
        ),
        None => create_config(catalog, &path, name)?,
    }
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    println!(
        "{}",
        catalog.text(Message::NodeId, &[("id", &node_key.node_id())])
    );
    println!("{}", catalog.text(Message::InitNext, &[]));
    Ok(())
}

pub fn ensure_config(catalog: &Catalog) -> anyhow::Result<(PathBuf, Config)> {
    let path = ConfigDir::for_current_user()?.config_file();
    if Config::load_if_present(&path, catalog)?.is_none() {
        create_config(catalog, &path, None)?;
    }
    let config = Config::load(&path, catalog)?;
    Ok((path, config))
}

pub fn add_share(catalog: &Catalog, name: ShareName, folder: &Path) -> anyhow::Result<()> {
    let (path, config) = ensure_config(catalog)?;
    if config.share.iter().any(|share| share.name == name) {
        anyhow::bail!(catalog.text(Message::ConfigDuplicateShare, &[("share", &name)]));
    }
    let folder = std::path::absolute(folder)?;
    if !folder.is_dir() {
        anyhow::bail!(catalog.text(Message::ShareNotAFolder, &[("path", &folder.display())]));
    }
    ConfigWriter::at(&path).add_share(&name, &folder)?;
    println!(
        "{}",
        catalog.text(
            Message::ShareAdded,
            &[("share", &name), ("path", &folder.display())]
        )
    );
    Ok(())
}

fn create_config(catalog: &Catalog, path: &Path, name: Option<NodeName>) -> anyhow::Result<()> {
    let name = name.unwrap_or_else(|| NodeName::from_host_name(&host_name()));
    ConfigWriter::at(path).create(&name)?;
    println!(
        "{}",
        catalog.text(
            Message::InitCreated,
            &[("path", &path.display()), ("name", &name)]
        )
    );
    Ok(())
}

fn host_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok())
        .or_else(|| {
            ["/proc/sys/kernel/hostname", "/etc/hostname"]
                .iter()
                .find_map(|file| std::fs::read_to_string(file).ok())
        })
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "node".to_owned())
}
