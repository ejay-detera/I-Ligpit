use crate::config::{
    normalized_path_key, read_json_or_default, read_json_or_recover, write_json_atomic,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

const HASH_BUFFER_SIZE: usize = 64 * 1024;
pub const MAX_HASH_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(untagged)]
enum PathOrPaths {
    One(PathBuf),
    Many(Vec<PathBuf>),
}

fn deserialize_entries<'de, D>(deserializer: D) -> Result<HashMap<String, Vec<PathBuf>>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw: HashMap<String, PathOrPaths> = HashMap::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|(k, v)| match v {
            PathOrPaths::One(p) => (k, vec![p]),
            PathOrPaths::Many(ps) => (k, ps),
        })
        .collect())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HashIndex {
    #[serde(deserialize_with = "deserialize_entries")]
    entries: HashMap<String, Vec<PathBuf>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashOutcome {
    Ready(Option<String>),
    Cancelled,
}

pub fn sha256_file_bounded(path: &Path, max_bytes: u64) -> AppResult<Option<String>> {
    match sha256_file_bounded_cancellable(path, max_bytes, &AtomicBool::new(false))? {
        HashOutcome::Ready(digest) => Ok(digest),
        HashOutcome::Cancelled => Ok(None),
    }
}

pub fn sha256_file_bounded_cancellable(
    path: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
) -> AppResult<HashOutcome> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(HashOutcome::Cancelled);
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| AppError::io_or_locked("inspect file size before hashing", path, e))?;
    if meta.len() > max_bytes {
        return Ok(HashOutcome::Ready(None));
    }
    match sha256_file_cancellable(path, Some(cancel))? {
        Some(digest) => Ok(HashOutcome::Ready(Some(digest))),
        None => Ok(HashOutcome::Cancelled),
    }
}

pub fn sha256_file(path: &Path) -> AppResult<String> {
    sha256_file_cancellable(path, None)?
        .ok_or_else(|| AppError::Io("Hashing unexpectedly interrupted".to_string()))
}

