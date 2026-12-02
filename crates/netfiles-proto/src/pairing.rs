use serde::{Deserialize, Serialize};

use crate::{ShareAccess, ShareName};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    pub secret: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairReply {
    Accepted {
        host_name: String,
        shares: Vec<(ShareName, ShareAccess)>,
    },
    Refused,
}
