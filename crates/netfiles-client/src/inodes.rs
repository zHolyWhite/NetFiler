use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use netfiles_proto::FileId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Inode(pub u64);

impl Inode {
    pub const ROOT: Inode = Inode(1);
}

pub struct InodeTable(Mutex<Mapping>);

struct Mapping {
    files: HashMap<Inode, FileId>,
    inodes: HashMap<FileId, Inode>,
    next: u64,
}

impl InodeTable {
    pub fn with_root(root: FileId) -> Self {
        Self(Mutex::new(Mapping {
            files: HashMap::from([(Inode::ROOT, root)]),
            inodes: HashMap::from([(root, Inode::ROOT)]),
            next: Inode::ROOT.0 + 1,
        }))
    }

    pub fn file_of(&self, inode: Inode) -> Option<FileId> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .files
            .get(&inode)
            .copied()
    }

    pub fn known_inode(&self, file: FileId) -> Option<Inode> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .inodes
            .get(&file)
            .copied()
    }

    pub fn inode_of(&self, file: FileId) -> Inode {
        let mut mapping = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(inode) = mapping.inodes.get(&file) {
            return *inode;
        }
        let inode = Inode(mapping.next);
        mapping.next += 1;
        mapping.files.insert(inode, file);
        mapping.inodes.insert(file, inode);
        inode
    }
}

#[cfg(test)]
mod tests {
    use netfiles_proto::FileId;

    use super::{Inode, InodeTable};

    #[test]
    fn root_is_inode_one_whatever_its_file_id() {
        let table = InodeTable::with_root(FileId(42));
        assert_eq!(table.file_of(Inode::ROOT), Some(FileId(42)));
        assert_eq!(table.inode_of(FileId(42)), Inode::ROOT);
    }

    #[test]
    fn each_file_keeps_one_inode() {
        let table = InodeTable::with_root(FileId(1));
        let a = table.inode_of(FileId(7));
        let b = table.inode_of(FileId(8));
        assert_ne!(a, b);
        assert_ne!(a, Inode::ROOT);
        assert_eq!(table.inode_of(FileId(7)), a);
        assert_eq!(table.file_of(b), Some(FileId(8)));
        assert_eq!(table.file_of(Inode(999)), None);
    }
}
