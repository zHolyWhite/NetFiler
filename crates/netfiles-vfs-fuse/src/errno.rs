use fuser::Errno;
use netfiles_client::{ClientError, FsError};

pub fn errno_of(error: &ClientError) -> Errno {
    match error {
        ClientError::Fs(fs_error) => errno_of_fs(*fs_error),
        ClientError::UnknownInode(_) => Errno::ENOENT,
        other => {
            tracing::warn!(error = %other, "request to host failed");
            Errno::EIO
        }
    }
}

fn errno_of_fs(error: FsError) -> Errno {
    match error {
        FsError::NotFound => Errno::ENOENT,
        FsError::PermissionDenied => Errno::EACCES,
        FsError::NotADirectory => Errno::ENOTDIR,
        FsError::IsADirectory => Errno::EISDIR,
        FsError::InvalidName | FsError::InvalidArgument => Errno::EINVAL,
        FsError::Io => Errno::EIO,
    }
}
