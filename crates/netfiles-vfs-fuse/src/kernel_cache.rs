use std::io::ErrorKind;

use fuser::{INodeNo, Notifier};
use netfiles_client::{Changed, Client};
use tokio::sync::broadcast::error::RecvError;

pub fn forward_changes(client: &Client, notifier: Notifier) {
    let mut changes = client.changes();
    std::thread::spawn(move || {
        loop {
            match changes.blocking_recv() {
                Ok(Changed::Inodes(inodes)) => {
                    for inode in inodes {
                        if !invalidate(&notifier, INodeNo(inode.0)) {
                            return;
                        }
                    }
                }
                Ok(Changed::Everything) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
}

fn invalidate(notifier: &Notifier, inode: INodeNo) -> bool {
    match notifier.inval_inode(inode, 0, 0) {
        Ok(()) => true,
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}
