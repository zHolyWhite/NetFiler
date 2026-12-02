use std::io;
use std::path::PathBuf;

use netfiles_proto::{FrameError, FsError, ProtocolVersion, ShareName};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("host answered: {0}")]
    Fs(#[from] FsError),
    #[error(transparent)]
    Net(#[from] netfiles_net::NetError),
    #[error("connection to host lost")]
    ConnectionLost(#[from] netfiles_net::ConnectionError),
    #[error("cannot exchange messages with host")]
    Frame(#[from] FrameError),
    #[error("host speaks protocol version {host}, this node speaks {ours}")]
    VersionMismatch {
        ours: ProtocolVersion,
        host: ProtocolVersion,
    },
    #[error("host does not offer share {0} to this node")]
    ShareNotOffered(ShareName),
    #[error("host sent a reply that does not match the request")]
    UnexpectedReply,
    #[error("inode {0} is not known")]
    UnknownInode(u64),
    #[error("host is not reachable")]
    Offline,
    #[error("host did not answer in time")]
    TimedOut,
    #[error("cannot use the block cache at {path}")]
    Cache { path: PathBuf, source: io::Error },
}
