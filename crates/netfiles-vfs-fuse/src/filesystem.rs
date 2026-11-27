use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

use fuser::{
    Errno, FileHandle, Filesystem, FopenFlags, Generation, INodeNo, InitFlags, KernelConfig,
    LockOwner, OpenAccMode, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory, ReplyDirectoryPlus,
    ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs, Request,
};
use netfiles_client::{Client, ClientError, Inode, ListedEntry};
use tokio::runtime::Handle;

use crate::attr::{MountOwner, file_attr, file_type};
use crate::errno::errno_of;
use crate::open_dirs::OpenDirs;

const ATTR_TTL: Duration = Duration::from_secs(1);
const FIRST_GENERATION: Generation = Generation(0);
const STATFS_BLOCK_SIZE: u32 = 4096;
const MAX_NAME_LEN: u32 = 255;

pub struct NetFilesystem {
    client: Arc<Client>,
    runtime: Handle,
    owner: MountOwner,
    open_dirs: Arc<OpenDirs>,
}

impl NetFilesystem {
    pub fn new(client: Arc<Client>, runtime: Handle, owner: MountOwner) -> Self {
        Self {
            client,
            runtime,
            owner,
            open_dirs: Arc::default(),
        }
    }

    fn spawn<F>(&self, task: impl FnOnce(Arc<Client>, MountOwner) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(task(self.client.clone(), self.owner));
    }
}

async fn full_listing(client: &Client, dir: Inode) -> Result<Vec<ListedEntry>, ClientError> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = client.read_dir(dir, cursor).await?;
        entries.extend(page.entries);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok(entries),
        }
    }
}

fn utf8_name(name: &OsStr) -> Result<String, Errno> {
    name.to_str().map(str::to_owned).ok_or(Errno::ENOENT)
}

impl Filesystem for NetFilesystem {
    fn init(&mut self, _req: &Request, config: &mut KernelConfig) -> std::io::Result<()> {
        if config
            .add_capabilities(InitFlags::FUSE_DO_READDIRPLUS)
            .is_err()
        {
            tracing::debug!("kernel does not support readdirplus");
        }
        Ok(())
    }

    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let name = match utf8_name(name) {
            Ok(name) => name,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, owner| async move {
            match client.lookup(Inode(parent.0), &name).await {
                Ok((inode, attrs)) => reply.entry(
                    &ATTR_TTL,
                    &file_attr(inode, &attrs, owner),
                    FIRST_GENERATION,
                ),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        self.spawn(move |client, owner| async move {
            let inode = Inode(ino.0);
            match client.get_attr(inode).await {
                Ok(attrs) => reply.attr(&ATTR_TTL, &file_attr(inode, &attrs, owner)),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn open(
        &self,
        _req: &Request,
        _ino: INodeNo,
        flags: OpenFlags,
        _kill_suid_gid: bool,
        reply: ReplyOpen,
    ) {
        match flags.acc_mode() {
            OpenAccMode::O_RDONLY => reply.opened(FileHandle(0), FopenFlags::empty()),
            _ => reply.error(Errno::EROFS),
        }
    }

    fn read(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        self.spawn(move |client, _| async move {
            match client.read(Inode(ino.0), offset, size).await {
                Ok(bytes) => reply.data(&bytes),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn opendir(&self, _req: &Request, ino: INodeNo, _flags: OpenFlags, reply: ReplyOpen) {
        let open_dirs = self.open_dirs.clone();
        self.spawn(move |client, _| async move {
            match full_listing(&client, Inode(ino.0)).await {
                Ok(entries) => {
                    let handle = open_dirs.insert(entries);
                    reply.opened(FileHandle(handle), FopenFlags::empty());
                }
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn readdir(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let Some(entries) = self.open_dirs.get(fh.0) else {
            return reply.error(Errno::EBADF);
        };
        for (index, entry) in entries.iter().enumerate().skip(offset as usize) {
            let kind = file_type(entry.attrs.kind);
            if reply.add(INodeNo(entry.inode.0), index as u64 + 1, kind, &entry.name) {
                break;
            }
        }
        reply.ok();
    }

    fn readdirplus(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectoryPlus,
    ) {
        let Some(entries) = self.open_dirs.get(fh.0) else {
            return reply.error(Errno::EBADF);
        };
        let owner = self.owner;
        for (index, entry) in entries.iter().enumerate().skip(offset as usize) {
            let attr = file_attr(entry.inode, &entry.attrs, owner);
            let full = reply.add(
                INodeNo(entry.inode.0),
                index as u64 + 1,
                &entry.name,
                &ATTR_TTL,
                &attr,
                FIRST_GENERATION,
            );
            if full {
                break;
            }
        }
        reply.ok();
    }

    fn releasedir(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        reply: ReplyEmpty,
    ) {
        self.open_dirs.remove(fh.0);
        reply.ok();
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        self.spawn(move |client, _| async move {
            match client.stat_fs().await {
                Ok(stats) => {
                    let block = u64::from(STATFS_BLOCK_SIZE);
                    let free = stats.free_bytes / block;
                    reply.statfs(
                        stats.total_bytes / block,
                        free,
                        free,
                        0,
                        0,
                        STATFS_BLOCK_SIZE,
                        MAX_NAME_LEN,
                        STATFS_BLOCK_SIZE,
                    );
                }
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }
}
