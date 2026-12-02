use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use netfiles_proto::{Attrs, DirPage, Entry, FileId, InvalidationScope};

const TRUSTED_FOR: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Recent,
    AnyAge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Epoch(u64);

#[derive(Default)]
pub struct MetadataCache(Mutex<Known>);

#[derive(Default)]
struct Known {
    epoch: u64,
    attrs: HashMap<FileId, Stamped<Attrs>>,
    children: HashMap<FileId, HashMap<String, FileId>>,
    pages: HashMap<FileId, HashMap<Option<String>, Stamped<DirPage>>>,
}

struct Stamped<T> {
    value: T,
    stored: Instant,
}

impl<T: Clone> Stamped<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            stored: Instant::now(),
        }
    }

    fn usable(&self, freshness: Freshness) -> Option<T> {
        let usable = match freshness {
            Freshness::Recent => self.stored.elapsed() < TRUSTED_FOR,
            Freshness::AnyAge => true,
        };
        usable.then(|| self.value.clone())
    }
}

impl MetadataCache {
    pub fn epoch(&self) -> Epoch {
        Epoch(self.known().epoch)
    }

    pub fn attrs(&self, file: FileId, freshness: Freshness) -> Option<Attrs> {
        self.known().attrs.get(&file)?.usable(freshness)
    }

    pub fn entry(&self, parent: FileId, name: &str, freshness: Freshness) -> Option<Entry> {
        let known = self.known();
        let file = *known.children.get(&parent)?.get(name)?;
        let attrs = known.attrs.get(&file)?.usable(freshness)?;
        Some(Entry { file, attrs })
    }

    pub fn page(
        &self,
        dir: FileId,
        cursor: &Option<String>,
        freshness: Freshness,
    ) -> Option<DirPage> {
        self.known().pages.get(&dir)?.get(cursor)?.usable(freshness)
    }

    pub fn store_attrs(&self, since: Epoch, file: FileId, attrs: Attrs) {
        let mut known = self.known();
        if known.epoch == since.0 {
            known.attrs.insert(file, Stamped::new(attrs));
        }
    }

    pub fn store_entry(&self, since: Epoch, parent: FileId, name: &str, entry: Entry) {
        let mut known = self.known();
        if known.epoch == since.0 {
            known.remember(parent, name, entry);
        }
    }

    pub fn store_page(&self, since: Epoch, dir: FileId, cursor: Option<String>, page: &DirPage) {
        let mut known = self.known();
        if known.epoch != since.0 {
            return;
        }
        for listed in &page.entries {
            known.remember(dir, &listed.name, listed.entry);
        }
        known
            .pages
            .entry(dir)
            .or_default()
            .insert(cursor, Stamped::new(page.clone()));
    }

    pub fn invalidate(&self, file: FileId, scope: InvalidationScope) {
        let mut known = self.known();
        known.epoch += 1;
        known.attrs.remove(&file);
        if scope == InvalidationScope::Children {
            known.children.remove(&file);
            known.pages.remove(&file);
        }
    }

    pub fn clear(&self) {
        let mut known = self.known();
        let epoch = known.epoch + 1;
        *known = Known {
            epoch,
            ..Known::default()
        };
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    fn remember(&mut self, parent: FileId, name: &str, entry: Entry) {
        self.children
            .entry(parent)
            .or_default()
            .insert(name.to_owned(), entry.file);
        self.attrs.insert(entry.file, Stamped::new(entry.attrs));
    }
}

#[cfg(test)]
mod tests {
    use netfiles_proto::{
        Attrs, DirEntry, DirPage, Entry, FileId, FileKind, FileVersion, InvalidationScope, UnixMode,
    };

    use super::{Freshness, MetadataCache};

    fn attrs(size: u64) -> Attrs {
        Attrs {
            kind: FileKind::File,
            mode: UnixMode(0o644),
            version: FileVersion {
                mtime_ns: 1,
                size,
                generation: 0,
            },
        }
    }

    #[test]
    fn listings_answer_lookups_until_invalidated() {
        let cache = MetadataCache::default();
        let page = DirPage {
            entries: vec![DirEntry {
                name: "a.txt".into(),
                entry: Entry {
                    file: FileId(2),
                    attrs: attrs(3),
                },
            }],
            next_cursor: None,
        };
        cache.store_page(cache.epoch(), FileId(1), None, &page);
        let found = cache.entry(FileId(1), "a.txt", Freshness::Recent).unwrap();
        assert_eq!(found.file, FileId(2));
        assert!(cache.page(FileId(1), &None, Freshness::Recent).is_some());
        cache.invalidate(FileId(1), InvalidationScope::Children);
        assert!(cache.page(FileId(1), &None, Freshness::Recent).is_none());
        assert!(cache.entry(FileId(1), "a.txt", Freshness::Recent).is_none());
        assert!(cache.attrs(FileId(2), Freshness::Recent).is_some());
    }

    #[test]
    fn answers_from_before_an_invalidation_are_dropped() {
        let cache = MetadataCache::default();
        let before = cache.epoch();
        cache.invalidate(FileId(9), InvalidationScope::Data);
        cache.store_attrs(before, FileId(2), attrs(1));
        assert!(cache.attrs(FileId(2), Freshness::AnyAge).is_none());
        cache.store_attrs(cache.epoch(), FileId(2), attrs(1));
        assert_eq!(cache.attrs(FileId(2), Freshness::AnyAge), Some(attrs(1)));
    }

    #[test]
    fn clearing_forgets_everything() {
        let cache = MetadataCache::default();
        cache.store_attrs(cache.epoch(), FileId(2), attrs(1));
        cache.clear();
        assert!(cache.attrs(FileId(2), Freshness::AnyAge).is_none());
    }
}
