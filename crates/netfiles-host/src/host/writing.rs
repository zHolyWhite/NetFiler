use std::io::{Seek, SeekFrom, Write};

use cap_std::fs::OpenOptions;
use netfiles_proto::{
    AttrChanges, Attrs, Entry, FileId, FileKind, FileVersion, FsError, InvalidationScope,
    MAX_WRITE_LEN, Reply, Response, UnixMode,
};

use super::{Host, Resolved, fs_error, log_table_error};
use crate::PeerAccess;
use crate::attrs::shareable_kind;
use crate::modes::{new_dir_builder, new_file_options, set_mode};
use crate::mtime::set_mtime;

impl Host {
    pub(super) fn write(
        &self,
        access: &PeerAccess,
        file: FileId,
        offset: u64,
        bytes: &[u8],
        expected: FileVersion,
    ) -> Response {
        if bytes.len() > MAX_WRITE_LEN as usize {
            return Err(FsError::InvalidArgument);
        }
        let target = self.resolve_writable(access, file)?;
        let _held = self.locks.hold(file);
        let current = self.regular_file(&target)?;
        require_version(&current, expected)?;
        let mut opened = open_for_writing(&target)?;
        opened.seek(SeekFrom::Start(offset)).map_err(fs_error)?;
        opened.write_all(bytes).map_err(fs_error)?;
        drop(opened);
        let version = self.after_data_change(&target, file)?.version;
        self.announce(&target, &[(file, InvalidationScope::Data)]);
        Ok(Reply::Written(version))
    }

    pub(super) fn create(
        &self,
        access: &PeerAccess,
        parent: FileId,
        name: &str,
        mode: UnixMode,
    ) -> Response {
        let child = self.child_of(access, parent, name)?;
        child
            .share
            .dir()
            .open_with(child.path.to_fs_path(), &new_file_options(mode))
            .map_err(|error| creation_error(&child, error))?;
        self.announce(&child, &[(parent, InvalidationScope::Children)]);
        Ok(Reply::Entry(self.entry_at(child.share, &child.path)?))
    }

    pub(super) fn mkdir(
        &self,
        access: &PeerAccess,
        parent: FileId,
        name: &str,
        mode: UnixMode,
    ) -> Response {
        let child = self.child_of(access, parent, name)?;
        child
            .share
            .dir()
            .create_dir_with(child.path.to_fs_path(), &new_dir_builder(mode))
            .map_err(fs_error)?;
        self.announce(&child, &[(parent, InvalidationScope::Children)]);
        Ok(Reply::Entry(self.entry_at(child.share, &child.path)?))
    }

    pub(super) fn unlink(&self, access: &PeerAccess, parent: FileId, name: &str) -> Response {
        let child = self.child_of(access, parent, name)?;
        let removed = self.regular_file(&child)?;
        child
            .share
            .dir()
            .remove_file(child.path.to_fs_path())
            .map_err(fs_error)?;
        self.announce(
            &child,
            &[
                (parent, InvalidationScope::Children),
                (removed.file, InvalidationScope::Data),
            ],
        );
        self.forget(&child)
    }

    pub(super) fn rmdir(&self, access: &PeerAccess, parent: FileId, name: &str) -> Response {
        let child = self.child_of(access, parent, name)?;
        let entry = self.entry_at(child.share, &child.path)?;
        if entry.attrs.kind != FileKind::Directory {
            return Err(FsError::NotADirectory);
        }
        child
            .share
            .dir()
            .remove_dir(child.path.to_fs_path())
            .map_err(fs_error)?;
        self.announce(
            &child,
            &[
                (parent, InvalidationScope::Children),
                (entry.file, InvalidationScope::Data),
            ],
        );
        self.forget(&child)
    }

