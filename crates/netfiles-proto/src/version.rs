use std::fmt;

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion(2);
pub const ALPN: &[u8] = b"netfiles/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolVersion(pub u32);

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
