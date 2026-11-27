use std::collections::HashMap;

use netfiles_proto::{FsError, ShareName};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerAccess(HashMap<ShareName, Access>);

impl PeerAccess {
    pub fn new(shares: HashMap<ShareName, Access>) -> Self {
        Self(shares)
    }

    pub fn can_read(&self, share: &ShareName) -> bool {
        self.0.contains_key(share)
    }

    pub fn require_read(&self, share: &ShareName) -> Result<(), FsError> {
        if self.can_read(share) {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }
}
