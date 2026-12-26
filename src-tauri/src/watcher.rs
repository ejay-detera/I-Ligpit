use crate::config::normalized_path_key;
use crate::error::{AppError, AppResult};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(400);

const INCOMPLETE_EXTENSIONS: &[&str] = &[
    "crdownload",
    "part",
    "tmp",
    "opdownload",
    "partial",
    "download",
    "aria2",
    "fdmdownload",
    "tdownload",
    "idm",
    "bc!",
    "!ut",
    "!qb",
    "filepart",
];

const IGNORED_FILENAMES: &[&str] = &["desktop.ini", "thumbs.db", ".ds_store"];

#[derive(Clone, Default)]
pub struct InFlightSet {
    paths: Arc<Mutex<HashSet<String>>>,
}

pub struct InFlightGuard {
    key: String,
    paths: Arc<Mutex<HashSet<String>>>,
}

impl InFlightSet {
    pub fn try_acquire(&self, path: &Path) -> Option<InFlightGuard> {
        let key = normalized_path_key(path);
        let mut guard = self.paths.lock().ok()?;
        if !guard.insert(key.clone()) {
            return None;
        }
        Some(InFlightGuard {
            key,
            paths: Arc::clone(&self.paths),
        })
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.paths.lock() {
            guard.remove(&self.key);
        }
    }
}

#[derive(Default)]
pub struct DebounceMap {
    pending: HashMap<String, (PathBuf, Instant)>,
}

impl DebounceMap {
    pub fn record(&mut self, path: PathBuf, now: Instant, delay: Duration) {
        let key = normalized_path_key(&path);
        self.pending.insert(key, (path, now + delay));
    }

    pub fn next_wait(&self, now: Instant) -> Option<Duration> {
        self.pending
            .values()
            .map(|(_, due)| due.saturating_duration_since(now))
            .min()
    }

    pub fn pop_ready(&mut self, now: Instant) -> Vec<PathBuf> {
        let ready_keys: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, (_, due))| *due <= now)
            .map(|(k, _)| k.clone())
            .collect();
        let mut out = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some((path, _)) = self.pending.remove(&key) {
                out.push(path);
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

pub fn should_ignore_file(path: &Path) -> bool {
    let Some(name_os) = path.file_name() else {
        return true;
    };
    let name = name_os.to_string_lossy().to_lowercase();
    if name.starts_with("~$") || name.starts_with('.') || IGNORED_FILENAMES.contains(&name.as_str())
    {
        return true;
    }
    path.extension()
        .map(|e| {
            let ext = e.to_string_lossy().to_lowercase();
            INCOMPLETE_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

fn can_open_finished(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // share_mode(0) rejects active write handles even when FILE_SHARE_READ is set.
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(path).is_ok()
    }
}

pub fn wait_until_stable(path: &Path, attempts: usize, interval: Duration) -> AppResult<()> {
    if !path.is_file() {
        return Err(AppError::FileNotFound(format!(
            "Skipped non-file or missing path: {}",
            path.display()
        )));
    }
    let mut prev_len: Option<u64> = None;
    for _ in 0..attempts {
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                if !path.exists() {
                    return Err(AppError::FileNotFound(format!(
                        "File disappeared before sorting: {}",
                        path.display()
                    )));
                }
                if is_lock_error(&e) {
                    thread::sleep(interval);
                    continue;
                }
                return Err(AppError::io("inspect file metadata", e));
            }
        };
        let len = meta.len();
        let readable = can_open_finished(path);
        if readable && prev_len == Some(len) {
            return Ok(());
        }
        prev_len = Some(len);
        thread::sleep(interval);
    }
    Err(AppError::FileLocked(format!(
        "File is still changing or locked: {}",
        path.display()
    )))
}

pub fn is_lock_error(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32) | Some(33))
        || err.kind() == std::io::ErrorKind::PermissionDenied
}

