use std::fmt;
use std::io;
use std::path::Path;

use anyhow::Context;
use serde::Deserialize;

const MAX_NODE_NAME_LEN: usize = 63;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub node: NodeSection,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSection {
    pub name: NodeName,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct NodeName(String);

impl Config {
    pub fn load_if_present(path: &Path) -> anyhow::Result<Option<Self>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()));
            }
        };
        Self::parse(&text)
            .with_context(|| format!("invalid configuration in {}", path.display()))
            .map(Some)
    }

    fn parse(text: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(text)?)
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

impl fmt::Display for NodeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, NodeName};

    #[test]
    fn reads_node_name() {
        let config = Config::parse("[node]\nname = \"laptop\"\n").unwrap();
        assert_eq!(config.node.name, NodeName("laptop".into()));
    }

    #[test]
    fn rejects_unknown_fields() {
        assert!(Config::parse("[node]\nname = \"laptop\"\nnmae = \"x\"\n").is_err());
        assert!(Config::parse("[node]\nname = \"laptop\"\n[relay]\n").is_err());
    }

    #[test]
    fn rejects_missing_node_section() {
        assert!(Config::parse("").is_err());
    }

    #[test]
    fn rejects_invalid_node_names() {
        for name in ["", "with space", "a/b", "laptop.", &"x".repeat(64)] {
            assert!(NodeName::try_from(name.to_string()).is_err(), "{name:?}");
        }
        assert!(NodeName::try_from("debian-01_b".to_string()).is_ok());
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Config::load_if_present(&dir.path().join("config.toml")).unwrap();
        assert!(loaded.is_none());
    }

    #[test]
    fn error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[node]\n").unwrap();
        let error = Config::load_if_present(&path).unwrap_err();
        assert!(error.to_string().contains("config.toml"));
    }
}
