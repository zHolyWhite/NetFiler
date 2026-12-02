use std::path::Path;
use std::sync::{Arc, Weak};

use netfiles_proto::InvalidationScope;
use notify::event::{Event, EventKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::changes::Change;
use crate::relative_path::RelativePath;
use crate::{Host, HostError, Share};

pub struct ShareWatchers {
    _watchers: Vec<RecommendedWatcher>,
}

impl Host {
    pub fn watch_shares(self: &Arc<Self>) -> Result<ShareWatchers, HostError> {
        let mut watchers = Vec::new();
        for share in self.shares() {
            let host = Arc::downgrade(self);
            let name = share.name().clone();
            let mut watcher = notify::recommended_watcher(move |event| {
                if let Ok(event) = event {
                    notice(&host, &name, &event);
                }
            })
            .map_err(|source| HostError::Watch {
                share: share.name().clone(),
                source,
            })?;
            watcher
                .watch(share.root_path(), RecursiveMode::Recursive)
                .map_err(|source| HostError::Watch {
                    share: share.name().clone(),
                    source,
                })?;
            watchers.push(watcher);
        }
        Ok(ShareWatchers {
            _watchers: watchers,
        })
    }

    fn local_change(&self, share: &Share, event: &Event) {
        if event.need_rescan() {
            self.publish(Change::Everything);
            return;
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        let mut changed = Vec::new();
        for path in &event.paths {
            let Some(relative) = relative_to(share.root_path(), path) else {
                continue;
            };
            if let Some(file) = self.known_file(share, &relative) {
                changed.push((file, InvalidationScope::Data));
            }
            if let Some(parent) = relative.parent().and_then(|p| self.known_file(share, &p)) {
                changed.push((parent, InvalidationScope::Children));
            }
        }
        self.publish_files(share.name(), &changed);
    }
}

fn notice(host: &Weak<Host>, share: &netfiles_proto::ShareName, event: &Event) {
    let Some(host) = host.upgrade() else {
        return;
    };
    if let Some(share) = host.share_named(share) {
        host.local_change(share, event);
    }
}

fn relative_to(root: &Path, path: &Path) -> Option<RelativePath> {
    let inside = path.strip_prefix(root).ok()?;
    inside
        .components()
        .try_fold(RelativePath::root(), |relative, component| {
            Some(relative.join(component.as_os_str().to_str()?))
        })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::relative_to;

    #[test]
    fn paths_inside_the_share_become_relative() {
        let root = PathBuf::from("share");
        let inside = root.join("docs").join("plan.md");
        assert_eq!(
            relative_to(&root, &inside).unwrap().as_stored(),
            "docs/plan.md"
        );
        assert_eq!(relative_to(&root, &root).unwrap().as_stored(), "");
        assert!(relative_to(&root, &PathBuf::from("elsewhere")).is_none());
    }
}
