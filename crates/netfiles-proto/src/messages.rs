use serde::{Deserialize, Serialize};

use crate::{Attrs, FileId, FileVersion, FsError, ProtocolVersion, ShareName, UnixMode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: ProtocolVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelloReply {
    Welcome(Welcome),
    Unsupported { version: ProtocolVersion },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub version: ProtocolVersion,
    pub shares: Vec<ShareRoot>,
    pub name_case: NameCase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRoot {
    pub name: ShareName,
    pub root: FileId,
    pub access: ShareAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareAccess {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NameCase {
    Sensitive,
    Insensitive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeChange {
    Now,
    At { mtime_ns: i64 },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttrChanges {
    pub size: Option<u64>,
    pub mode: Option<UnixMode>,
    pub mtime: Option<TimeChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Lookup {
        parent: FileId,
        name: String,
    },
    GetAttr {
        file: FileId,
    },
    ReadDir {
        dir: FileId,
        cursor: Option<String>,
    },
    Read {
        file: FileId,
        offset: u64,
        len: u32,
    },
    StatFs {
        file: FileId,
    },
    Write {
        file: FileId,
        offset: u64,
        bytes: Vec<u8>,
        expected: FileVersion,
    },
    Create {
        parent: FileId,
        name: String,
        mode: UnixMode,
    },
    Mkdir {
        parent: FileId,
        name: String,
        mode: UnixMode,
    },
    Unlink {
        parent: FileId,
        name: String,
    },
    Rmdir {
        parent: FileId,
        name: String,
    },
    Rename {
        from_parent: FileId,
        from_name: String,
        to_parent: FileId,
        to_name: String,
    },
    SetAttr {
        file: FileId,
        changes: AttrChanges,
        expected: FileVersion,
    },
    Fsync {
        file: FileId,
    },
}

pub type Response = Result<Reply, FsError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Entry(Entry),
    Attrs(Attrs),
    DirPage(DirPage),
    Data(Data),
    FsStats(FsStats),
    Written(FileVersion),
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub file: FileId,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub entry: Entry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirPage {
    pub entries: Vec<DirEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub bytes: Vec<u8>,
    pub version: FileVersion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsStats {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvalidationScope {
    Attrs,
    Data,
    Children,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invalidation {
    pub file: FileId,
    pub scope: InvalidationScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostMessage {
    Invalidate(Vec<Invalidation>),
    InvalidateAll,
}
