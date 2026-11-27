use std::os::unix::fs::MetadataExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fuser::{FileAttr, FileType, INodeNo};
use netfiles_client::{Attrs, FileKind, Inode};

const BLOCK_SIZE: u64 = 512;
const PREFERRED_IO_SIZE: u32 = 128 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct MountOwner {
    uid: u32,
    gid: u32,
}

impl MountOwner {
    pub fn new(uid: u32, gid: u32) -> Self {
        Self { uid, gid }
    }

    pub fn of_this_process() -> std::io::Result<Self> {
        let metadata = std::fs::metadata("/proc/self")?;
        Ok(Self::new(metadata.uid(), metadata.gid()))
    }

    pub fn accepts(self, uid: Option<u32>, gid: Option<u32>) -> bool {
        uid.is_none_or(|uid| uid == self.uid) && gid.is_none_or(|gid| gid == self.gid)
    }
}

pub fn file_type(kind: FileKind) -> FileType {
    match kind {
        FileKind::File => FileType::RegularFile,
        FileKind::Directory => FileType::Directory,
    }
}

pub fn file_attr(inode: Inode, attrs: &Attrs, owner: MountOwner) -> FileAttr {
    let modified = system_time(attrs.version.mtime_ns);
    FileAttr {
        ino: INodeNo(inode.0),
        size: attrs.size(),
        blocks: attrs.size().div_ceil(BLOCK_SIZE),
        atime: modified,
        mtime: modified,
        ctime: modified,
        crtime: modified,
        kind: file_type(attrs.kind),
        perm: u16::try_from(attrs.mode.0 & 0o7777).unwrap_or(0o644),
        nlink: match attrs.kind {
            FileKind::File => 1,
            FileKind::Directory => 2,
        },
        uid: owner.uid,
        gid: owner.gid,
        rdev: 0,
        blksize: PREFERRED_IO_SIZE,
        flags: 0,
    }
}

fn system_time(nanos_since_epoch: i64) -> SystemTime {
    let offset = Duration::from_nanos(nanos_since_epoch.unsigned_abs());
    if nanos_since_epoch >= 0 {
        UNIX_EPOCH + offset
    } else {
        UNIX_EPOCH - offset
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::system_time;

    #[test]
    fn converts_signed_nanoseconds() {
        assert_eq!(system_time(1_500), UNIX_EPOCH + Duration::from_nanos(1_500));
        assert_eq!(
            system_time(-2_000_000_000),
            UNIX_EPOCH - Duration::from_secs(2)
        );
    }
}
