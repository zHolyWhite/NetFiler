use std::io::{Read, Seek, SeekFrom};

use netfiles_proto::{
    Data, DirEntry, DirPage, Entry, FileId, FileKind, FsError, FsStats, MAX_DIR_PAGE_ENTRIES,
    MAX_READ_LEN, Reply, Response,
};

use super::{Host, Resolved, fs_error, log_table_error};
use crate::PeerAccess;
use crate::attrs::{attrs_of, shareable_kind};

impl Host {
    pub(super) fn lookup(&self, access: &PeerAccess, parent: FileId, name: &str) -> Response {
        self.names.validate(name)?;
        let parent = self.resolve(access, parent)?;
        self.require_directory(&parent)?;
        let entry = self.entry_at(parent.share, &parent.path.join(name))?;
        Ok(Reply::Entry(entry))
    }

    pub(super) fn get_attr(&self, access: &PeerAccess, file: FileId) -> Response {
        let resolved = self.resolve(access, file)?;
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        Ok(Reply::Attrs(entry.attrs))
    }

    pub(super) fn read_dir(
        &self,
        access: &PeerAccess,
        dir: FileId,
        cursor: Option<String>,
    ) -> Response {
        let resolved = self.resolve(access, dir)?;
        self.require_directory(&resolved)?;
        let names = self.listed_names(&resolved)?;
        let start = cursor.map_or(0, |cursor| {
            names.partition_point(|name| name.as_str() <= cursor.as_str())
        });
        let end = names.len().min(start + MAX_DIR_PAGE_ENTRIES);
        let page = &names[start..end];
        let entries = self.entries_in(&resolved, page)?;
        let next_cursor = (end < names.len()).then(|| page.last().cloned()).flatten();
        Ok(Reply::DirPage(DirPage {
            entries,
            next_cursor,
        }))
    }

    fn entries_in(&self, dir: &Resolved<'_>, names: &[String]) -> Result<Vec<DirEntry>, FsError> {
        let mut found = Vec::with_capacity(names.len());
        for name in names {
            let path = dir.path.join(name);
            match dir.share.dir().symlink_metadata(path.to_fs_path()) {
                Ok(metadata) => {
                    if let Some(kind) = shareable_kind(&metadata) {
                        found.push((name, path, kind, metadata));
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(fs_error(error)),
            }
        }
        let paths: Vec<_> = found.iter().map(|(_, path, _, _)| path.clone()).collect();
        let stored = self
            .files
            .files_at(dir.share.name(), &paths)
            .map_err(log_table_error)?;
        Ok(found
            .into_iter()
            .zip(stored)
            .map(|((name, _, kind, metadata), stored)| DirEntry {
                name: name.clone(),
                entry: Entry {
                    file: stored.id,
                    attrs: attrs_of(kind, &metadata, stored.generation),
                },
            })
            .collect())
    }

    fn listed_names(&self, resolved: &Resolved<'_>) -> Result<Vec<String>, FsError> {
        let mut names = Vec::new();
        for entry in resolved
            .share
            .dir()
            .read_dir(resolved.path.to_fs_path())
            .map_err(fs_error)?
        {
            let entry = entry.map_err(fs_error)?;
            if let Ok(name) = entry.file_name().into_string()
                && self.names.validate(&name).is_ok()
            {
                names.push(name);
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    pub(super) fn read(
        &self,
        access: &PeerAccess,
        file: FileId,
        offset: u64,
        len: u32,
    ) -> Response {
        if len > MAX_READ_LEN {
            return Err(FsError::InvalidArgument);
        }
        let resolved = self.resolve(access, file)?;
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        if entry.attrs.kind == FileKind::Directory {
            return Err(FsError::IsADirectory);
        }
        let mut opened = resolved
            .share
            .dir()
            .open(resolved.path.to_fs_path())
            .map_err(fs_error)?;
        let metadata = opened.metadata().map_err(fs_error)?;
        opened.seek(SeekFrom::Start(offset)).map_err(fs_error)?;
        let mut bytes = Vec::with_capacity(len as usize);
        opened
            .take(u64::from(len))
            .read_to_end(&mut bytes)
            .map_err(fs_error)?;
        Ok(Reply::Data(Data {
            bytes,
            version: attrs_of(FileKind::File, &metadata, entry.attrs.version.generation).version,
        }))
    }

    pub(super) fn stat_fs(&self, access: &PeerAccess, file: FileId) -> Response {
        let resolved = self.resolve(access, file)?;
        let stats = fs4::statvfs(resolved.share.root_path()).map_err(fs_error)?;
        Ok(Reply::FsStats(FsStats {
            total_bytes: stats.total_space(),
            free_bytes: stats.available_space(),
        }))
    }
}
