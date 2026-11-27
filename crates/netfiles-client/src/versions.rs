use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use netfiles_proto::FileVersion;
use tokio::sync::OwnedMutexGuard;

use crate::Inode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KnownVersion {
    #[default]
    Unknown,
    Known(FileVersion),
    Stale,
}

#[derive(Default)]
pub struct WriteVersions(Mutex<HashMap<Inode, Arc<tokio::sync::Mutex<KnownVersion>>>>);

pub type HeldVersion = OwnedMutexGuard<KnownVersion>;

impl WriteVersions {
    pub async fn hold(&self, inode: Inode) -> HeldVersion {
        let slot = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(inode)
            .or_default()
            .clone();
        slot.lock_owned().await
    }
}

#[cfg(test)]
mod tests {
    use netfiles_proto::FileVersion;

    use super::{KnownVersion, WriteVersions};
    use crate::Inode;

    #[tokio::test]
    async fn keeps_one_version_per_inode() {
        let versions = WriteVersions::default();
        let version = FileVersion {
            mtime_ns: 1,
            size: 2,
            generation: 3,
        };
        *versions.hold(Inode(5)).await = KnownVersion::Known(version);
        assert_eq!(*versions.hold(Inode(5)).await, KnownVersion::Known(version));
        assert_eq!(*versions.hold(Inode(6)).await, KnownVersion::Unknown);
    }
}
