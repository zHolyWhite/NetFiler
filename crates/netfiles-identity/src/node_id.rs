use std::fmt;
use std::str::FromStr;

use ed25519_dalek::PUBLIC_KEY_LENGTH;
use sha2::{Digest, Sha256};

use crate::base32;

const SYMBOLS_PER_GROUP: usize = 4;
const GROUP_SEPARATOR: char = '-';

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId([u8; 32]);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a valid node ID")]
pub struct InvalidNodeId(String);

impl NodeId {
    pub fn from_public_key(key: &[u8; PUBLIC_KEY_LENGTH]) -> Self {
        Self(Sha256::digest(key).into())
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let encoded = base32::encode_unpadded(&self.0);
        for (index, symbol) in encoded.chars().enumerate() {
            if index > 0 && index % SYMBOLS_PER_GROUP == 0 {
                write!(f, "{GROUP_SEPARATOR}")?;
            }
            write!(f, "{symbol}")?;
        }
        Ok(())
    }
}

impl FromStr for NodeId {
    type Err = InvalidNodeId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let symbols: String = text
            .trim()
            .chars()
            .filter(|c| *c != GROUP_SEPARATOR)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        base32::decode_unpadded(&symbols)
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
            .map(Self)
            .ok_or_else(|| InvalidNodeId(text.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::NodeId;

    #[test]
    fn displays_thirteen_groups_of_four_symbols() {
        let shown = NodeId([0; 32]).to_string();
        let groups: Vec<&str> = shown.split('-').collect();
        assert_eq!(groups.len(), 13);
        assert!(groups.iter().all(|group| group == &"AAAA"));
    }

    #[test]
    fn display_is_grouped_base32_of_the_bytes() {
        let mut bytes = [0; 32];
        bytes[..6].copy_from_slice(b"foobar");
        assert!(NodeId(bytes).to_string().starts_with("MZXW-6YTB-OIAA-"));
    }

    #[test]
    fn parses_what_it_displays_in_any_case_and_grouping() {
        let mut bytes = [0; 32];
        bytes[..6].copy_from_slice(b"foobar");
        bytes[31] = 0xF0;
        let id = NodeId(bytes);
        let shown = id.to_string();
        assert_eq!(shown.parse::<NodeId>().unwrap(), id);
        assert_eq!(shown.to_lowercase().parse::<NodeId>().unwrap(), id);
        assert_eq!(shown.replace('-', "").parse::<NodeId>().unwrap(), id);
    }

    #[test]
    fn rejects_wrong_lengths_and_symbols() {
        let shown = NodeId([7; 32]).to_string();
        assert!(shown[..shown.len() - 1].parse::<NodeId>().is_err());
        assert!(format!("{shown}A").parse::<NodeId>().is_err());
        let mut unknown_symbol = shown.clone();
        unknown_symbol.replace_range(0..1, "1");
        assert!(unknown_symbol.parse::<NodeId>().is_err());
        assert!("".parse::<NodeId>().is_err());
    }
}
