use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const REPORT_INTERVAL: Duration = Duration::from_secs(5);
const RUNNING_WITHIN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "kebab-case")]
pub enum Report {
    Host {
        listen: String,
        shares: Vec<String>,
    },
    Mount {
        peer: String,
        share: String,
        path: String,
        address: String,
        connected: bool,
        cache_used: Option<u64>,
        cache_limit: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusEntry {
    pub pid: u32,
    pub updated_unix: u64,
    #[serde(default)]
    pub running: bool,
    #[serde(flatten)]
    pub report: Report,
}

pub struct StatusBoard {
    file: PathBuf,
}

impl StatusBoard {
    pub fn new(status_dir: &Path, name: &str) -> Self {
        Self {
            file: status_dir.join(format!("{name}.json")),
        }
    }

    pub fn publish(&self, report: Report) {
        let entry = StatusEntry {
            pid: std::process::id(),
            updated_unix: now_unix(),
            running: true,
            report,
        };
        if let Err(error) = self.write(&entry) {
            tracing::debug!(%error, "cannot write status file");
        }
    }

    pub fn withdraw(&self) {
        let _ = std::fs::remove_file(&self.file);
    }

    fn write(&self, entry: &StatusEntry) -> std::io::Result<()> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let partial = self.file.with_extension("json.part");
        std::fs::write(&partial, serde_json::to_vec_pretty(entry)?)?;
        std::fs::rename(partial, &self.file)
    }
}

pub fn read_all(status_dir: &Path) -> Vec<StatusEntry> {
    let Ok(listing) = std::fs::read_dir(status_dir) else {
        return Vec::new();
    };
    let now = now_unix();
    let mut entries: Vec<StatusEntry> = listing
        .filter_map(Result::ok)
        .filter(|item| item.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|item| std::fs::read(item.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<StatusEntry>(&bytes).ok())
        .map(|mut entry| {
            entry.running = now.saturating_sub(entry.updated_unix) <= RUNNING_WITHIN.as_secs();
            entry
        })
        .collect();
    entries.sort_by_key(|entry| match &entry.report {
        Report::Host { .. } => (0, String::new()),
        Report::Mount { peer, share, .. } => (1, format!("{peer}/{share}")),
    });
    entries
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::{Report, StatusBoard, read_all};

    #[test]
    fn published_reports_are_read_back_as_running() {
        let dir = tempfile::tempdir().unwrap();
        let board = StatusBoard::new(dir.path(), "host");
        board.publish(Report::Host {
            listen: "0.0.0.0:7443".into(),
            shares: vec!["storage".into()],
        });
        let entries = read_all(dir.path());
        assert_eq!(entries.len(), 1);
        assert!(entries[0].running);
        board.withdraw();
        assert!(read_all(dir.path()).is_empty());
    }
}
