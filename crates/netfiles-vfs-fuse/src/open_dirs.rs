use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use netfiles_client::ListedEntry;

#[derive(Default)]
pub struct OpenDirs {
    next_handle: AtomicU64,
    listings: Mutex<HashMap<u64, Arc<Vec<ListedEntry>>>>,
}

impl OpenDirs {
    pub fn insert(&self, entries: Vec<ListedEntry>) -> u64 {
        let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(handle, Arc::new(entries));
        handle
    }

    pub fn get(&self, handle: u64) -> Option<Arc<Vec<ListedEntry>>> {
        self.lock().get(&handle).cloned()
    }

    pub fn remove(&self, handle: u64) {
        self.lock().remove(&handle);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Arc<Vec<ListedEntry>>>> {
        self.listings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
