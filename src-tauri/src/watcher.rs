use crate::error::{AppError, AppResult};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

const INCOMPLETE_EXTENSIONS: &[&str] = &[
    "crdownload",
    "part",
    "tmp",
    "opdownload",
    "partial",
    "download",
    "aria2",
];

const IGNORED_FILENAMES: &[&str] = &["desktop.ini", "thumbs.db", ".ds_store"];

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
        let readable = File::open(path).is_ok();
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

pub fn start_watcher(dirs: &[PathBuf], ready_tx: Sender<PathBuf>) -> AppResult<RecommendedWatcher> {
    let (raw_tx, raw_rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(raw_tx)
        .map_err(|e| AppError::Watcher(format!("Failed to initialize watcher: {e}")))?;

    for dir in dirs {
        if dir.is_dir() {
            watcher
                .watch(dir, RecursiveMode::NonRecursive)
                .map_err(|e| AppError::Watcher(format!("Failed to watch {}: {e}", dir.display())))?;
        }
    }

    thread::spawn(move || {
        while let Ok(Ok(event)) = raw_rx.recv() {
            if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                continue;
            }
            for path in event.paths {
                if !path.is_file() || should_ignore_file(&path) {
                    continue;
                }
                if ready_tx.send(path).is_err() {
                    return;
                }
            }
        }
    });

    Ok(watcher)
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
