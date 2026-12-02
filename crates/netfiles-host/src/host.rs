mod reading;
mod writing;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{PoisonError, RwLock};

use netfiles_identity::NodeId;
use netfiles_proto::{
    Entry, FileId, FileKind, FsError, Hello, HelloReply, InvalidationScope, PROTOCOL_VERSION,
    Request, Response, ShareName, ShareRoot, Welcome,
};

use crate::attrs::{attrs_of, shareable_kind};
use crate::changes::{Change, ChangeFeed};
use crate::error::FileTableError;
use crate::file_locks::FileLocks;
use crate::file_table::{FileLocation, FileTable};
use crate::io_error::to_fs_error;
use crate::names::NameRules;
use crate::relative_path::RelativePath;
use crate::{HostError, PeerAccess, Share};

pub struct Host {
    shares: HashMap<ShareName, Share>,
    peers: RwLock<HashMap<NodeId, PeerAccess>>,
    files: FileTable,
    changes: ChangeFeed,
    locks: FileLocks,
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
        let names = NameRules::of_this_host();
        Ok(Self {
            shares: by_name,
            peers: RwLock::new(peers),
            files: FileTable::open(file_table, names.name_case())?,
            changes: ChangeFeed::new(),
            locks: FileLocks::new(),
            names,
        })
    }

    pub fn known_peers(&self) -> HashSet<NodeId> {
        self.peers
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .copied()
            .collect()
    }

    pub fn access_of(&self, peer: &NodeId) -> Option<PeerAccess> {
        self.peers
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(peer)
            .cloned()
    }

    pub fn replace_peers(&self, peers: HashMap<NodeId, PeerAccess>) {
        *self.peers.write().unwrap_or_else(PoisonError::into_inner) = peers;
        self.changes.publish(Change::Everything);
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Change> {
        self.changes.subscribe()
    }

    pub fn shares(&self) -> impl Iterator<Item = &Share> {
        self.shares.values()
    }

    pub(crate) fn share_named(&self, name: &ShareName) -> Option<&Share> {
        self.shares.get(name)
    }

    pub(crate) fn publish(&self, change: Change) {
        self.changes.publish(change);
    }

    pub(crate) fn publish_files(&self, share: &ShareName, files: &[(FileId, InvalidationScope)]) {
        self.changes.files(share, files);
    }

    pub(crate) fn known_file(&self, share: &Share, path: &RelativePath) -> Option<FileId> {
        self.files.known_file(share.name(), path).ok().flatten()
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
            .filter_map(|name| {
                let level = access.level(name)?;
                let root = self.files.file_at(name, &RelativePath::root());
                root.map_err(log_table_error).ok().map(|root| ShareRoot {
                    name: name.clone(),
                    root: root.id,
                    access: level,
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
            Request::Write {
                file,
                offset,
                bytes,
                expected,
            } => self.write(access, file, offset, &bytes, expected),
            Request::Create { parent, name, mode } => self.create(access, parent, &name, mode),
            Request::Mkdir { parent, name, mode } => self.mkdir(access, parent, &name, mode),
            Request::Unlink { parent, name } => self.unlink(access, parent, &name),
            Request::Rmdir { parent, name } => self.rmdir(access, parent, &name),
            Request::Rename {
                from_parent,
                from_name,
                to_parent,
                to_name,
            } => self.rename(access, (from_parent, &from_name), (to_parent, &to_name)),
            Request::SetAttr {
                file,
                changes,
                expected,
            } => self.set_attr(access, file, changes, expected),
            Request::Fsync { file } => self.fsync(access, file),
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

    fn resolve_writable(&self, access: &PeerAccess, file: FileId) -> Result<Resolved<'_>, FsError> {
        let resolved = self.resolve(access, file)?;
        access.require_write(resolved.share.name())?;
        Ok(resolved)
    }

    fn entry_at(&self, share: &Share, path: &RelativePath) -> Result<Entry, FsError> {
        let metadata = share
            .dir()
            .symlink_metadata(path.to_fs_path())
            .map_err(|error| to_fs_error(&error))?;
        let kind = shareable_kind(&metadata).ok_or(FsError::NotFound)?;
        let stored = self
            .files
            .file_at(share.name(), path)
            .map_err(log_table_error)?;
        Ok(Entry {
            file: stored.id,
            attrs: attrs_of(kind, &metadata, stored.generation),
        })
    }

    fn require_directory(&self, resolved: &Resolved<'_>) -> Result<(), FsError> {
        let entry = self.entry_at(resolved.share, &resolved.path)?;
        match entry.attrs.kind {
            FileKind::Directory => Ok(()),
            FileKind::File => Err(FsError::NotADirectory),
        }
    }

    fn child_of(
        &self,
        access: &PeerAccess,
        parent: FileId,
        name: &str,
    ) -> Result<Resolved<'_>, FsError> {
        self.names.validate(name)?;
        let parent = self.resolve_writable(access, parent)?;
        self.require_directory(&parent)?;
        Ok(Resolved {
            share: parent.share,
            path: parent.path.join(name),
        })
    }
}

fn log_table_error(error: FileTableError) -> FsError {
    tracing::error!(%error, "file table failed");
    FsError::Io
}

fn fs_error(error: std::io::Error) -> FsError {
    to_fs_error(&error)
}
