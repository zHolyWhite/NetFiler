use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use netfiles_identity::NodeId;
use netfiles_proto::ShareName;
use serde::{Deserialize, Deserializer, Serialize};

use crate::byte_size::ByteSize;

use crate::catalog::{Catalog, Message};

const MAX_NODE_NAME_LEN: usize = 63;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub node: NodeSection,
    #[serde(default)]
    pub share: Vec<ShareSection>,
    #[serde(default)]
    pub peer: Vec<PeerSection>,
    #[serde(default)]
    pub mount: Vec<MountSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSection {
    pub name: NodeName,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareSection {
    pub name: ShareName,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerSection {
    pub name: NodeName,
    #[serde(deserialize_with = "node_id")]
    pub id: NodeId,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub access: HashMap<ShareName, AccessLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessLevel {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountSection {
    pub peer: NodeName,
    pub share: ShareName,
    pub path: PathBuf,
    #[serde(default)]
    pub cache_limit: Option<ByteSize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct NodeName(String);

fn node_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<NodeId, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
}

impl Config {
    pub fn load_if_present(path: &Path, catalog: &Catalog) -> anyhow::Result<Option<Self>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                let message = catalog.text(Message::ConfigUnreadable, &[("path", &path.display())]);
                return Err(anyhow::Error::new(error).context(message));
            }
        };
        Self::parse(&text, catalog).map(Some).map_err(|details| {
            let message = catalog.text(
                Message::ConfigInvalid,
                &[("path", &path.display()), ("details", &details)],
            );
            anyhow::anyhow!(message)
        })
    }

    pub fn load(path: &Path, catalog: &Catalog) -> anyhow::Result<Self> {
        Self::load_if_present(path, catalog)?.ok_or_else(|| {
            anyhow::anyhow!(catalog.text(Message::ConfigMissing, &[("path", &path.display())]))
        })
    }

    pub fn peer_named(&self, name: &NodeName) -> Option<&PeerSection> {
        self.peer.iter().find(|peer| &peer.name == name)
    }

    pub fn peer_with_id(&self, id: &NodeId) -> Option<&PeerSection> {
        self.peer.iter().find(|peer| &peer.id == id)
    }

    pub fn unused_peer_name(&self, wanted: &NodeName) -> NodeName {
        (1..)
            .map(|attempt| match attempt {
                1 => wanted.clone(),
                n => NodeName(format!("{}-{n}", wanted.0)),
            })
            .find(|name| self.peer_named(name).is_none())
            .unwrap_or_else(|| wanted.clone())
    }

    fn parse(text: &str, catalog: &Catalog) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        config.validate(catalog)?;
        Ok(config)
    }

    fn validate(&self, catalog: &Catalog) -> Result<(), String> {
        let mut shares = HashSet::new();
        for share in &self.share {
            if !shares.insert(&share.name) {
                return Err(catalog.text(Message::ConfigDuplicateShare, &[("share", &share.name)]));
            }
        }
        let mut peer_names = HashSet::new();
        let mut peer_ids: HashMap<NodeId, &NodeName> = HashMap::new();
        for peer in &self.peer {
            if !peer_names.insert(&peer.name) {
                return Err(catalog.text(Message::ConfigDuplicatePeer, &[("peer", &peer.name)]));
            }
            if let Some(first) = peer_ids.insert(peer.id, &peer.name) {
                return Err(catalog.text(
                    Message::ConfigDuplicatePeerId,
                    &[("first", first), ("second", &peer.name)],
                ));
            }
            if let Some(unknown) = peer.access.keys().find(|share| !shares.contains(share)) {
                return Err(catalog.text(
                    Message::ConfigUnknownAccessShare,
                    &[("peer", &peer.name), ("share", unknown)],
                ));
            }
        }
        if let Some(orphan) = self.mount.iter().find(|m| !peer_names.contains(&m.peer)) {
            return Err(catalog.text(
                Message::ConfigUnknownMountPeer,
                &[("share", &orphan.share), ("peer", &orphan.peer)],
            ));
        }
        Ok(())
    }
}

impl TryFrom<String> for NodeName {
    type Error = String;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || name.len() > MAX_NODE_NAME_LEN || !name.chars().all(allowed) {
            return Err(format!(
                "node name {name:?} must be 1 to {MAX_NODE_NAME_LEN} characters of letters, digits, '-' or '_'"
            ));
        }
        Ok(Self(name))
    }
}

