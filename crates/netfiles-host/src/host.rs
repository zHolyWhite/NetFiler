use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use netfiles_identity::NodeId;
use netfiles_proto::{
    Data, DirEntry, DirPage, Entry, FileId, FileKind, FsError, FsStats, Hello, HelloReply,
    MAX_DIR_PAGE_ENTRIES, MAX_READ_LEN, PROTOCOL_VERSION, Reply, Request, Response, ShareName,
    ShareRoot, Welcome,
};

use crate::attrs::{attrs_of, shareable_kind};
use crate::error::FileTableError;
use crate::file_table::{FileLocation, FileTable};
use crate::io_error::to_fs_error;
use crate::names::NameRules;
use crate::relative_path::RelativePath;
use crate::{HostError, PeerAccess, Share};

pub struct Host {
    shares: HashMap<ShareName, Share>,
    peers: HashMap<NodeId, PeerAccess>,
    files: FileTable,
    names: NameRules,
}

struct Resolved<'a> {
    share: &'a Share,
    path: RelativePath,
}

impl Host {
    pub fn new(
        shares: Vec<Share>,
        peers: HashMap<NodeId, PeerAccess>,
        file_table: &Path,
    ) -> Result<Self, HostError> {
        let mut by_name = HashMap::with_capacity(shares.len());
        for share in shares {
            let name = share.name().clone();
            if by_name.insert(name.clone(), share).is_some() {
                return Err(HostError::DuplicateShare(name));
            }
        }
        Ok(Self {
            shares: by_name,
            peers,
            files: FileTable::open(file_table)?,
            names: NameRules::of_this_host(),
        })
    }

    pub fn known_peers(&self) -> HashSet<NodeId> {
        self.peers.keys().copied().collect()
    }

    pub fn access_of(&self, peer: &NodeId) -> Option<&PeerAccess> {
        self.peers.get(peer)
    }

    pub fn greet(&self, access: &PeerAccess, hello: &Hello) -> HelloReply {
        if hello.version != PROTOCOL_VERSION {
            return HelloReply::Unsupported {
                version: PROTOCOL_VERSION,
            };
        }
        let mut shares: Vec<ShareRoot> = self
            .shares
            .keys()
            .filter(|name| access.can_read(name))
            .filter_map(|name| {
                let root = self.files.id_of(name, &RelativePath::root());
                root.map_err(log_table_error).ok().map(|root| ShareRoot {
                    name: name.clone(),
                    root,
                })
            })
            .collect();
        shares.sort_by(|a, b| a.name.cmp(&b.name));
        HelloReply::Welcome(Welcome {
            version: PROTOCOL_VERSION,
            shares,
            name_case: self.names.name_case(),
        })
    }

    pub fn respond(&self, access: &PeerAccess, request: Request) -> Response {
        match request {
            Request::Lookup { parent, name } => self.lookup(access, parent, &name),
            Request::GetAttr { file } => self.get_attr(access, file),
            Request::ReadDir { dir, cursor } => self.read_dir(access, dir, cursor),
            Request::Read { file, offset, len } => self.read(access, file, offset, len),
            Request::StatFs { file } => self.stat_fs(access, file),
        }
    }