    pub(super) fn rename(
        &self,
        access: &PeerAccess,
        (from_parent, from_name): (FileId, &str),
        (to_parent, to_name): (FileId, &str),
    ) -> Response {
        let source = self.child_of(access, from_parent, from_name)?;
        let target = self.child_of(access, to_parent, to_name)?;
        if source.share.name() != target.share.name() {
            return Err(FsError::CrossDevice);
        }
        let moved = self.entry_at(source.share, &source.path)?;
        require_replaceable(&target)?;
        source
            .share
            .dir()
            .rename(
                source.path.to_fs_path(),
                target.share.dir(),
                target.path.to_fs_path(),
            )
            .map_err(fs_error)?;
        self.files
            .rename(source.share.name(), &source.path, &target.path)
            .map_err(log_table_error)?;
        self.announce(
            &source,
            &[
                (from_parent, InvalidationScope::Children),
                (to_parent, InvalidationScope::Children),
                (moved.file, InvalidationScope::Attrs),
            ],
        );
        Ok(Reply::Done)
    }

    pub(super) fn set_attr(
        &self,
        access: &PeerAccess,
        file: FileId,
        changes: AttrChanges,
        expected: FileVersion,
    ) -> Response {
        let target = self.resolve_writable(access, file)?;
        let _held = self.locks.hold(file);
        let current = self.entry_at(target.share, &target.path)?;
        if let Some(size) = changes.size {
            if current.attrs.kind == FileKind::Directory {
                return Err(FsError::IsADirectory);
            }
            require_version(&current, expected)?;
            open_for_writing(&target)?.set_len(size).map_err(fs_error)?;
        }
        let path = target.path.to_fs_path();
        if let Some(mode) = changes.mode {
            set_mode(target.share.dir(), &path, mode).map_err(fs_error)?;
        }
        if let Some(mtime) = changes.mtime {
            set_mtime(target.share.dir(), &path, mtime).map_err(fs_error)?;
        }
        let (attrs, scope) = match changes.size {
            Some(_) => (
                self.after_data_change(&target, file)?,
                InvalidationScope::Data,
            ),
            None => (
                self.entry_at(target.share, &target.path)?.attrs,
                InvalidationScope::Attrs,
            ),
        };
        self.announce(&target, &[(file, scope)]);
        Ok(Reply::Attrs(attrs))
    }

    pub(super) fn fsync(&self, access: &PeerAccess, file: FileId) -> Response {
        let target = self.resolve_writable(access, file)?;
        self.regular_file(&target)?;
        open_for_writing(&target)?.sync_data().map_err(fs_error)?;
        Ok(Reply::Done)
    }

    fn regular_file(&self, resolved: &Resolved<'_>) -> Result<Entry, FsError> {
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        match entry.attrs.kind {
            FileKind::File => Ok(entry),
            FileKind::Directory => Err(FsError::IsADirectory),
        }
    }

    fn after_data_change(&self, target: &Resolved<'_>, file: FileId) -> Result<Attrs, FsError> {
        self.files.bump_generation(file).map_err(log_table_error)?;
        Ok(self.entry_at(target.share, &target.path)?.attrs)
    }

    fn announce(&self, changed: &Resolved<'_>, files: &[(FileId, InvalidationScope)]) {
        self.changes.files(changed.share.name(), files);
    }

    fn forget(&self, removed: &Resolved<'_>) -> Response {
        self.files
            .forget(removed.share.name(), &removed.path)
            .map_err(log_table_error)?;
        Ok(Reply::Done)
    }
}

fn require_version(current: &Entry, expected: FileVersion) -> Result<(), FsError> {
    if current.attrs.version == expected {
        Ok(())
    } else {
        Err(FsError::Stale)
    }
}

fn require_replaceable(target: &Resolved<'_>) -> Result<(), FsError> {
    match target
        .share
        .dir()
        .symlink_metadata(target.path.to_fs_path())
    {
        Ok(metadata) if shareable_kind(&metadata).is_none() => Err(FsError::PermissionDenied),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(fs_error(error)),
    }
}

fn creation_error(child: &Resolved<'_>, error: std::io::Error) -> FsError {
    let taken = error.kind() == std::io::ErrorKind::PermissionDenied
        && child
            .share
            .dir()
            .symlink_metadata(child.path.to_fs_path())
            .is_ok();
    if taken {
        FsError::AlreadyExists
    } else {
        fs_error(error)
    }
}

fn open_for_writing(target: &Resolved<'_>) -> Result<cap_std::fs::File, FsError> {
    let mut options = OpenOptions::new();
    options.write(true);
    target
        .share
        .dir()
        .open_with(target.path.to_fs_path(), &options)
        .map_err(fs_error)
}