fn sha256_file_cancellable(path: &Path, cancel: Option<&AtomicBool>) -> AppResult<Option<String>> {
    let file =
        File::open(path).map_err(|e| AppError::io_or_locked("open file for hashing", path, e))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; HASH_BUFFER_SIZE];
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Ok(None);
        }
        let read = reader
            .read(&mut buf)
            .map_err(|e| AppError::io_or_locked("read file for hashing", path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(Some(out))
}

impl HashIndex {
    pub fn load(path: &Path) -> AppResult<Self> {
        read_json_or_default(path, Self::default)
    }

    pub fn load_or_recover(path: &Path) -> AppResult<(Self, Option<String>)> {
        read_json_or_recover(path, Self::default)
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        write_json_atomic(path, self)
    }

    pub fn find_existing_original(&mut self, hash: &str, candidate: &Path) -> Option<PathBuf> {
        let candidate_key = normalized_path_key(candidate);
        let mut stale_paths = Vec::new();
        let mut rehashed_updates = Vec::new();
        let mut matched = None;

        if let Some(paths) = self.entries.get(hash) {
            for p in paths {
                if !p.is_file() {
                    stale_paths.push(p.clone());
                    continue;
                }
                if normalized_path_key(p) == candidate_key {
                    continue;
                }
                match sha256_file_bounded(p, MAX_HASH_BYTES) {
                    Ok(Some(actual)) if actual == hash => {
                        matched = Some(p.clone());
                        break;
                    }
                    Ok(Some(actual)) => {
                        stale_paths.push(p.clone());
                        rehashed_updates.push((actual, p.clone()));
                    }
                    Ok(None) | Err(_) => {}
                }
            }
        }

        if !stale_paths.is_empty()
            && let Some(paths) = self.entries.get_mut(hash)
        {
            let stale_keys: std::collections::HashSet<String> =
                stale_paths.iter().map(|p| normalized_path_key(p)).collect();
            paths.retain(|p| !stale_keys.contains(&normalized_path_key(p)));
            if paths.is_empty() {
                self.entries.remove(hash);
            }
        }
        for (new_hash, p) in rehashed_updates {
            self.record(new_hash, p);
        }

        matched
    }

    pub fn record(&mut self, hash: String, path: PathBuf) {
        let key = normalized_path_key(&path);
        let paths = self.entries.entry(hash).or_default();
        if !paths.iter().any(|p| normalized_path_key(p) == key) {
            paths.push(path);
        }
    }

    pub fn remove_if_path(&mut self, hash: &str, path: &Path) {
        let key = normalized_path_key(path);
        if let Some(paths) = self.entries.get_mut(hash) {
            paths.retain(|p| normalized_path_key(p) != key);
            if paths.is_empty() {
                self.entries.remove(hash);
            }
        }
    }

    pub fn matching_keys<F>(&self, mut predicate: F) -> std::collections::HashSet<String>
    where
        F: FnMut(&Path) -> bool,
    {
        self.entries
            .values()
            .flatten()
            .filter(|p| predicate(p))
            .map(|p| normalized_path_key(p))
            .collect()
    }

    pub fn remove_matching<F>(&mut self, mut predicate: F)
    where
        F: FnMut(&Path) -> bool,
    {
        self.entries.retain(|_, paths| {
            paths.retain(|p| !predicate(p));
            !paths.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn detects_identical_bytes_and_ignores_stale_index_entries() {
        let tmp = tempdir().unwrap();
        let original = tmp.path().join("notes.pdf");
        let duplicate = tmp.path().join("notes-copy.pdf");
        fs::write(&original, b"same lecture bytes").unwrap();
        fs::write(&duplicate, b"same lecture bytes").unwrap();

        let h1 = sha256_file(&original).unwrap();
        let h2 = sha256_file(&duplicate).unwrap();
        assert_eq!(h1, h2);

        let mut index = HashIndex::default();
        index.record(h1.clone(), original.clone());
        assert_eq!(
            index.find_existing_original(&h2, &duplicate),
            Some(original.clone())
        );

        fs::remove_file(&original).unwrap();
        assert_eq!(index.find_existing_original(&h2, &duplicate), None);
    }

    #[test]
    fn rehashes_original_before_flagging_duplicate() {
        let tmp = tempdir().unwrap();
        let original = tmp.path().join("notes.pdf");
        let incoming = tmp.path().join("notes-new.pdf");
        fs::write(&original, b"original version").unwrap();
        fs::write(&incoming, b"original version").unwrap();

        let old_hash = sha256_file(&original).unwrap();
        let mut index = HashIndex::default();
        index.record(old_hash.clone(), original.clone());

        fs::write(&original, b"edited after sorting").unwrap();
        assert_eq!(index.find_existing_original(&old_hash, &incoming), None);
    }

    #[test]
    fn normalizes_paths_preserves_original_and_loads_legacy_format() {
        let tmp = tempdir().unwrap();
        let orig = tmp.path().join("Original.pdf");
        let second = tmp.path().join("Secondary.pdf");
        let third = tmp.path().join("Third.pdf");
        fs::write(&orig, b"same").unwrap();
        fs::write(&second, b"same").unwrap();
        fs::write(&third, b"same").unwrap();

        let hash = sha256_file(&orig).unwrap();
        let legacy_json = serde_json::json!({
            "entries": {
                hash.clone(): orig.to_string_lossy().to_string()
            }
        });
        let mut index: HashIndex = serde_json::from_value(legacy_json).unwrap();

        #[cfg(windows)]
        {
            let unc_upper = PathBuf::from(format!(r"\\?\{}", orig.to_string_lossy().to_uppercase()));
            assert_eq!(index.find_existing_original(&hash, &unc_upper), None);
        }

        index.record(hash.clone(), second.clone());
        assert_eq!(
            index.find_existing_original(&hash, &third),
            Some(orig.clone())
        );

        index.remove_if_path(&hash, &second);
        assert_eq!(
            index.find_existing_original(&hash, &third),
            Some(orig.clone())
        );
    }

    #[test]
    fn hashing_missing_file_returns_typed_error() {
        let tmp = tempdir().unwrap();
        let err = sha256_file(&tmp.path().join("missing.bin"));
        assert!(matches!(err, Err(AppError::Io(_))));
    }

    #[test]
    fn bounded_hash_skips_files_exceeding_byte_limit() {
        let tmp = tempdir().unwrap();
        let big = tmp.path().join("large.bin");
        fs::write(&big, vec![42u8; 256]).unwrap();
        assert_eq!(sha256_file_bounded(&big, 128).unwrap(), None);
        assert!(sha256_file_bounded(&big, 512).unwrap().is_some());
    }

    #[test]
    fn cancellable_hash_stops_on_signal_and_matches_when_uncancelled() {
        let tmp = tempdir().unwrap();
        let sample = tmp.path().join("sample.bin");
        fs::write(&sample, vec![7u8; 1024]).unwrap();

        let cancelled = AtomicBool::new(true);
        assert_eq!(
            sha256_file_bounded_cancellable(&sample, 4096, &cancelled).unwrap(),
            HashOutcome::Cancelled
        );

        let active = AtomicBool::new(false);
        let expected = sha256_file(&sample).unwrap();
        assert_eq!(
            sha256_file_bounded_cancellable(&sample, 4096, &active).unwrap(),
            HashOutcome::Ready(Some(expected))
        );
    }

    #[cfg(windows)]
    #[test]
    fn hashing_exclusively_locked_file_returns_friendly_file_locked_error() {
        use std::os::windows::fs::OpenOptionsExt;

        let tmp = tempdir().unwrap();
        let locked = tmp.path().join("open_report.pdf");
        fs::write(&locked, b"secret bytes").unwrap();
        let _guard = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();

        let err = sha256_file_bounded(&locked, 4096).unwrap_err();
        assert!(matches!(err, AppError::FileLocked(_)));
        let msg = err.to_string();
        assert!(msg.contains("open_report.pdf is open in another program."));
        assert!(!msg.contains("os error 32"));
    }
}
