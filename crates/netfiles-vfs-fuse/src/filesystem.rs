use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

use std::time::SystemTime;

use fuser::{
    BsdFileFlags, Errno, FileHandle, Filesystem, FopenFlags, Generation, INodeNo, InitFlags,
    KernelConfig, LockOwner, OpenAccMode, OpenFlags, Owner, RenameFlags, ReplyAttr, ReplyCreate,
    ReplyData, ReplyDirectory, ReplyDirectoryPlus, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs,
    ReplyWrite, Request, TimeOrNow, WriteFlags,
};
use netfiles_client::{AttrChanges, Client, ClientError, Inode, ListedEntry, UnixMode};
use tokio::runtime::Handle;

use crate::attr::{MountOwner, file_attr, file_type};
use crate::attr_changes::{RequestedAttrs, attr_changes};
use crate::errno::errno_of;
use crate::open_dirs::OpenDirs;
use crate::write_handles::{READ_HANDLE, WriteHandles};

const ATTR_TTL: Duration = Duration::from_secs(1);
const FIRST_GENERATION: Generation = Generation(0);
const STATFS_BLOCK_SIZE: u32 = 4096;
const MAX_NAME_LEN: u32 = 255;

pub struct NetFilesystem {
    client: Arc<Client>,
    runtime: Handle,
    owner: MountOwner,
    open_dirs: Arc<OpenDirs>,
    write_handles: Arc<WriteHandles>,
}

impl NetFilesystem {
    pub fn new(client: Arc<Client>, runtime: Handle, owner: MountOwner) -> Self {
        Self {
            client,
            runtime,
            owner,
            open_dirs: Arc::default(),
            write_handles: Arc::default(),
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

fn new_name(name: &OsStr) -> Result<String, Errno> {
    name.to_str().map(str::to_owned).ok_or(Errno::EINVAL)
}

fn created_mode(mode: u32, umask: u32) -> UnixMode {
    UnixMode(mode & !umask)
}

fn reply_done(reply: ReplyEmpty, result: Result<(), ClientError>) {
    match result {
        Ok(()) => reply.ok(),
        Err(error) => reply.error(errno_of(&error)),
    }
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
        ino: INodeNo,
        flags: OpenFlags,
        _kill_suid_gid: bool,
        reply: ReplyOpen,
    ) {
        if flags.acc_mode() == OpenAccMode::O_RDONLY {
            return reply.opened(FileHandle(READ_HANDLE), FopenFlags::empty());
        }
        let write_handles = self.write_handles.clone();
        self.spawn(move |client, _| async move {
            match client.open_for_writing(Inode(ino.0)).await {
                Ok(_) => reply.opened(FileHandle(write_handles.insert()), FopenFlags::empty()),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn create(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        mode: u32,
        umask: u32,
        _flags: i32,
        _kill_suid_gid: bool,
        _owner: Owner,
        reply: ReplyCreate,
    ) {
        let name = match new_name(name) {
            Ok(name) => name,
            Err(errno) => return reply.error(errno),
        };
        let write_handles = self.write_handles.clone();
        self.spawn(move |client, owner| async move {
            let mode = created_mode(mode, umask);
            match client.create(Inode(parent.0), &name, mode).await {
                Ok((inode, attrs)) => reply.created(
                    &ATTR_TTL,
                    &file_attr(inode, &attrs, owner),
                    FIRST_GENERATION,
                    FileHandle(write_handles.insert()),
                    FopenFlags::empty(),
                ),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn mkdir(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        mode: u32,
        umask: u32,
        _owner: Owner,
        reply: ReplyEntry,
    ) {
        let name = match new_name(name) {
            Ok(name) => name,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, owner| async move {
            let mode = created_mode(mode, umask);
            match client.mkdir(Inode(parent.0), &name, mode).await {
                Ok((inode, attrs)) => reply.entry(
                    &ATTR_TTL,
                    &file_attr(inode, &attrs, owner),
                    FIRST_GENERATION,
                ),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn unlink(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        let name = match utf8_name(name) {
            Ok(name) => name,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, _| async move {
            reply_done(reply, client.unlink(Inode(parent.0), &name).await);
        });
    }

    fn rmdir(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        let name = match utf8_name(name) {
            Ok(name) => name,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, _| async move {
            reply_done(reply, client.rmdir(Inode(parent.0), &name).await);
        });
    }

    fn rename(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        newparent: INodeNo,
        newname: &OsStr,
        flags: RenameFlags,
        _owner: Option<Owner>,
        reply: ReplyEmpty,
    ) {
        if !flags.is_empty() {
            return reply.error(Errno::EINVAL);
        }
        let names = utf8_name(name).and_then(|from| Ok((from, new_name(newname)?)));
        let (from, to) = match names {
            Ok(names) => names,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, _| async move {
            let result = client
                .rename((Inode(parent.0), &from), (Inode(newparent.0), &to))
                .await;
            reply_done(reply, result);
        });
    }

    fn write(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        data: &[u8],
        _write_flags: WriteFlags,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyWrite,
    ) {
        let bytes = data.to_vec();
        self.spawn(move |client, _| async move {
            match client.write(Inode(ino.0), offset, &bytes).await {
                Ok(_) => reply.written(bytes.len() as u32),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn setattr(
        &self,
        _req: &Request,
        ino: INodeNo,
        mode: Option<u32>,
        uid: Option<u32>,
        gid: Option<u32>,
        size: Option<u64>,
        _atime: Option<TimeOrNow>,
        mtime: Option<TimeOrNow>,
        _ctime: Option<SystemTime>,
        _fh: Option<FileHandle>,
        _crtime: Option<SystemTime>,
        _chgtime: Option<SystemTime>,
        _bkuptime: Option<SystemTime>,
        _flags: Option<BsdFileFlags>,
        _kill_suid_gid: bool,
        reply: ReplyAttr,
    ) {
        let requested = RequestedAttrs {
            uid,
            gid,
            size,
            mode,
            mtime,
        };
        let changes = match attr_changes(requested, self.owner) {
            Ok(changes) => changes,
            Err(errno) => return reply.error(errno),
        };
        self.spawn(move |client, owner| async move {
            let inode = Inode(ino.0);
            let result = if changes == AttrChanges::default() {
                client.get_attr(inode).await
            } else {
                client.set_attr(inode, changes).await
            };
            match result {
                Ok(attrs) => reply.attr(&ATTR_TTL, &file_attr(inode, &attrs, owner)),
                Err(error) => reply.error(errno_of(&error)),
            }
        });
    }

    fn flush(
        &self,
        _req: &Request,
        ino: INodeNo,
        fh: FileHandle,
        _lock_owner: LockOwner,
        reply: ReplyEmpty,
    ) {
        if !self.write_handles.is_open(fh.0) {
            return reply.ok();
        }
        self.spawn(move |client, _| async move {
            reply_done(reply, client.fsync(Inode(ino.0)).await);
        });
    }

    fn fsync(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        _datasync: bool,
        reply: ReplyEmpty,
    ) {
        self.spawn(move |client, _| async move {
            reply_done(reply, client.fsync(Inode(ino.0)).await);
        });
    }

    fn release(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        self.write_handles.remove(fh.0);
        reply.ok();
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
