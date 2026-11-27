use std::fmt;

use serde::{Deserialize, Serialize};

const MAX_SHARE_NAME_LEN: usize = 63;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ShareName(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "share name {0:?} must be 1 to {MAX_SHARE_NAME_LEN} characters of letters, digits, '-' or '_'"
)]
pub struct InvalidShareName(String);

impl ShareName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ShareName {
    type Error = InvalidShareName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || name.len() > MAX_SHARE_NAME_LEN || !name.chars().all(allowed) {
            return Err(InvalidShareName(name));
        }
        Ok(Self(name))
    }
}

impl From<ShareName> for String {
    fn from(name: ShareName) -> Self {
        name.0
    }
}

impl fmt::Display for ShareName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::ShareName;

    #[test]
    fn accepts_simple_names() {
        assert!(ShareName::try_from("storage-1_b".to_string()).is_ok());
    }

    #[test]
    fn rejects_names_that_could_become_paths() {
        for name in ["", ".", "..", "a/b", "a\\b", "with space", &"x".repeat(64)] {
            assert!(ShareName::try_from(name.to_string()).is_err(), "{name:?}");
        }
    }

    #[test]
    fn decoding_validates_the_name() {
        let encoded = postcard::to_stdvec("../etc").unwrap();
        assert!(postcard::from_bytes::<ShareName>(&encoded).is_err());
    }
}
