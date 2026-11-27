use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

const FIRST_WRITE_HANDLE: u64 = 1;

pub const READ_HANDLE: u64 = 0;

pub struct WriteHandles {
    next: AtomicU64,
    open: Mutex<HashSet<u64>>,
}

impl Default for WriteHandles {
    fn default() -> Self {
        Self {
            next: AtomicU64::new(FIRST_WRITE_HANDLE),
            open: Mutex::default(),
        }
    }
}

impl WriteHandles {
    pub fn insert(&self) -> u64 {
        let handle = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(handle);
        handle
    }

    pub fn is_open(&self, handle: u64) -> bool {
        self.lock().contains(&handle)
    }

    pub fn remove(&self, handle: u64) {
        self.lock().remove(&handle);
    }

    fn lock(&self) -> MutexGuard<'_, HashSet<u64>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::{READ_HANDLE, WriteHandles};

    #[test]
    fn write_handles_never_collide_with_the_read_handle() {
        let handles = WriteHandles::default();
        let first = handles.insert();
        let second = handles.insert();
        assert_ne!(first, READ_HANDLE);
        assert_ne!(first, second);
        assert!(handles.is_open(first));
        handles.remove(first);
        assert!(!handles.is_open(first));
        assert!(!handles.is_open(READ_HANDLE));
    }
}
