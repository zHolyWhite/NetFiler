use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};

use netfiles_identity::NodeId;

#[derive(Debug, Clone, Default)]
pub struct KnownPeers(Arc<RwLock<HashSet<NodeId>>>);

impl KnownPeers {
    pub fn new(peers: HashSet<NodeId>) -> Self {
        Self(Arc::new(RwLock::new(peers)))
    }

    pub fn replace(&self, peers: HashSet<NodeId>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = peers;
    }

    pub fn contains(&self, peer: &NodeId) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(peer)
    }
}
