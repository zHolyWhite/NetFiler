use netfiles_proto::{FileId, Invalidation, InvalidationScope, ShareName};
use tokio::sync::broadcast;

const PENDING_CHANGES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Files {
        share: ShareName,
        invalidations: Vec<Invalidation>,
    },
    Everything,
}

pub struct ChangeFeed(broadcast::Sender<Change>);

impl ChangeFeed {
    pub fn new() -> Self {
        Self(broadcast::channel(PENDING_CHANGES).0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.0.subscribe()
    }

    pub fn publish(&self, change: Change) {
        let _ = self.0.send(change);
    }

    pub fn files(&self, share: &ShareName, changed: &[(FileId, InvalidationScope)]) {
        if changed.is_empty() {
            return;
        }
        let invalidations = changed
            .iter()
            .map(|&(file, scope)| Invalidation { file, scope })
            .collect();
        self.publish(Change::Files {
            share: share.clone(),
            invalidations,
        });
    }
}
