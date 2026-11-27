use std::path::Path;

use netfiles_proto::{FileId, ShareName};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};

use crate::HostError;
use crate::error::FileTableError;
use crate::relative_path::RelativePath;

const LOCATIONS: TableDefinition<u64, (&str, &str)> = TableDefinition::new("locations");
const IDS: TableDefinition<(&str, &str), u64> = TableDefinition::new("ids");
const COUNTERS: TableDefinition<&str, u64> = TableDefinition::new("counters");
const NEXT_ID: &str = "next_id";
const FIRST_ID: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLocation {
    pub share: ShareName,
    pub path: RelativePath,
}

pub struct FileTable(Database);

impl FileTable {
    pub fn open(path: &Path) -> Result<Self, HostError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| HostError::CreateStateDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let database = Database::create(path).map_err(|source| HostError::OpenFileTable {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self(database))
    }

    pub fn location(&self, file: FileId) -> Result<Option<FileLocation>, FileTableError> {
        let read = self.0.begin_read()?;
        let locations = match read.open_table(LOCATIONS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let Some(stored) = locations.get(file.0)? else {
            return Ok(None);
        };
        let (share, path) = stored.value();
        let Ok(share) = ShareName::try_from(share.to_owned()) else {
            return Ok(None);
        };
        Ok(Some(FileLocation {
            share,
            path: RelativePath::from_stored(path.to_owned()),
        }))
    }

    pub fn id_of(&self, share: &ShareName, path: &RelativePath) -> Result<FileId, FileTableError> {
        let ids = self.ids_of(share, std::slice::from_ref(path))?;
        Ok(ids[0])
    }

    pub fn ids_of(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Vec<FileId>, FileTableError> {
        if let Some(known) = self.known_ids(share, paths)? {
            return Ok(known);
        }
        self.assign_ids(share, paths)
    }

    fn known_ids(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Option<Vec<FileId>>, FileTableError> {
        let read = self.0.begin_read()?;
        let ids = match read.open_table(IDS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut found = Vec::with_capacity(paths.len());
        for path in paths {
            match ids.get((share.as_str(), path.as_stored()))? {
                Some(id) => found.push(FileId(id.value())),
                None => return Ok(None),
            }
        }
        Ok(Some(found))
    }

    fn assign_ids(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Vec<FileId>, FileTableError> {
        let write = self.0.begin_write()?;
        let assigned = {
            let mut ids = write.open_table(IDS)?;
            let mut locations = write.open_table(LOCATIONS)?;
            let mut counters = write.open_table(COUNTERS)?;
            let mut next = counters.get(NEXT_ID)?.map_or(FIRST_ID, |id| id.value());
            let mut assigned = Vec::with_capacity(paths.len());
            for path in paths {
                let key = (share.as_str(), path.as_stored());
                let existing = ids.get(key)?.map(|id| id.value());
                let id = match existing {
                    Some(id) => id,
                    None => {
                        let id = next;
                        next += 1;
                        ids.insert(key, id)?;
                        locations.insert(id, key)?;
                        id
                    }
                };
                assigned.push(FileId(id));
            }
            counters.insert(NEXT_ID, next)?;
            assigned
        };
        write.commit()?;
        Ok(assigned)
    }
}

#[cfg(test)]
mod tests {
    use netfiles_proto::ShareName;

    use super::{FileLocation, FileTable};
    use crate::relative_path::RelativePath;

    fn share(name: &str) -> ShareName {
        ShareName::try_from(name.to_string()).unwrap()
    }

    #[test]
    fn ids_are_stable_and_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("files.redb");
        let docs = RelativePath::root().join("docs");
        let first = {
            let table = FileTable::open(&path).unwrap();
            let id = table.id_of(&share("storage"), &docs).unwrap();
            assert_eq!(table.id_of(&share("storage"), &docs).unwrap(), id);
            id
        };
        let reopened = FileTable::open(&path).unwrap();
        assert_eq!(reopened.id_of(&share("storage"), &docs).unwrap(), first);
        assert_eq!(
            reopened.location(first).unwrap(),
            Some(FileLocation {
                share: share("storage"),
                path: docs,
            })
        );
    }

    #[test]
    fn same_path_in_different_shares_gets_different_ids() {
        let dir = tempfile::tempdir().unwrap();
        let table = FileTable::open(&dir.path().join("files.redb")).unwrap();
        let root = RelativePath::root();
        let a = table.id_of(&share("a"), &root).unwrap();
        let b = table.id_of(&share("b"), &root).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn batches_mix_known_and_new_paths() {
        let dir = tempfile::tempdir().unwrap();
        let table = FileTable::open(&dir.path().join("files.redb")).unwrap();
        let storage = share("storage");
        let known = RelativePath::root().join("known");
        let known_id = table.id_of(&storage, &known).unwrap();
        let ids = table
            .ids_of(&storage, &[known.clone(), RelativePath::root().join("new")])
            .unwrap();
        assert_eq!(ids[0], known_id);
        assert_ne!(ids[1], known_id);
    }

    #[test]
    fn unknown_ids_have_no_location() {
        let dir = tempfile::tempdir().unwrap();
        let table = FileTable::open(&dir.path().join("files.redb")).unwrap();
        assert_eq!(table.location(netfiles_proto::FileId(99)).unwrap(), None);
    }
}