pub fn list_candidate_files(dir: &Path) -> AppResult<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| AppError::io("read watched folder", e))? {
        let entry = entry.map_err(|e| AppError::io("read watched folder entry", e))?;
        let path = entry.path();
        if path.is_file() && !should_ignore_file(&path) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

pub fn start_watcher(
    dirs: &[PathBuf],
    ready_tx: Sender<PathBuf>,
) -> AppResult<(RecommendedWatcher, Vec<PathBuf>)> {
    let (raw_tx, raw_rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(raw_tx)
        .map_err(|e| AppError::Watcher(format!("Failed to initialize watcher: {e}")))?;

    let mut missing_dirs = Vec::new();
    for dir in dirs {
        if dir.is_dir() {
            watcher
                .watch(dir, RecursiveMode::NonRecursive)
                .map_err(|e| AppError::Watcher(format!("Failed to watch {}: {e}", dir.display())))?;
        } else {
            missing_dirs.push(dir.clone());
        }
    }

    thread::spawn(move || {
        let mut debouncer = DebounceMap::default();
        loop {
            let now = Instant::now();
            let recv_res = if let Some(wait) = debouncer.next_wait(now) {
                raw_rx.recv_timeout(wait.min(Duration::from_millis(100)))
            } else {
                match raw_rx.recv() {
                    Ok(ev) => Ok(ev),
                    Err(_) => Err(RecvTimeoutError::Disconnected),
                }
            };

            match recv_res {
                Ok(Ok(event)) => {
                    if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                        let event_now = Instant::now();
                        for path in event.paths {
                            if !should_ignore_file(&path) {
                                debouncer.record(path, event_now, DEBOUNCE_WINDOW);
                            }
                        }
                    }
                }
                Ok(Err(_)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }

            let flush_now = Instant::now();
            for path in debouncer.pop_ready(flush_now) {
                if path.is_file() && !should_ignore_file(&path) && ready_tx.send(path).is_err() {
                    return;
                }
            }
        }
    });

    Ok((watcher, missing_dirs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn ignores_incomplete_downloads_and_temp_files() {
        for p in [
            "lecture.pdf.crdownload",
            "video.mp4.part",
            "file.tmp",
            "dl.opdownload",
            "setup.fdmdownload",
            "archive.tdownload",
            "iso.idm",
            "torrent.!qb",
            "movie.bc!",
            "~$report.docx",
            "desktop.ini",
            "Thumbs.db",
            ".hidden",
        ] {
            assert!(should_ignore_file(Path::new(p)), "expected '{p}' ignored");
        }
        assert!(!should_ignore_file(Path::new("IT-301_lecture.pdf")));
        assert!(!should_ignore_file(Path::new("Screenshot 2026-12-24.png")));
    }

    #[test]
    fn in_flight_set_prevents_concurrent_claims_and_releases_on_drop() {
        let set = InFlightSet::default();
        let p = Path::new(r"C:\Downloads\Notes.pdf");
        let p_alt = Path::new(r"\\?\c:\downloads\notes.pdf");

        let guard = set.try_acquire(p).expect("first acquire should succeed");
        assert!(set.try_acquire(p_alt).is_none());
        drop(guard);
        assert!(set.try_acquire(p_alt).is_some());
    }

    #[test]
    fn start_watcher_reports_missing_directories() {
        let tmp = tempdir().unwrap();
        let existing = tmp.path().join("present");
        let missing = tmp.path().join("absent");
        fs::create_dir_all(&existing).unwrap();

        let (tx, _rx) = mpsc::channel();
        let (_watcher, missing_reported) =
            start_watcher(&[existing, missing.clone()], tx).expect("watcher should start");
        assert_eq!(missing_reported, vec![missing]);
    }

    #[test]
    fn debounce_map_coalesces_bursts_for_same_normalized_path() {
        let mut map = DebounceMap::default();
        let t0 = Instant::now();
        map.record(PathBuf::from(r"C:\Downloads\a.pdf"), t0, Duration::from_millis(400));
        map.record(
            PathBuf::from(r"c:\downloads\A.PDF"),
            t0 + Duration::from_millis(200),
            Duration::from_millis(400),
        );
        assert!(map.pop_ready(t0 + Duration::from_millis(450)).is_empty());
        let ready = map.pop_ready(t0 + Duration::from_millis(650));
        assert_eq!(ready.len(), 1);
        assert!(map.is_empty());
    }

    #[test]
    fn rejects_missing_file_during_stability_check_and_accepts_stable_file() {
        let tmp = tempdir().unwrap();
        assert!(matches!(
            wait_until_stable(&tmp.path().join("nope.pdf"), 2, Duration::from_millis(5)),
            Err(AppError::FileNotFound(_))
        ));

        let stable = tmp.path().join("ready.pdf");
        fs::write(&stable, b"complete content").unwrap();
        assert!(wait_until_stable(&stable, 3, Duration::from_millis(5)).is_ok());
    }

    #[test]
    fn list_candidate_files_skips_directories_and_partials() {
        let tmp = tempdir().unwrap();
        fs::write(tmp.path().join("keep.pdf"), b"ok").unwrap();
        fs::write(tmp.path().join("skip.crdownload"), b"partial").unwrap();
        fs::create_dir(tmp.path().join("subdir")).unwrap();

        let found = list_candidate_files(tmp.path()).unwrap();
        assert_eq!(found, vec![tmp.path().join("keep.pdf")]);
    }
}
