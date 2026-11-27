use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cap_primitives::fs::SystemTimeSpec;
use cap_std::fs::Dir;
use netfiles_proto::TimeChange;

pub fn set_mtime(dir: &Dir, path: &Path, change: TimeChange) -> io::Result<()> {
    let spec = match change {
        TimeChange::Now => SystemTimeSpec::SymbolicNow,
        TimeChange::At { mtime_ns } => {
            let time = time_of(mtime_ns).ok_or(io::ErrorKind::InvalidInput)?;
            SystemTimeSpec::Absolute(cap_primitives::time::SystemTime::from_std(time))
        }
    };
    let start = dir.try_clone()?.into_std_file();
    cap_primitives::fs::set_times_nofollow(&start, path, None, Some(spec))
}

fn time_of(mtime_ns: i64) -> Option<SystemTime> {
    let offset = Duration::from_nanos(mtime_ns.unsigned_abs());
    if mtime_ns >= 0 {
        UNIX_EPOCH.checked_add(offset)
    } else {
        UNIX_EPOCH.checked_sub(offset)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::time_of;

    #[test]
    fn converts_nanoseconds_on_both_sides_of_the_epoch() {
        assert_eq!(
            time_of(1_500),
            Some(UNIX_EPOCH + Duration::from_nanos(1_500))
        );
        assert_eq!(
            time_of(-2_000_000_000),
            Some(UNIX_EPOCH - Duration::from_secs(2))
        );
    }
}
