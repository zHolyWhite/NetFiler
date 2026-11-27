use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum FsError {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    PermissionDenied,
    #[error("not a directory")]
    NotADirectory,
    #[error("is a directory")]
    IsADirectory,
    #[error("invalid name")]
    InvalidName,
    #[error("invalid argument")]
    InvalidArgument,
    #[error("already exists")]
    AlreadyExists,
    #[error("directory not empty")]
    NotEmpty,
    #[error("no space left on the host")]
    NoSpace,
    #[error("share is read-only for this peer")]
    ReadOnly,
    #[error("file changed on the host since it was last seen")]
    Stale,
    #[error("source and destination are in different shares")]
    CrossDevice,
    #[error("input/output error")]
    Io,
}
