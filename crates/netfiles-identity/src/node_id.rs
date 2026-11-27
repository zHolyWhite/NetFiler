use std::fmt;

use ed25519_dalek::PUBLIC_KEY_LENGTH;
use sha2::{Digest, Sha256};

use crate::base32;

const SYMBOLS_PER_GROUP: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId([u8; 32]);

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
                f.write_str("-")?;
            }
            write!(f, "{symbol}")?;
        }
        Ok(())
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
}
