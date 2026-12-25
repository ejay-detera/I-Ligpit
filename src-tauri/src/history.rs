use crate::config::{now_unix_ms, read_json_or_default, write_json_atomic};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionStatus {
    DryRun,
    Moved,
    Duplicate,
    NeedsReview,
    Undone,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp_ms: u64,
    pub file_name: String,
    pub source_path: PathBuf,
    pub destination_path: PathBuf,
    pub sha256: String,
    pub status: ActionStatus,
    pub reason: String,
    pub rule_id: Option<String>,
    pub duplicate_of: Option<PathBuf>,
    pub undone: bool,
    #[serde(default)]
    pub user_dropped: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_disk: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_folders: Vec<String>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryStore {
    pub entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    pub fn load(path: &Path) -> AppResult<Self> {
        read_json_or_default(path, Self::default)
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        write_json_atomic(path, self)
    }

    pub fn next_id(&self) -> String {
        format!("evt-{}-{}", now_unix_ms(), self.entries.len() + 1)
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.insert(0, entry);
    }

    pub fn find_mut(&mut self, id: &str) -> AppResult<&mut HistoryEntry> {
        self.entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| AppError::HistoryEntryNotFound(format!("History entry '{id}' not found")))
    }

    pub fn remove_by_id(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
    }

    pub fn pending_review_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.status == ActionStatus::NeedsReview && !e.undone)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn persists_history_atomically_and_tracks_needs_review_count() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("history.json");
        let mut store = HistoryStore::default();
        store.push(HistoryEntry {
            id: store.next_id(),
            timestamp_ms: now_unix_ms(),
            file_name: "unknown.png".into(),
            source_path: tmp.path().join("Downloads/unknown.png"),
            destination_path: tmp.path().join("SnapShelf/Not sure/unknown.png"),
            sha256: "abc123".into(),
            status: ActionStatus::NeedsReview,
            reason: "no rule matched".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            suggested_folders: Vec::new(),
        });
        assert_eq!(store.pending_review_count(), 1);
        store.save(&file).unwrap();

        let reloaded = HistoryStore::load(&file).unwrap();
        assert_eq!(reloaded.entries.len(), 1);
        assert_eq!(reloaded.pending_review_count(), 1);
    }

    #[test]
    fn missing_entry_returns_typed_error() {
        let mut store = HistoryStore::default();
        assert!(matches!(
            store.find_mut("evt-missing"),
            Err(AppError::HistoryEntryNotFound(_))
        ));
    }
}
