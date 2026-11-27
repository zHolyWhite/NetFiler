use std::io;
use std::path::Path;

use cap_std::fs::{Dir, DirBuilder, OpenOptions};
use netfiles_proto::UnixMode;

#[cfg(unix)]
const PERMISSION_BITS: u32 = 0o7777;

#[cfg(unix)]
pub fn new_file_options(mode: UnixMode) -> OpenOptions {
    use cap_std::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .mode(mode.0 & PERMISSION_BITS);
    options
}

#[cfg(not(unix))]
pub fn new_file_options(_mode: UnixMode) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    options
}

#[cfg(unix)]
pub fn new_dir_builder(mode: UnixMode) -> DirBuilder {
    use cap_std::fs::DirBuilderExt;
    let mut builder = DirBuilder::new();
    builder.mode(mode.0 & PERMISSION_BITS);
    builder
}

#[cfg(not(unix))]
pub fn new_dir_builder(_mode: UnixMode) -> DirBuilder {
    DirBuilder::new()
}

#[cfg(unix)]
pub fn set_mode(dir: &Dir, path: &Path, mode: UnixMode) -> io::Result<()> {
    use cap_std::fs::{Permissions, PermissionsExt};
    dir.set_permissions(path, Permissions::from_mode(mode.0 & PERMISSION_BITS))
}

#[cfg(not(unix))]
pub fn set_mode(_dir: &Dir, _path: &Path, _mode: UnixMode) -> io::Result<()> {
    Ok(())
}
