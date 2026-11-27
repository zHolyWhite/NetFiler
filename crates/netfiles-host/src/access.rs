use std::collections::HashMap;

use netfiles_proto::{FsError, ShareAccess, ShareName};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerAccess(HashMap<ShareName, ShareAccess>);

impl PeerAccess {
    pub fn new(shares: HashMap<ShareName, ShareAccess>) -> Self {
        Self(shares)
    }

    pub fn level(&self, share: &ShareName) -> Option<ShareAccess> {
        self.0.get(share).copied()
    }

    pub fn require_read(&self, share: &ShareName) -> Result<(), FsError> {
        self.level(share)
            .map(|_| ())
            .ok_or(FsError::PermissionDenied)
    }

    pub fn require_write(&self, share: &ShareName) -> Result<(), FsError> {
        match self.level(share) {
            Some(ShareAccess::ReadWrite) => Ok(()),
            Some(ShareAccess::ReadOnly) => Err(FsError::ReadOnly),
            None => Err(FsError::PermissionDenied),
        }
    }
}