    fn resolve(&self, access: &PeerAccess, file: FileId) -> Result<Resolved<'_>, FsError> {
        let FileLocation { share, path } = self
            .files
            .location(file)
            .map_err(log_table_error)?
            .ok_or(FsError::NotFound)?;
        access.require_read(&share)?;
        let share = self.shares.get(&share).ok_or(FsError::NotFound)?;
        Ok(Resolved { share, path })
    }

    fn entry_at(&self, share: &Share, path: &RelativePath) -> Result<Entry, FsError> {
        let metadata = share
            .dir()
            .symlink_metadata(path.to_fs_path())
            .map_err(|error| to_fs_error(&error))?;
        let kind = shareable_kind(&metadata).ok_or(FsError::NotFound)?;
        let file = self
            .files
            .id_of(share.name(), path)
            .map_err(log_table_error)?;
        Ok(Entry {
            file,
            attrs: attrs_of(kind, &metadata),
        })
    }

    fn require_directory(&self, resolved: &Resolved<'_>) -> Result<(), FsError> {
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        match entry.attrs.kind {
            FileKind::Directory => Ok(()),
            FileKind::File => Err(FsError::NotADirectory),
        }
    }

    fn lookup(&self, access: &PeerAccess, parent: FileId, name: &str) -> Response {
        self.names.validate(name)?;
        let parent = self.resolve(access, parent)?;
        self.require_directory(&parent)?;
        let entry = self.entry_at(parent.share, &parent.path.join(name))?;
        Ok(Reply::Entry(entry))
    }

    fn get_attr(&self, access: &PeerAccess, file: FileId) -> Response {
        let resolved = self.resolve(access, file)?;
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        Ok(Reply::Attrs(entry.attrs))
    }

    fn read_dir(&self, access: &PeerAccess, dir: FileId, cursor: Option<String>) -> Response {
        let resolved = self.resolve(access, dir)?;
        self.require_directory(&resolved)?;
        let names = self.listed_names(&resolved)?;
        let start = cursor.map_or(0, |cursor| {
            names.partition_point(|name| name.as_str() <= cursor.as_str())
        });
        let end = names.len().min(start + MAX_DIR_PAGE_ENTRIES);
        let page = &names[start..end];
        let mut entries = Vec::with_capacity(page.len());
        for name in page {
            match self.entry_at(resolved.share, &resolved.path.join(name)) {
                Ok(entry) => entries.push(DirEntry {
                    name: name.clone(),
                    entry,
                }),
                Err(FsError::NotFound) => continue,
                Err(error) => return Err(error),
            }
        }
        let next_cursor = (end < names.len()).then(|| page.last().cloned()).flatten();
        Ok(Reply::DirPage(DirPage {
            entries,
            next_cursor,
        }))
    }

    fn listed_names(&self, resolved: &Resolved<'_>) -> Result<Vec<String>, FsError> {
        let to_fs = |error: std::io::Error| to_fs_error(&error);
        let mut names = Vec::new();
        for entry in resolved
            .share
            .dir()
            .read_dir(resolved.path.to_fs_path())
            .map_err(to_fs)?
        {
            let entry = entry.map_err(to_fs)?;
            if let Ok(name) = entry.file_name().into_string()
                && self.names.validate(&name).is_ok()
            {
                names.push(name);
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    fn read(&self, access: &PeerAccess, file: FileId, offset: u64, len: u32) -> Response {
        if len > MAX_READ_LEN {
            return Err(FsError::InvalidArgument);
        }
        let resolved = self.resolve(access, file)?;
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        if entry.attrs.kind == FileKind::Directory {
            return Err(FsError::IsADirectory);
        }
        let to_fs = |error: std::io::Error| to_fs_error(&error);
        let mut opened = resolved
            .share
            .dir()
            .open(resolved.path.to_fs_path())
            .map_err(to_fs)?;
        let metadata = opened.metadata().map_err(to_fs)?;
        opened.seek(SeekFrom::Start(offset)).map_err(to_fs)?;
        let mut bytes = Vec::with_capacity(len as usize);
        opened
            .take(u64::from(len))
            .read_to_end(&mut bytes)
            .map_err(to_fs)?;
        Ok(Reply::Data(Data {
            bytes,
            version: attrs_of(FileKind::File, &metadata).version,
        }))
    }

    fn stat_fs(&self, access: &PeerAccess, file: FileId) -> Response {
        let resolved = self.resolve(access, file)?;
        let stats =
            fs4::statvfs(resolved.share.root_path()).map_err(|error| to_fs_error(&error))?;
        Ok(Reply::FsStats(FsStats {
            total_bytes: stats.total_space(),
            free_bytes: stats.available_space(),
        }))
    }
}

fn log_table_error(error: FileTableError) -> FsError {
    tracing::error!(%error, "file table failed");
    FsError::Io
}