impl NodeName {
    pub fn from_host_name(host_name: &str) -> Self {
        let cleaned: String = host_name
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(MAX_NODE_NAME_LEN)
            .collect();
        Self::try_from(cleaned).unwrap_or_else(|_| Self("node".to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NodeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{AccessLevel, Config, NodeName};
    use crate::catalog::Catalog;
    use crate::language::Language;

    const PEER_ID: &str = "PLJP-ESY6-DME5-XS7Q-XOOK-ZA7O-4B7V-MKXJ-XBME-GACW-4R6H-GTWT-ONDQ";
    const OTHER_ID: &str = "AYC3-7C5U-CICK-EA4K-LIDQ-BLD3-THJY-PTC3-YQRS-6IB7-CYXM-K5HY-XDEQ";

    fn parse(text: &str) -> Result<Config, String> {
        Config::parse(text, &Catalog::for_language(Language::English).unwrap())
    }

    fn host_config(peers: &str) -> String {
        format!(
            "[node]\nname = \"laptop\"\n\n[[share]]\nname = \"storage\"\npath = 'C:\\NetFiles'\n\n{peers}"
        )
    }

    #[test]
    fn reads_node_name() {
        let config = parse("[node]\nname = \"laptop\"\n").unwrap();
        assert_eq!(config.node.name, NodeName("laptop".into()));
    }

    #[test]
    fn reads_the_host_example_from_the_design() {
        let config = parse(&host_config(&format!(
            "[[peer]]\nname = \"debian\"\nid = \"{PEER_ID}\"\naccess = {{ storage = \"read-write\" }}\n"
        )))
        .unwrap();
        assert_eq!(config.share[0].name.as_str(), "storage");
        let peer = &config.peer[0];
        assert_eq!(peer.id.to_string(), PEER_ID);
        assert_eq!(peer.access.values().next(), Some(&AccessLevel::ReadWrite));
    }

    #[test]
    fn reads_the_client_example_from_the_design() {
        let config = parse(&format!(
            "[node]\nname = \"debian\"\n\n[[peer]]\nname = \"laptop\"\nid = \"{PEER_ID}\"\naddress = \"192.168.1.20:7443\"\n\n[[mount]]\npeer = \"laptop\"\nshare = \"storage\"\npath = \"/mnt/net\"\n"
        ))
        .unwrap();
        assert_eq!(config.peer[0].address.as_deref(), Some("192.168.1.20:7443"));
        assert_eq!(config.mount[0].peer, NodeName("laptop".into()));
    }

    #[test]
    fn reads_the_cache_limit_of_a_mount() {
        let config = parse(&format!(
            "[node]
name = \"debian\"
[[peer]]
name = \"laptop\"
id = \"{PEER_ID}\"
[[mount]]
peer = \"laptop\"
share = \"storage\"
path = \"/mnt/net\"
cache_limit = \"5GiB\"
"
        ))
        .unwrap();
        assert_eq!(
            config.mount[0].cache_limit.map(|limit| limit.0),
            Some(5 << 30)
        );
    }

    #[test]
    fn picks_a_free_peer_name() {
        let config = parse(&host_config(&format!(
            "[[peer]]
name = \"debian\"
id = \"{PEER_ID}\"
"
        )))
        .unwrap();
        let wanted = NodeName("debian".into());
        assert_eq!(config.unused_peer_name(&wanted).to_string(), "debian-2");
        assert_eq!(
            NodeName::from_host_name("My PC.local").to_string(),
            "my-pc-local"
        );
    }

    #[test]
    fn rejects_unknown_fields_and_sections() {
        assert!(parse("[node]\nname = \"laptop\"\nnmae = \"x\"\n").is_err());
        assert!(parse("[node]\nname = \"laptop\"\n[relay]\n").is_err());
    }

    #[test]
    fn rejects_missing_node_section() {
        assert!(parse("").is_err());
    }

    #[test]
    fn rejects_invalid_node_names_and_ids() {
        for name in ["", "with space", "a/b", "laptop.", &"x".repeat(64)] {
            assert!(NodeName::try_from(name.to_string()).is_err(), "{name:?}");
        }
        let bad_id = host_config("[[peer]]\nname = \"debian\"\nid = \"NOT-AN-ID\"\n");
        assert!(parse(&bad_id).is_err());
    }

    #[test]
    fn rejects_access_to_shares_that_do_not_exist() {
        let error = parse(&host_config(&format!(
            "[[peer]]\nname = \"debian\"\nid = \"{PEER_ID}\"\naccess = {{ storge = \"read-only\" }}\n"
        )))
        .unwrap_err();
        assert!(error.contains("storge"), "{error}");
    }

    #[test]
    fn rejects_duplicate_peers_and_ids() {
        let twice = format!(
            "[[peer]]\nname = \"a\"\nid = \"{PEER_ID}\"\n[[peer]]\nname = \"b\"\nid = \"{PEER_ID}\"\n"
        );
        assert!(parse(&host_config(&twice)).is_err());
        let same_name = format!(
            "[[peer]]\nname = \"a\"\nid = \"{PEER_ID}\"\n[[peer]]\nname = \"a\"\nid = \"{OTHER_ID}\"\n"
        );
        assert!(parse(&host_config(&same_name)).is_err());
    }

    #[test]
    fn rejects_mounts_of_unknown_peers() {
        let config = "[node]\nname = \"debian\"\n[[mount]]\npeer = \"laptop\"\nshare = \"storage\"\npath = \"/mnt/net\"\n";
        assert!(parse(config).is_err());
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::for_language(Language::English).unwrap();
        let loaded = Config::load_if_present(&dir.path().join("config.toml"), &catalog).unwrap();
        assert!(loaded.is_none());
    }

    #[test]
    fn error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[node]\n").unwrap();
        let catalog = Catalog::for_language(Language::English).unwrap();
        let error = Config::load_if_present(&path, &catalog).unwrap_err();
        assert!(error.to_string().contains("config.toml"));
    }
}
