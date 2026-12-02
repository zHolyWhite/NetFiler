use std::fmt;
use std::str::FromStr;

use crate::{IdentityError, base32};

const SECRET_BYTES: usize = 10;

#[derive(Clone, PartialEq, Eq)]
pub struct PairingSecret([u8; SECRET_BYTES]);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a valid pairing secret")]
pub struct InvalidPairingSecret(String);

impl PairingSecret {
    pub fn generate() -> Result<Self, IdentityError> {
        let mut bytes = [0; SECRET_BYTES];
        getrandom::fill(&mut bytes).map_err(IdentityError::Entropy)?;
        Ok(Self(bytes))
    }

    pub fn matches(&self, other: &PairingSecret) -> bool {
        self.0
            .iter()
            .zip(other.0.iter())
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
    }
}

impl fmt::Display for PairingSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&base32::grouped(&base32::encode_unpadded(&self.0)))
    }
}

impl fmt::Debug for PairingSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingSecret(..)")
    }
}

impl FromStr for PairingSecret {
    type Err = InvalidPairingSecret;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        base32::decode_unpadded(&base32::ungrouped(text))
            .and_then(|bytes| <[u8; SECRET_BYTES]>::try_from(bytes).ok())
            .map(Self)
            .ok_or_else(|| InvalidPairingSecret(text.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::PairingSecret;

    #[test]
    fn round_trips_through_its_text_form() {
        let secret = PairingSecret::generate().unwrap();
        let text = secret.to_string();
        assert_eq!(text.len(), 19);
        let parsed: PairingSecret = text.to_lowercase().parse().unwrap();
        assert!(parsed.matches(&secret));
    }

    #[test]
    fn different_secrets_do_not_match() {
        let a = PairingSecret::generate().unwrap();
        let b = PairingSecret::generate().unwrap();
        assert!(!a.matches(&b));
        assert!("ABCD".parse::<PairingSecret>().is_err());
    }
}
