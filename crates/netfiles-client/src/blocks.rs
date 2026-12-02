use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use netfiles_proto::{FileId, FileVersion};

use crate::ClientError;

pub const BLOCK_SIZE: u64 = 1024 * 1024;
const PARTIAL_SUFFIX: &str = ".part";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockIndex(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockKey {
    pub file: FileId,
    pub index: BlockIndex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheLimit(pub u64);

#[derive(Debug, Clone)]
pub struct BlockCacheSettings {
    pub dir: PathBuf,
    pub limit: CacheLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheUsage {
    pub used: u64,
    pub limit: CacheLimit,
}

pub struct BlockStore {
    dir: PathBuf,
    limit: CacheLimit,
    table: Mutex<BlockTable>,
}

#[derive(Default)]
struct BlockTable {
    blocks: BTreeMap<BlockKey, StoredBlock>,
    recency: BTreeMap<u64, BlockKey>,
    used: u64,
    clock: u64,
}

#[derive(Debug, Clone, Copy)]
struct StoredBlock {
    version: FileVersion,
    len: u64,
    last_used: u64,
}

struct FoundBlock {
    key: BlockKey,
    version: FileVersion,
    len: u64,
    modified: SystemTime,
}

impl BlockStore {
    pub fn open(settings: &BlockCacheSettings) -> Result<Self, ClientError> {
        let failed = |source| ClientError::Cache {
            path: settings.dir.clone(),
            source,
        };
        std::fs::create_dir_all(&settings.dir).map_err(failed)?;
        let mut found = scan(&settings.dir).map_err(failed)?;
        found.sort_by_key(|block| block.modified);
        let store = Self {
            dir: settings.dir.clone(),
            limit: settings.limit,
            table: Mutex::default(),
        };
        let mut evicted = Vec::new();
        {
            let mut table = store.table();
            for block in found {
                if let Some(older) = table.insert(block.key, block.version, block.len) {
                    evicted.push((block.key, older));
                }
            }
            evicted.extend(table.evict_beyond(store.limit));
        }
        store.remove_files(&evicted);
        Ok(store)
    }

    pub fn usage(&self) -> CacheUsage {
        CacheUsage {
            used: self.table().used,
            limit: self.limit,
        }
    }

    pub async fn get(&self, key: BlockKey, version: FileVersion) -> Option<Vec<u8>> {
        {
            let mut table = self.table();
            let stored = table.blocks.get(&key)?;
            if stored.version != version {
                return None;
            }
            table.touch(key);
        }
        tokio::fs::read(self.path_of(key, version)).await.ok()
    }

    pub async fn put(&self, key: BlockKey, version: FileVersion, bytes: &[u8]) {
        if bytes.len() as u64 > self.limit.0 {
            return;
        }
        if let Err(error) = self.write_block(key, version, bytes).await {
            tracing::debug!(%error, "cannot store block in cache");
            return;
        }
        let evicted = {
            let mut table = self.table();
            let mut evicted: Vec<_> = table
                .insert(key, version, bytes.len() as u64)
                .map(|older| (key, older))
                .into_iter()
                .collect();
            evicted.extend(table.evict_beyond(self.limit));
            evicted
        };
        self.remove_files(&evicted);
    }

    pub fn forget_file(&self, file: FileId) {
        let removed = self.table().remove_file(file);
        self.remove_files(&removed);
    }

    async fn write_block(
        &self,
        key: BlockKey,
        version: FileVersion,
        bytes: &[u8],
    ) -> io::Result<()> {
        let path = self.path_of(key, version);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut partial = path.clone().into_os_string();
        partial.push(PARTIAL_SUFFIX);
        tokio::fs::write(&partial, bytes).await?;
        tokio::fs::rename(&partial, &path).await
    }

    fn remove_files(&self, blocks: &[(BlockKey, FileVersion)]) {
        for (key, version) in blocks {
            let _ = std::fs::remove_file(self.path_of(*key, *version));
        }
    }

    fn path_of(&self, key: BlockKey, version: FileVersion) -> PathBuf {
        self.dir
            .join(format!("{:016x}", key.file.0))
            .join(block_file_name(key.index, version))
    }

    fn table(&self) -> MutexGuard<'_, BlockTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl BlockTable {
    fn insert(&mut self, key: BlockKey, version: FileVersion, len: u64) -> Option<FileVersion> {
        self.clock += 1;
        let stored = StoredBlock {
            version,
            len,
            last_used: self.clock,
        };
        self.recency.insert(self.clock, key);
        self.used += len;
        let replaced = self.blocks.insert(key, stored)?;
        self.recency.remove(&replaced.last_used);
        self.used -= replaced.len;
        (replaced.version != version).then_some(replaced.version)
    }

    fn touch(&mut self, key: BlockKey) {
        self.clock += 1;
        let clock = self.clock;
        if let Some(stored) = self.blocks.get_mut(&key) {
            self.recency.remove(&stored.last_used);
            stored.last_used = clock;
            self.recency.insert(clock, key);
        }
    }

    fn remove(&mut self, key: BlockKey) -> Option<FileVersion> {
        let stored = self.blocks.remove(&key)?;
        self.recency.remove(&stored.last_used);
        self.used -= stored.len;
        Some(stored.version)
    }

    fn remove_file(&mut self, file: FileId) -> Vec<(BlockKey, FileVersion)> {
        let first = BlockKey {
            file,
            index: BlockIndex(0),
        };
        let keys: Vec<BlockKey> = self
            .blocks
            .range(first..)
            .take_while(|(key, _)| key.file == file)
            .map(|(key, _)| *key)
            .collect();
        keys.into_iter()
            .filter_map(|key| Some((key, self.remove(key)?)))
            .collect()
    }

    fn evict_beyond(&mut self, limit: CacheLimit) -> Vec<(BlockKey, FileVersion)> {
        let mut evicted = Vec::new();
        while self.used > limit.0 {
            let Some((_, key)) = self.recency.pop_first() else {
                break;
            };
            if let Some(stored) = self.blocks.remove(&key) {
                self.used -= stored.len;
                evicted.push((key, stored.version));
            }
        }
        evicted
    }
}

fn block_file_name(index: BlockIndex, version: FileVersion) -> String {
    format!(
        "{}.{}.{}.{}",
        index.0, version.generation, version.mtime_ns, version.size
    )
}

fn parse_block_file_name(name: &str) -> Option<(BlockIndex, FileVersion)> {
    let mut parts = name.split('.');
    let index = parts.next()?.parse().ok()?;
    let generation = parts.next()?.parse().ok()?;
    let mtime_ns = parts.next()?.parse().ok()?;
    let size = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((
        BlockIndex(index),
        FileVersion {
            mtime_ns,
            size,
            generation,
        },
    ))
}

fn scan(dir: &Path) -> io::Result<Vec<FoundBlock>> {
    let mut found = Vec::new();
    for file_dir in std::fs::read_dir(dir)? {
        let file_dir = file_dir?;
        let Some(file) = file_dir
            .file_name()
            .to_str()
            .and_then(|name| u64::from_str_radix(name, 16).ok())
        else {
            continue;
        };
        if !file_dir.file_type()?.is_dir() {
            continue;
        }
        for block in std::fs::read_dir(file_dir.path())? {
            let block = block?;
            let parsed = block.file_name().to_str().and_then(parse_block_file_name);
            let Some((index, version)) = parsed else {
                let _ = std::fs::remove_file(block.path());
                continue;
            };
            let metadata = block.metadata()?;
            found.push(FoundBlock {
                key: BlockKey {
                    file: FileId(file),
                    index,
                },
                version,
                len: metadata.len(),
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use netfiles_proto::{FileId, FileVersion};

    use super::{
        BlockCacheSettings, BlockIndex, BlockKey, BlockStore, CacheLimit, block_file_name,
        parse_block_file_name,
    };

    fn version(generation: u64) -> FileVersion {
        FileVersion {
            mtime_ns: -7,
            size: 10,
            generation,
        }
    }

    fn key(file: u64, index: u64) -> BlockKey {
        BlockKey {
            file: FileId(file),
            index: BlockIndex(index),
        }
    }

    fn store(dir: &tempfile::TempDir, limit: u64) -> BlockStore {
        BlockStore::open(&BlockCacheSettings {
            dir: dir.path().join("cache"),
            limit: CacheLimit(limit),
        })
        .unwrap()
    }

    #[test]
    fn file_names_round_trip() {
        let name = block_file_name(BlockIndex(3), version(2));
        assert_eq!(
            parse_block_file_name(&name),
            Some((BlockIndex(3), version(2)))
        );
        assert_eq!(parse_block_file_name("3.2.1.0.part"), None);
    }

    #[tokio::test]
    async fn serves_only_the_stored_version() {
        let dir = tempfile::tempdir().unwrap();
        let blocks = store(&dir, 1024);
        blocks.put(key(1, 0), version(1), b"hello").await;
        assert_eq!(
            blocks.get(key(1, 0), version(1)).await.as_deref(),
            Some(&b"hello"[..])
        );
        assert_eq!(blocks.get(key(1, 0), version(2)).await, None);
        blocks.put(key(1, 0), version(2), b"bye").await;
        assert_eq!(blocks.get(key(1, 0), version(1)).await, None);
        assert_eq!(blocks.usage().used, 3);
    }

    #[tokio::test]
    async fn evicts_the_least_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        let blocks = store(&dir, 10);
        blocks.put(key(1, 0), version(1), b"aaaa").await;
        blocks.put(key(2, 0), version(1), b"bbbb").await;
        assert!(blocks.get(key(1, 0), version(1)).await.is_some());
        blocks.put(key(3, 0), version(1), b"cccc").await;
        assert!(blocks.get(key(1, 0), version(1)).await.is_some());
        assert!(blocks.get(key(2, 0), version(1)).await.is_none());
        assert!(blocks.usage().used <= 10);
    }

    #[tokio::test]
    async fn survives_reopening_and_forgets_files() {
        let dir = tempfile::tempdir().unwrap();
        {
            let blocks = store(&dir, 1024);
            blocks.put(key(5, 0), version(1), b"first").await;
            blocks.put(key(5, 1), version(1), b"second").await;
            blocks.put(key(6, 0), version(1), b"other").await;
        }
        let blocks = store(&dir, 1024);
        assert_eq!(blocks.usage().used, 16);
        blocks.forget_file(FileId(5));
        assert!(blocks.get(key(5, 1), version(1)).await.is_none());
        assert!(blocks.get(key(6, 0), version(1)).await.is_some());
        assert_eq!(store(&dir, 1024).usage().used, 5);
    }
}
