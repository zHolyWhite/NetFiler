use std::time::{SystemTime, UNIX_EPOCH};

use fuser::{Errno, TimeOrNow};
use netfiles_client::{AttrChanges, TimeChange, UnixMode};

use crate::attr::MountOwner;

pub struct RequestedAttrs {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub size: Option<u64>,
    pub mode: Option<u32>,
    pub mtime: Option<TimeOrNow>,
}

pub fn attr_changes(requested: RequestedAttrs, owner: MountOwner) -> Result<AttrChanges, Errno> {
    if !owner.accepts(requested.uid, requested.gid) {
        return Err(Errno::EPERM);
    }
    Ok(AttrChanges {
        size: requested.size,
        mode: requested.mode.map(UnixMode),
        mtime: requested.mtime.map(time_change),
    })
}

fn time_change(time: TimeOrNow) -> TimeChange {
    match time {
        TimeOrNow::Now => TimeChange::Now,
        TimeOrNow::SpecificTime(time) => TimeChange::At {
            mtime_ns: nanos_since_epoch(time),
        },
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

    use fuser::{Errno, TimeOrNow};
    use netfiles_client::{AttrChanges, TimeChange, UnixMode};

    use super::{RequestedAttrs, attr_changes};
    use crate::attr::MountOwner;

    fn requested() -> RequestedAttrs {
        RequestedAttrs {
            uid: None,
            gid: None,
            size: None,
            mode: None,
            mtime: None,
        }
    }

    #[test]
    fn translates_size_mode_and_times() {
        let owner = MountOwner::new(1000, 1000);
        let changes = attr_changes(
            RequestedAttrs {
                size: Some(3),
                mode: Some(0o600),
                mtime: Some(TimeOrNow::SpecificTime(UNIX_EPOCH + Duration::from_secs(2))),
                ..requested()
            },
            owner,
        )
        .unwrap();
        assert_eq!(
            changes,
            AttrChanges {
                size: Some(3),
                mode: Some(UnixMode(0o600)),
                mtime: Some(TimeChange::At {
                    mtime_ns: 2_000_000_000
                }),
            }
        );
    }

    #[test]
    fn ownership_can_only_stay_with_the_mount_owner() {
        let owner = MountOwner::new(1000, 100);
        let same = RequestedAttrs {
            uid: Some(1000),
            gid: Some(100),
            ..requested()
        };
        assert_eq!(attr_changes(same, owner), Ok(AttrChanges::default()));
        let other = RequestedAttrs {
            uid: Some(0),
            ..requested()
        };
        assert_eq!(attr_changes(other, owner), Err(Errno::EPERM));
    }
}
