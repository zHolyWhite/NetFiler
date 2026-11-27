use std::io;

use netfiles_proto::FsError;

pub fn to_fs_error(error: &io::Error) -> FsError {
    match error.kind() {
        io::ErrorKind::NotFound => FsError::NotFound,
        io::ErrorKind::PermissionDenied => FsError::PermissionDenied,
        io::ErrorKind::NotADirectory => FsError::NotADirectory,
        io::ErrorKind::IsADirectory => FsError::IsADirectory,
        io::ErrorKind::InvalidFilename => FsError::InvalidName,
        io::ErrorKind::InvalidInput => FsError::InvalidArgument,
        io::ErrorKind::AlreadyExists => FsError::AlreadyExists,
        io::ErrorKind::DirectoryNotEmpty => FsError::NotEmpty,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded | io::ErrorKind::FileTooLarge => {
            FsError::NoSpace
        }
        io::ErrorKind::ReadOnlyFilesystem => FsError::ReadOnly,
        io::ErrorKind::CrossesDevices => FsError::CrossDevice,
        _ => {
            tracing::warn!(%error, "file operation failed");
            FsError::Io
        }
    }
}
