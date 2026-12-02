mod reading;
mod supervisor;
mod writing;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use netfiles_proto::{
    Attrs, Entry, FileId, FsStats, InvalidationScope, NameCase, Reply, Request, ShareAccess,
};
use tokio::sync::{broadcast, watch};

use crate::ClientError;
use crate::blocks::{BlockCacheSettings, BlockStore, CacheUsage};
use crate::fetching::FetchLocks;
use crate::inodes::{Inode, InodeTable};
use crate::link::{HostTarget, Link, LinkState};
use crate::metadata::{Freshness, MetadataCache};
use crate::versions::WriteVersions;

const PENDING_CHANGES: usize = 256;

pub struct Client {
    shared: Arc<Shared>,
    name_case: NameCase,
    access: ShareAccess,
    versions: WriteVersions,
    sequential: Mutex<HashMap<Inode, u64>>,
}

pub(crate) struct Shared {
    link: Link,
    metadata: MetadataCache,
    blocks: Option<BlockStore>,
    fetching: FetchLocks,
    inodes: InodeTable,
    changes: broadcast::Sender<Changed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    Inodes(Vec<Inode>),
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedEntry {
    pub name: String,
    pub inode: Inode,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirListing {
    pub entries: Vec<ListedEntry>,
    pub next_cursor: Option<String>,
}

impl Client {
    pub async fn connect(
        target: HostTarget,
        cache: Option<BlockCacheSettings>,
    ) -> Result<Self, ClientError> {
        let blocks = cache.as_ref().map(BlockStore::open).transpose()?;
        let session = Link::open(&target).await?;
        let shared = Arc::new(Shared {
            link: Link::new(target, session.connection.clone()),
            metadata: MetadataCache::default(),
            blocks,
            fetching: FetchLocks::default(),
            inodes: InodeTable::with_root(session.share.root),
            changes: broadcast::channel(PENDING_CHANGES).0,
        });
        let client = Self {
            shared: shared.clone(),
            name_case: session.welcome.name_case,
            access: session.share.access,
            versions: WriteVersions::default(),
            sequential: Mutex::default(),
        };
        tokio::spawn(supervisor::supervise(shared, session));
        Ok(client)
    }

    pub fn name_case(&self) -> NameCase {
        self.name_case
    }

    pub fn access(&self) -> ShareAccess {
        self.access
    }

    pub fn link_state(&self) -> LinkState {
        self.shared.link.state()
    }

    pub fn watch_link(&self) -> watch::Receiver<LinkState> {
        self.shared.link.watch_state()
    }

    pub fn cache_usage(&self) -> Option<CacheUsage> {
        self.shared.blocks.as_ref().map(BlockStore::usage)
    }

    pub fn changes(&self) -> broadcast::Receiver<Changed> {
        self.shared.changes.subscribe()
    }

    pub async fn lookup(&self, parent: Inode, name: &str) -> Result<(Inode, Attrs), ClientError> {
        let parent = self.file_of(parent)?;
        let metadata = &self.shared.metadata;
        let entry = match metadata.entry(parent, name, self.freshness()) {
            Some(entry) => entry,
            None => {
                let since = metadata.epoch();
                let request = Request::Lookup {
                    parent,
                    name: name.to_owned(),
                };
                let entry = self.entry_reply(request).await?;
                metadata.store_entry(since, parent, name, entry);
                entry
            }
        };
        Ok((self.shared.inodes.inode_of(entry.file), entry.attrs))
    }

    pub async fn get_attr(&self, inode: Inode) -> Result<Attrs, ClientError> {
        let file = self.file_of(inode)?;
        match self.shared.metadata.attrs(file, self.freshness()) {
            Some(attrs) => Ok(attrs),
            None => self.fetch_attr(file).await,
        }
    }

    pub async fn read_dir(
        &self,
        dir: Inode,
        cursor: Option<String>,
    ) -> Result<DirListing, ClientError> {
        let dir = self.file_of(dir)?;
        let metadata = &self.shared.metadata;
        let page = match metadata.page(dir, &cursor, self.freshness()) {
            Some(page) => page,
            None => {
                let since = metadata.epoch();
                let request = Request::ReadDir {
                    dir,
                    cursor: cursor.clone(),
                };
                let Reply::DirPage(page) = self.call(request).await? else {
                    return Err(ClientError::UnexpectedReply);
                };
                metadata.store_page(since, dir, cursor, &page);
                page
            }
        };
        let entries = page
            .entries
            .into_iter()
            .map(|listed| ListedEntry {
                name: listed.name,
                inode: self.shared.inodes.inode_of(listed.entry.file),
                attrs: listed.entry.attrs,
            })
            .collect();
        Ok(DirListing {
            entries,
            next_cursor: page.next_cursor,
        })
    }

    pub async fn stat_fs(&self) -> Result<FsStats, ClientError> {
        let request = Request::StatFs {
            file: self.file_of(Inode::ROOT)?,
        };
        match self.call(request).await? {
            Reply::FsStats(stats) => Ok(stats),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub fn close(&self) {
        self.shared.link.close();
    }

    fn freshness(&self) -> Freshness {
        if self.shared.link.is_connected() {
            Freshness::Recent
        } else {
            Freshness::AnyAge
        }
    }

    async fn fetch_attr(&self, file: FileId) -> Result<Attrs, ClientError> {
        let since = self.shared.metadata.epoch();
        match self.call(Request::GetAttr { file }).await? {
            Reply::Attrs(attrs) => {
                self.shared.metadata.store_attrs(since, file, attrs);
                Ok(attrs)
            }
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    fn forget(&self, file: FileId, scope: InvalidationScope) {
        self.shared.metadata.invalidate(file, scope);
        if scope == InvalidationScope::Data
            && let Some(blocks) = &self.shared.blocks
        {
            blocks.forget_file(file);
        }
    }

    fn file_of(&self, inode: Inode) -> Result<FileId, ClientError> {
        self.shared
            .inodes
            .file_of(inode)
            .ok_or(ClientError::UnknownInode(inode.0))
    }

    async fn entry_reply(&self, request: Request) -> Result<Entry, ClientError> {
        match self.call(request).await? {
            Reply::Entry(entry) => Ok(entry),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    async fn done_reply(&self, request: Request) -> Result<(), ClientError> {
        match self.call(request).await? {
            Reply::Done => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    async fn call(&self, request: Request) -> Result<Reply, ClientError> {
        self.shared.link.call(request).await
    }
}
