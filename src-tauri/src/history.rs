use crate::config::{
    now_unix_ms, read_json_or_default, read_json_or_recover, write_json_atomic,
};
use crate::duplicates::{sha256_file_bounded, MAX_HASH_BYTES};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned_to: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at_ms: Option<u64>,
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

    pub fn load_or_recover(path: &Path) -> AppResult<(Self, Option<String>)> {
        read_json_or_recover(path, Self::default)
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        write_json_atomic(path, self)
    }

    pub fn next_id(&self) -> String {
        let seq = NEXT_EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("evt-{}-{seq}", now_unix_ms())
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.insert(0, entry);
    }

    pub fn locate_undone(&mut self, search_dirs: &[PathBuf]) -> HashSet<String> {
        let mut missing = HashSet::new();
        for entry in &mut self.entries {
            if !entry.undone || entry.reason.ends_with("moved to Recycle Bin") {
                if entry.undone {
                    missing.insert(entry.id.clone());
                }
                continue;
            }
            if entry.returned_to.as_ref().is_some_and(|path| path.is_file()) {
                continue;
            }
            let names = [
                entry.source_path.file_name().map(PathBuf::from),
                Some(PathBuf::from(&entry.file_name)),
            ];
            let found = std::iter::once(entry.source_path.clone())
                .chain(
                    search_dirs
                        .iter()
                        .flat_map(|dir| names.iter().flatten().map(|name| dir.join(name))),
                )
                .find(|path| {
                    path.is_file()
                        && (entry.sha256.is_empty()
                            || matches!(
                                sha256_file_bounded(path, MAX_HASH_BYTES),
                                Ok(Some(hash)) if hash == entry.sha256
                            ))
                });
            match found {
                Some(path) => entry.returned_to = Some(path),
                None => {
                    missing.insert(entry.id.clone());
                }
            }
        }
        missing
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
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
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

    #[test]
    fn next_id_never_collides_after_remove_by_id() {
        let mut store = HistoryStore::default();
        let make_entry = |id: String| HistoryEntry {
            id,
            timestamp_ms: 1,
            file_name: "f.pdf".into(),
            source_path: PathBuf::from("a"),
            destination_path: PathBuf::from("b"),
            sha256: String::new(),
            status: ActionStatus::Moved,
            reason: String::new(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        };
        let id1 = store.next_id();
        let id2 = store.next_id();
        store.push(make_entry(id1.clone()));
        store.push(make_entry(id2));
        store.remove_by_id(&id1);
        let id3 = store.next_id();
        assert!(store.entries.iter().all(|e| e.id != id3));
    }

    #[test]
    fn locate_undone_finds_where_the_file_really_is() {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let real = downloads.join("notes.docx");
        std::fs::write(&real, b"mine").unwrap();
        let hash = crate::duplicates::sha256_file(&real).unwrap();
        let entry = |id: &str, sha: &str, reason: &str| HistoryEntry {
            id: id.into(),
            timestamp_ms: 1,
            file_name: "notes.docx".into(),
            source_path: tmp.path().join("Not sure/notes.docx"),
            destination_path: tmp.path().join("Math/notes.docx"),
            sha256: sha.into(),
            status: ActionStatus::Undone,
            reason: reason.into(),
            rule_id: None,
            duplicate_of: None,
            undone: true,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        };
        let mut store = HistoryStore::default();
        store.push(entry("found", &hash, "moved manually"));
        store.push(entry("other-content", "different", "moved manually"));
        store.push(entry("recycled", &hash, "folder 'Math' moved to Recycle Bin"));

        let missing = store.locate_undone(std::slice::from_ref(&downloads));

        assert_eq!(store.find_mut("found").unwrap().returned_to, Some(real));
        assert!(!missing.contains("found"));
        assert!(missing.contains("other-content"));
        assert!(missing.contains("recycled"));
    }

    #[test]
    fn loads_legacy_history_without_undone_at_ms_and_persists_when_set() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("history.json");
        let legacy = serde_json::json!({
            "entries": [{
                "id": "evt-legacy",
                "timestamp_ms": 1000,
                "file_name": "old.pdf",
                "source_path": "C:/Downloads/old.pdf",
                "destination_path": "C:/Lib/School/old.pdf",
                "sha256": "abc",
                "status": "undone",
                "reason": "restored to Downloads",
                "rule_id": null,
                "duplicate_of": null,
                "undone": true
            }]
        });
        std::fs::write(&file, legacy.to_string()).unwrap();
        let mut loaded = HistoryStore::load(&file).unwrap();
        assert_eq!(loaded.entries[0].undone_at_ms, None);

        loaded.entries[0].undone_at_ms = Some(2500);
        loaded.save(&file).unwrap();
        let reloaded = HistoryStore::load(&file).unwrap();
        assert_eq!(reloaded.entries[0].undone_at_ms, Some(2500));
    }
}