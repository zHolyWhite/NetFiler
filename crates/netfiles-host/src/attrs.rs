use std::time::{SystemTime, UNIX_EPOCH};

use cap_std::fs::Metadata;
use netfiles_proto::{Attrs, FileKind, FileVersion, UnixMode};

const UNVERSIONED: u64 = 0;

pub fn shareable_kind(metadata: &Metadata) -> Option<FileKind> {
    let file_type = metadata.file_type();
    if file_type.is_dir() {
        Some(FileKind::Directory)
    } else if file_type.is_file() {
        Some(FileKind::File)
    } else {
        None
    }
}

pub fn attrs_of(kind: FileKind, metadata: &Metadata) -> Attrs {
    Attrs {
        kind,
        mode: mode_of(kind, metadata),
        version: FileVersion {
            mtime_ns: metadata
                .modified()
                .map(|time| nanos_since_epoch(time.into_std()))
                .unwrap_or_default(),
            size: metadata.len(),
            generation: UNVERSIONED,
        },
    }
}

#[cfg(unix)]
fn mode_of(_kind: FileKind, metadata: &Metadata) -> UnixMode {
    use cap_std::fs::MetadataExt;
    const PERMISSION_BITS: u32 = 0o7777;
    UnixMode(metadata.mode() & PERMISSION_BITS)
}

#[cfg(not(unix))]
fn mode_of(kind: FileKind, _metadata: &Metadata) -> UnixMode {
    const SYNTHETIC_FILE_MODE: UnixMode = UnixMode(0o644);
    const SYNTHETIC_DIRECTORY_MODE: UnixMode = UnixMode(0o755);
    match kind {
        FileKind::File => SYNTHETIC_FILE_MODE,
        FileKind::Directory => SYNTHETIC_DIRECTORY_MODE,
    }
}

fn nanos_since_epoch(time: SystemTime) -> i64 {
    let clamp = |nanos: u128| i64::try_from(nanos).unwrap_or(i64::MAX);
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => clamp(after.as_nanos()),
        Err(before) => -clamp(before.duration().as_nanos()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::nanos_since_epoch;

    #[test]
    fn converts_times_on_both_sides_of_the_epoch() {
        assert_eq!(
            nanos_since_epoch(UNIX_EPOCH + Duration::from_nanos(700)),
            700
        );
        assert_eq!(
            nanos_since_epoch(UNIX_EPOCH - Duration::from_secs(1)),
            -1_000_000_000
        );
    }
}
