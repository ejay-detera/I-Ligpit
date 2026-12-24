use crate::config::{read_json_or_default, write_json_atomic};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

const HASH_BUFFER_SIZE: usize = 64 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HashIndex {
    entries: HashMap<String, PathBuf>,
}

pub fn sha256_file(path: &Path) -> AppResult<String> {
    let file = File::open(path).map_err(|e| AppError::io("open file for hashing", e))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; HASH_BUFFER_SIZE];
    loop {
        let read = reader
            .read(&mut buf)
            .map_err(|e| AppError::io("read file for hashing", e))?;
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
    Ok(out)
}

impl HashIndex {
    pub fn load(path: &Path) -> AppResult<Self> {
        read_json_or_default(path, Self::default)
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        write_json_atomic(path, self)
    }

    pub fn find_existing_original(&mut self, hash: &str, candidate: &Path) -> Option<PathBuf> {
        let existing = self.entries.get(hash)?.clone();
        if existing == candidate {
            return None;
        }
        if existing.exists() {
            return Some(existing);
        }
        self.entries.remove(hash);
        None
    }

    pub fn record(&mut self, hash: String, path: PathBuf) {
        self.entries.insert(hash, path);
    }

    pub fn remove_if_path(&mut self, hash: &str, path: &Path) {
        if self.entries.get(hash).is_some_and(|p| p == path) {
            self.entries.remove(hash);
        }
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
    fn hashing_missing_file_returns_typed_error() {
        let tmp = tempdir().unwrap();
        let err = sha256_file(&tmp.path().join("missing.bin"));
        assert!(matches!(err, Err(AppError::Io(_))));
    }
}
