use std::path::{Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use netfiles_proto::ShareName;

use crate::HostError;

pub struct Share {
    name: ShareName,
    root_path: PathBuf,
    root: Dir,
}

impl Share {
    pub fn open(name: ShareName, root_path: PathBuf) -> Result<Self, HostError> {
        let root = Dir::open_ambient_dir(&root_path, ambient_authority()).map_err(|source| {
            HostError::OpenShare {
                name: name.clone(),
                path: root_path.clone(),
                source,
            }
        })?;
        Ok(Self {
            name,
            root_path,
            root,
        })
    }

    pub fn name(&self) -> &ShareName {
        &self.name
    }

    pub(crate) fn root_path(&self) -> &Path {
        &self.root_path
    }

    pub(crate) fn dir(&self) -> &Dir {
        &self.root
    }
}
