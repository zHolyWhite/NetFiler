use std::io;
use std::path::PathBuf;

use netfiles_proto::ShareName;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("cannot open share {name} at {path}")]
    OpenShare {
        name: ShareName,
        path: PathBuf,
        source: io::Error,
    },
    #[error("share {0} is configured twice")]
    DuplicateShare(ShareName),
    #[error("cannot open file table at {path}")]
    OpenFileTable {
        path: PathBuf,
        source: redb::DatabaseError,
    },
    #[error("cannot create directory {path}")]
    CreateStateDir { path: PathBuf, source: io::Error },
    #[error("file table operation failed")]
    FileTable(#[from] FileTableError),
    #[error("cannot watch share {share} for local changes")]
    Watch {
        share: ShareName,
        source: notify::Error,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum FileTableError {
    #[error(transparent)]
    Transaction(#[from] redb::TransactionError),
    #[error(transparent)]
    Table(#[from] redb::TableError),
    #[error(transparent)]
    Storage(#[from] redb::StorageError),
    #[error(transparent)]
    Commit(#[from] redb::CommitError),
}
