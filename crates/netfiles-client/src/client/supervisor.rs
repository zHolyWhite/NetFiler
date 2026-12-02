use std::sync::Arc;
use std::time::Duration;

use netfiles_net::RecvStream;
use netfiles_proto::{HostMessage, InvalidationScope, read_frame};

use super::{Changed, Shared};
use crate::link::{LinkState, Session};

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LONGEST_RETRY: Duration = Duration::from_secs(10);

pub(super) async fn supervise(shared: Arc<Shared>, mut session: Session) {
    loop {
        follow(&shared, &mut session.control).await;
        if shared.link.state() == LinkState::Closed {
            return;
        }
        shared.link.lose();
        session
            .connection
            .close(0u32.into(), b"control stream lost");
        tracing::warn!("connection to host lost, reconnecting");
        let Some(resumed) = reconnect(&shared).await else {
            return;
        };
        session = resumed;
        if shared.inodes.file_of(crate::Inode::ROOT) != Some(session.share.root) {
            tracing::warn!("host assigned a new id to the share root");
        }
        shared.metadata.clear();
        shared.link.resume(session.connection.clone());
        let _ = shared.changes.send(Changed::Everything);
        tracing::info!("reconnected to host");
    }
}

async fn follow(shared: &Shared, control: &mut RecvStream) {
    while let Ok(message) = read_frame::<HostMessage>(control).await {
        shared.apply(message);
    }
}

async fn reconnect(shared: &Shared) -> Option<Session> {
    let mut delay = FIRST_RETRY;
    loop {
        tokio::time::sleep(delay).await;
        if shared.link.state() == LinkState::Closed {
            return None;
        }
        match shared.link.reopen().await {
            Ok(session) => return Some(session),
            Err(error) => {
                tracing::debug!(%error, "reconnection failed");
                delay = (delay * 2).min(LONGEST_RETRY);
            }
        }
    }
}

impl Shared {
    fn apply(&self, message: HostMessage) {
        let changed = match message {
            HostMessage::InvalidateAll => {
                self.metadata.clear();
                Changed::Everything
            }
            HostMessage::Invalidate(invalidations) => {
                let mut inodes = Vec::with_capacity(invalidations.len());
                for invalidation in invalidations {
                    self.metadata
                        .invalidate(invalidation.file, invalidation.scope);
                    if invalidation.scope == InvalidationScope::Data
                        && let Some(blocks) = &self.blocks
                    {
                        blocks.forget_file(invalidation.file);
                    }
                    inodes.extend(self.inodes.known_inode(invalidation.file));
                }
                Changed::Inodes(inodes)
            }
        };
        let _ = self.changes.send(changed);
    }
}
