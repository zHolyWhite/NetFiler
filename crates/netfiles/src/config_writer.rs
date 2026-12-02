use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use netfiles_identity::NodeId;
use netfiles_proto::ShareName;
use serde::Serialize;

use crate::config::{AccessLevel, NodeName};

#[derive(Serialize)]
struct NodeEntry<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct ShareEntry<'a> {
    name: &'a str,
    path: &'a Path,
}

#[derive(Serialize)]
struct PeerEntry<'a> {
    name: &'a str,
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<&'a str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    access: BTreeMap<&'a str, AccessLevel>,
}

#[derive(Serialize)]
struct MountEntry<'a> {
    peer: &'a str,
    share: &'a str,
    path: &'a Path,
}

pub struct NewPeer<'a> {
    pub name: &'a NodeName,
    pub id: NodeId,
    pub address: Option<&'a str>,
    pub access: &'a [(ShareName, AccessLevel)],
}

pub struct ConfigWriter(PathBuf);

impl ConfigWriter {
    pub fn at(path: &Path) -> Self {
        Self(path.to_path_buf())
    }

    pub fn create(&self, node: &NodeName) -> anyhow::Result<()> {
        if let Some(parent) = self.0.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        let entry = NodeEntry {
            name: node.as_str(),
        };
        let mut text = String::from("[node]\n");
        text.push_str(&toml::to_string(&entry)?);
        std::fs::write(&self.0, text).with_context(|| format!("cannot write {}", self.0.display()))
    }

    pub fn add_share(&self, name: &ShareName, path: &Path) -> anyhow::Result<()> {
        self.append(
            "share",
            &ShareEntry {
                name: name.as_str(),
                path,
            },
        )
    }

    pub fn add_peer(&self, peer: &NewPeer<'_>) -> anyhow::Result<()> {
        let access = peer
            .access
            .iter()
            .map(|(share, level)| (share.as_str(), *level))
            .collect();
        self.append(
            "peer",
            &PeerEntry {
                name: peer.name.as_str(),
                id: peer.id.to_string(),
                address: peer.address,
                access,
            },
        )
    }

    pub fn add_mount(&self, peer: &NodeName, share: &ShareName, path: &Path) -> anyhow::Result<()> {
        self.append(
            "mount",
            &MountEntry {
                peer: peer.as_str(),
                share: share.as_str(),
                path,
            },
        )
    }

    fn append(&self, section: &str, entry: &impl Serialize) -> anyhow::Result<()> {
        let table = BTreeMap::from([(section, [entry])]);
        let text = toml::to_string(&table)?;
        let existing = std::fs::read_to_string(&self.0).unwrap_or_default();
        let separator = if existing.is_empty() || existing.ends_with("\n\n") {
            ""
        } else if existing.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.0)
            .with_context(|| format!("cannot open {}", self.0.display()))?;
        write!(file, "{separator}{text}")
            .with_context(|| format!("cannot write {}", self.0.display()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use netfiles_proto::ShareName;

    use super::{ConfigWriter, NewPeer};
    use crate::catalog::Catalog;
    use crate::config::{AccessLevel, Config, NodeName};
    use crate::language::Language;

    const PEER_ID: &str = "PLJP-ESY6-DME5-XS7Q-XOOK-ZA7O-4B7V-MKXJ-XBME-GACW-4R6H-GTWT-ONDQ";

    #[test]
    fn written_sections_load_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("netfiles").join("config.toml");
        let writer = ConfigWriter::at(&path);
        let node = NodeName::try_from("laptop".to_string()).unwrap();
        let share = ShareName::try_from("storage".to_string()).unwrap();
        let peer = NodeName::try_from("debian".to_string()).unwrap();
        writer.create(&node).unwrap();
        writer
            .add_share(&share, Path::new("C:\\Net Files\\o'brien"))
            .unwrap();
        writer
            .add_peer(&NewPeer {
                name: &peer,
                id: PEER_ID.parse().unwrap(),
                address: Some("192.168.1.20:7443"),
                access: &[(share.clone(), AccessLevel::ReadWrite)],
            })
            .unwrap();
        writer
            .add_mount(&peer, &share, Path::new("/mnt/net"))
            .unwrap();
        let catalog = Catalog::for_language(Language::English).unwrap();
        let config = Config::load(&path, &catalog).unwrap();
        assert_eq!(config.node.name, node);
        assert_eq!(config.share[0].path, Path::new("C:\\Net Files\\o'brien"));
        assert_eq!(
            config.peer[0].access.get(&share),
            Some(&AccessLevel::ReadWrite)
        );
        assert_eq!(config.mount[0].path, Path::new("/mnt/net"));
    }
}
