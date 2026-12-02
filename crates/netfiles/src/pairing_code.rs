use std::fmt;
use std::str::FromStr;

use netfiles_identity::{NodeId, PairingSecret};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub host: NodeId,
    pub address: String,
    pub secret: PairingSecret,
}

impl fmt::Display for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}/{}", self.host, self.address, self.secret)
    }
}

impl FromStr for PairingCode {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("{text:?} is not a pairing code; copy it from netfiles pair");
        let (host, rest) = text.trim().split_once('@').ok_or_else(invalid)?;
        let (address, secret) = rest.rsplit_once('/').ok_or_else(invalid)?;
        if address.is_empty() {
            return Err(invalid());
        }
        Ok(Self {
            host: host.parse().map_err(|_| invalid())?,
            address: address.to_owned(),
            secret: secret.parse().map_err(|_| invalid())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use netfiles_identity::PairingSecret;

    use super::PairingCode;

    const HOST_ID: &str = "PLJP-ESY6-DME5-XS7Q-XOOK-ZA7O-4B7V-MKXJ-XBME-GACW-4R6H-GTWT-ONDQ";

    #[test]
    fn round_trips() {
        let code = PairingCode {
            host: HOST_ID.parse().unwrap(),
            address: "192.168.1.20:7443".into(),
            secret: PairingSecret::generate().unwrap(),
        };
        let parsed: PairingCode = code.to_string().parse().unwrap();
        assert_eq!(parsed.host, code.host);
        assert_eq!(parsed.address, code.address);
        assert!(parsed.secret.matches(&code.secret));
    }

    #[test]
    fn rejects_incomplete_codes() {
        for text in ["", "abc", &format!("{HOST_ID}@/ABCD"), "x@1.2.3.4:1/ABCD"] {
            assert!(text.parse::<PairingCode>().is_err(), "{text}");
        }
    }
}
