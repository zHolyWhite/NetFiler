mod client;
mod error;
mod inodes;

pub use client::{Client, DirListing, ListedEntry};
pub use error::ClientError;
pub use inodes::Inode;
pub use netfiles_proto::{Attrs, FileKind, FsError, FsStats, NameCase};
