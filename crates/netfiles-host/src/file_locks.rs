use std::sync::{Mutex, MutexGuard, PoisonError};

use netfiles_proto::FileId;

const STRIPES: u64 = 64;

pub struct FileLocks(Vec<Mutex<()>>);

impl FileLocks {
    pub fn new() -> Self {
        Self((0..STRIPES).map(|_| Mutex::new(())).collect())
    }

    pub fn hold(&self, file: FileId) -> MutexGuard<'_, ()> {
        let stripe = (file.0 % STRIPES) as usize;
        self.0[stripe]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
