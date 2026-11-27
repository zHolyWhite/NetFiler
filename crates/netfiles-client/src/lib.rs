mod client;
mod error;
mod inodes;
mod versions;

pub use client::{Client, DirListing, ListedEntry};
pub use error::ClientError;
pub use inodes::Inode;
pub use netfiles_proto::{
    AttrChanges, Attrs, FileKind, FileVersion, FsError, FsStats, NameCase, ShareAccess, TimeChange,
    UnixMode,
};
