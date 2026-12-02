use std::path::Path;

use netfiles_proto::{FileId, NameCase, ShareName};
use redb::{Database, ReadableDatabase, ReadableTable, Table, TableDefinition, WriteTransaction};

use crate::HostError;
use crate::error::FileTableError;
use crate::relative_path::RelativePath;

const LOCATIONS: TableDefinition<u64, (&str, &str)> = TableDefinition::new("locations");
const IDS: TableDefinition<(&str, &str), u64> = TableDefinition::new("ids");
const GENERATIONS: TableDefinition<u64, u64> = TableDefinition::new("generations");
const COUNTERS: TableDefinition<&str, u64> = TableDefinition::new("counters");
const NEXT_ID: &str = "next_id";
const FIRST_ID: u64 = 1;
const UNWRITTEN: u64 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLocation {
    pub share: ShareName,
    pub path: RelativePath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredFile {
    pub id: FileId,
    pub generation: u64,
}

pub struct FileTable {
    database: Database,
    name_case: NameCase,
}

impl FileTable {
    pub fn open(path: &Path, name_case: NameCase) -> Result<Self, HostError> {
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
        Ok(Self {
            database,
            name_case,
        })
    }

    pub fn location(&self, file: FileId) -> Result<Option<FileLocation>, FileTableError> {
        let read = self.database.begin_read()?;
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

    pub fn file_at(
        &self,
        share: &ShareName,
        path: &RelativePath,
    ) -> Result<StoredFile, FileTableError> {
        let files = self.files_at(share, std::slice::from_ref(path))?;
        Ok(files[0])
    }

    pub fn files_at(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Vec<StoredFile>, FileTableError> {
        if let Some(known) = self.known_files(share, paths)? {
            return Ok(known);
        }
        self.assign_ids(share, paths)
    }

    pub fn known_file(
        &self,
        share: &ShareName,
        path: &RelativePath,
    ) -> Result<Option<FileId>, FileTableError> {
        let known = self.known_files(share, std::slice::from_ref(path))?;
        Ok(known.map(|files| files[0].id))
    }

    pub fn bump_generation(&self, file: FileId) -> Result<u64, FileTableError> {
        let write = self.database.begin_write()?;
        let next = {
            let mut generations = write.open_table(GENERATIONS)?;
            let current = generations.get(file.0)?.map_or(UNWRITTEN, |g| g.value());
            let next = current + 1;
            generations.insert(file.0, next)?;
            next
        };
        write.commit()?;
        Ok(next)
    }

    pub fn forget(&self, share: &ShareName, path: &RelativePath) -> Result<(), FileTableError> {
        let write = self.database.begin_write()?;
        {
            let mut tables = WriteTables::open(&write)?;
            let key = self.key_of(path);
            for (old_key, id) in subtree(&tables.ids, share, &key)? {
                tables.remove(share, &old_key, id)?;
            }
        }
        write.commit()?;
        Ok(())
    }

    pub fn rename(
        &self,
        share: &ShareName,
        from: &RelativePath,
        to: &RelativePath,
    ) -> Result<(), FileTableError> {
        let from_key = self.key_of(from);
        let to_key = self.key_of(to);
        let write = self.database.begin_write()?;
        {
            let mut tables = WriteTables::open(&write)?;
            if to_key != from_key {
                for (old_key, id) in subtree(&tables.ids, share, &to_key)? {
                    tables.remove(share, &old_key, id)?;
                }
            }
            let moved = subtree(&tables.ids, share, &from_key)?;
            for (old_key, id) in &moved {
                tables.ids.remove((share.as_str(), old_key.as_str()))?;
                let old_path = tables.locations.get(*id)?.map_or_else(
                    || from.clone(),
                    |l| RelativePath::from_stored(l.value().1.to_owned()),
                );
                let new_path = old_path.moved(from, to);
                tables
                    .ids
                    .insert((share.as_str(), self.key_of(&new_path).as_str()), *id)?;
                tables
                    .locations
                    .insert(*id, (share.as_str(), new_path.as_stored()))?;
            }
        }
        write.commit()?;
        Ok(())
    }

    fn key_of(&self, path: &RelativePath) -> String {
        match self.name_case {
            NameCase::Sensitive => path.as_stored().to_owned(),
            NameCase::Insensitive => path.as_stored().to_lowercase(),
        }
    }

    fn known_files(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Option<Vec<StoredFile>>, FileTableError> {
        let read = self.database.begin_read()?;
        let ids = match read.open_table(IDS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let generations = match read.open_table(GENERATIONS) {
            Ok(table) => Some(table),
            Err(redb::TableError::TableDoesNotExist(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let mut found = Vec::with_capacity(paths.len());
        for path in paths {
            let Some(id) = ids.get((share.as_str(), self.key_of(path).as_str()))? else {
                return Ok(None);
            };
            let id = id.value();
            let generation = match &generations {
                Some(table) => table.get(id)?.map_or(UNWRITTEN, |g| g.value()),
                None => UNWRITTEN,
            };
            found.push(StoredFile {
                id: FileId(id),
                generation,
            });
        }
        Ok(Some(found))
    }

    fn assign_ids(
        &self,
        share: &ShareName,
        paths: &[RelativePath],
    ) -> Result<Vec<StoredFile>, FileTableError> {
        let write = self.database.begin_write()?;
        let assigned = {
            let mut tables = WriteTables::open(&write)?;
            let mut counters = write.open_table(COUNTERS)?;
            let mut next = counters.get(NEXT_ID)?.map_or(FIRST_ID, |id| id.value());
            let mut assigned = Vec::with_capacity(paths.len());
            for path in paths {
                let key = self.key_of(path);
                let existing = tables
                    .ids
                    .get((share.as_str(), key.as_str()))?
                    .map(|id| id.value());
                let stored = match existing {
                    Some(id) => StoredFile {
                        id: FileId(id),
                        generation: tables.generations.get(id)?.map_or(UNWRITTEN, |g| g.value()),
                    },
                    None => {
                        let id = next;
                        next += 1;
                        tables.ids.insert((share.as_str(), key.as_str()), id)?;
                        tables
                            .locations
                            .insert(id, (share.as_str(), path.as_stored()))?;
                        StoredFile {
                            id: FileId(id),
                            generation: UNWRITTEN,
                        }
                    }
                };
                assigned.push(stored);
            }
            counters.insert(NEXT_ID, next)?;
            assigned
        };
        write.commit()?;
        Ok(assigned)
    }
}

struct WriteTables<'txn> {
    ids: Table<'txn, (&'static str, &'static str), u64>,
    locations: Table<'txn, u64, (&'static str, &'static str)>,
    generations: Table<'txn, u64, u64>,
}

impl<'txn> WriteTables<'txn> {
    fn open(write: &'txn WriteTransaction) -> Result<Self, FileTableError> {
        Ok(Self {
            ids: write.open_table(IDS)?,
            locations: write.open_table(LOCATIONS)?,
            generations: write.open_table(GENERATIONS)?,
        })
    }

    fn remove(&mut self, share: &ShareName, key: &str, id: u64) -> Result<(), FileTableError> {
        self.ids.remove((share.as_str(), key))?;
        self.locations.remove(id)?;
        self.generations.remove(id)?;
        Ok(())
    }
}

fn subtree(
    ids: &Table<'_, (&'static str, &'static str), u64>,
    share: &ShareName,
    key: &str,
) -> Result<Vec<(String, u64)>, FileTableError> {
    let mut found = Vec::new();
    for item in ids.range((share.as_str(), key)..)? {
        let (stored_key, id) = item?;
        let (stored_share, stored_path) = stored_key.value();
        if stored_share != share.as_str() || !stored_path.starts_with(key) {
            break;
        }
        let rest = &stored_path[key.len()..];
        if key.is_empty() || rest.is_empty() || rest.starts_with('/') {
            found.push((stored_path.to_owned(), id.value()));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use netfiles_proto::{FileId, NameCase, ShareName};

    use super::{FileLocation, FileTable};
    use crate::relative_path::RelativePath;

    fn share(name: &str) -> ShareName {
        ShareName::try_from(name.to_string()).unwrap()
    }

    fn path(text: &str) -> RelativePath {
        text.split('/')
            .fold(RelativePath::root(), |path, name| path.join(name))
    }

    fn table(dir: &tempfile::TempDir, name_case: NameCase) -> FileTable {
        FileTable::open(&dir.path().join("files.redb"), name_case).unwrap()
    }

    #[test]
    fn ids_are_stable_and_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state").join("files.redb");
        let docs = path("docs");
        let first = {
            let table = FileTable::open(&file, NameCase::Sensitive).unwrap();
            let id = table.file_at(&share("storage"), &docs).unwrap().id;
            assert_eq!(table.file_at(&share("storage"), &docs).unwrap().id, id);
            id
        };
        let reopened = FileTable::open(&file, NameCase::Sensitive).unwrap();
        assert_eq!(
            reopened.file_at(&share("storage"), &docs).unwrap().id,
            first
        );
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
        let table = table(&dir, NameCase::Sensitive);
        let root = RelativePath::root();
        let a = table.file_at(&share("a"), &root).unwrap().id;
        let b = table.file_at(&share("b"), &root).unwrap().id;
        assert_ne!(a, b);
    }

    #[test]
    fn batches_mix_known_and_new_paths() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Sensitive);
        let storage = share("storage");
        let known = table.file_at(&storage, &path("known")).unwrap().id;
        let files = table
            .files_at(&storage, &[path("known"), path("new")])
            .unwrap();
        assert_eq!(files[0].id, known);
        assert_ne!(files[1].id, known);
    }

    #[test]
    fn known_file_never_assigns_ids() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Insensitive);
        let storage = share("storage");
        assert_eq!(table.known_file(&storage, &path("Docs")).unwrap(), None);
        assert_eq!(table.known_file(&storage, &path("Docs")).unwrap(), None);
        let id = table.file_at(&storage, &path("Docs")).unwrap().id;
        assert_eq!(table.known_file(&storage, &path("docs")).unwrap(), Some(id));
    }

    #[test]
    fn unknown_ids_have_no_location() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            table(&dir, NameCase::Sensitive)
                .location(FileId(99))
                .unwrap(),
            None
        );
    }

    #[test]
    fn generations_start_at_zero_and_grow() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Sensitive);
        let storage = share("storage");
        let file = table.file_at(&storage, &path("f")).unwrap();
        assert_eq!(file.generation, 0);
        assert_eq!(table.bump_generation(file.id).unwrap(), 1);
        assert_eq!(table.bump_generation(file.id).unwrap(), 2);
        assert_eq!(table.file_at(&storage, &path("f")).unwrap().generation, 2);
    }

    #[test]
    fn insensitive_hosts_share_ids_across_case() {
        let dir = tempfile::tempdir().unwrap();
        let storage = share("storage");
        let insensitive = table(&dir, NameCase::Insensitive);
        let lower = insensitive
            .file_at(&storage, &path("docs/a.txt"))
            .unwrap()
            .id;
        assert_eq!(
            insensitive
                .file_at(&storage, &path("Docs/A.TXT"))
                .unwrap()
                .id,
            lower
        );
        let other = tempfile::tempdir().unwrap();
        let sensitive = table(&other, NameCase::Sensitive);
        let a = sensitive.file_at(&storage, &path("docs")).unwrap().id;
        assert_ne!(sensitive.file_at(&storage, &path("Docs")).unwrap().id, a);
    }

    #[test]
    fn rename_moves_the_subtree_and_keeps_ids() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Sensitive);
        let storage = share("storage");
        let dir_id = table.file_at(&storage, &path("a")).unwrap().id;
        let child = table.file_at(&storage, &path("a/b/c.txt")).unwrap().id;
        let sibling = table.file_at(&storage, &path("a.txt")).unwrap().id;
        table.rename(&storage, &path("a"), &path("z/new")).unwrap();
        assert_eq!(table.file_at(&storage, &path("z/new")).unwrap().id, dir_id);
        assert_eq!(
            table.file_at(&storage, &path("z/new/b/c.txt")).unwrap().id,
            child
        );
        assert_eq!(
            table.location(child).unwrap().unwrap().path,
            path("z/new/b/c.txt")
        );
        assert_eq!(table.file_at(&storage, &path("a.txt")).unwrap().id, sibling);
        assert_ne!(table.file_at(&storage, &path("a")).unwrap().id, dir_id);
    }

    #[test]
    fn rename_over_an_existing_path_drops_the_replaced_id() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Sensitive);
        let storage = share("storage");
        let source = table.file_at(&storage, &path("new.tmp")).unwrap().id;
        let replaced = table.file_at(&storage, &path("config")).unwrap().id;
        table
            .rename(&storage, &path("new.tmp"), &path("config"))
            .unwrap();
        assert_eq!(table.file_at(&storage, &path("config")).unwrap().id, source);
        assert_eq!(table.location(replaced).unwrap(), None);
    }

    #[test]
    fn case_only_rename_keeps_the_id_on_insensitive_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Insensitive);
        let storage = share("storage");
        let id = table.file_at(&storage, &path("readme")).unwrap().id;
        table
            .rename(&storage, &path("readme"), &path("README"))
            .unwrap();
        assert_eq!(table.file_at(&storage, &path("README")).unwrap().id, id);
        assert_eq!(table.location(id).unwrap().unwrap().path, path("README"));
    }

    #[test]
    fn forget_removes_the_subtree_only() {
        let dir = tempfile::tempdir().unwrap();
        let table = table(&dir, NameCase::Sensitive);
        let storage = share("storage");
        let child = table.file_at(&storage, &path("old/x")).unwrap().id;
        let neighbour = table.file_at(&storage, &path("older")).unwrap().id;
        table.forget(&storage, &path("old")).unwrap();
        assert_eq!(table.location(child).unwrap(), None);
        assert!(table.location(neighbour).unwrap().is_some());
    }
}
