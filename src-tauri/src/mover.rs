use crate::classifier::{classify_file, ClassifyOutcome};
use crate::config::{now_unix_ms, validate_folder_name, AppConfig, DUPLICATES_DIR, NOT_SURE_DIR};
use crate::duplicates::{sha256_file, HashIndex};
use crate::error::{AppError, AppResult};
use crate::history::{ActionStatus, HistoryEntry, HistoryStore};
use crate::watcher::{is_lock_error, should_ignore_file};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const MOVE_RETRY_ATTEMPTS: usize = 4;

pub fn clean_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str()
            && let Some(stripped) = s.strip_prefix(r"\\?\")
            && !stripped.starts_with("UNC\\")
        {
            return PathBuf::from(stripped);
        }
    }
    path
}

pub fn ensure_within_root(root: &Path, candidate: &Path) -> AppResult<PathBuf> {
    let root_canon =
        fs::canonicalize(root).map_err(|e| AppError::io("canonicalize allowed root", e))?;
    let target_canon = if candidate.exists() {
        fs::canonicalize(candidate).map_err(|e| AppError::io("canonicalize target path", e))?
    } else {
        let parent = candidate
            .parent()
            .ok_or_else(|| AppError::path_escape(candidate))?;
        let name = candidate
            .file_name()
            .ok_or_else(|| AppError::path_escape(candidate))?;
        fs::canonicalize(parent)
            .map_err(|e| AppError::io("canonicalize target parent", e))?
            .join(name)
    };
    if !target_canon.starts_with(&root_canon) {
        return Err(AppError::path_escape(candidate));
    }
    Ok(clean_path(target_canon))
}

pub fn ensure_source_allowed(config: &AppConfig, src: &Path) -> AppResult<PathBuf> {
    let src_canon =
        fs::canonicalize(src).map_err(|e| AppError::io("canonicalize source file", e))?;
    let mut allowed = config.watched_dirs.clone();
    allowed.push(config.destination_root.clone());
    for root in allowed {
        if !root.exists() {
            continue;
        }
        if let Ok(root_canon) = fs::canonicalize(&root)
            && src_canon.starts_with(&root_canon)
        {
            return Ok(clean_path(src_canon));
        }
    }
    Err(AppError::path_escape(src))
}

pub fn collision_safe_path(dest: &Path) -> PathBuf {
    if !dest.exists() {
        return dest.to_path_buf();
    }
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = dest
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    let mut counter = 1u32;
    loop {
        let candidate = parent.join(format!("{stem} ({counter}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

pub fn safe_move_file(src: &Path, dest: &Path) -> AppResult<()> {
    if dest.exists() {
        return Err(AppError::UndoConflict(format!(
            "Destination already exists: {}",
            dest.display()
        )));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::io("create destination folder", e))?;
    }
    for attempt in 1..=MOVE_RETRY_ATTEMPTS {
        match fs::rename(src, dest) {
            Ok(()) => return Ok(()),
            Err(err) if is_cross_device_error(&err) => {
                let src_len = fs::metadata(src)
                    .map_err(|e| AppError::io("read source size before copy", e))?
                    .len();
                let copied = fs::copy(src, dest).map_err(|e| AppError::io("copy across volumes", e))?;
                if copied != src_len {
                    let _ = fs::remove_file(dest);
                    return Err(AppError::Io(format!(
                        "Copy size mismatch ({copied} != {src_len}); source preserved"
                    )));
                }
                fs::remove_file(src).map_err(|e| AppError::io("remove source after copy", e))?;
                return Ok(());
            }
            Err(err) if is_lock_error(&err) && attempt < MOVE_RETRY_ATTEMPTS => {
                thread::sleep(Duration::from_millis(80 * attempt as u64));
            }
            Err(err) if is_lock_error(&err) => {
                return Err(AppError::FileLocked(format!(
                    "File locked after {MOVE_RETRY_ATTEMPTS} attempts: {} ({err})",
                    src.display()
                )));
            }
            Err(err) => return Err(AppError::io("move file", err)),
        }
    }
    Err(AppError::FileLocked(format!(
        "Unable to move locked file: {}",
        src.display()
    )))
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::CrossesDevices || err.raw_os_error() == Some(17)
}

pub fn process_file(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    extra_text: Option<&str>,
) -> AppResult<Option<HistoryEntry>> {
    let owned_extra = extra_text.map(str::to_owned);
    process_file_with(src, config, hash_index, history, || owned_extra)
}

pub fn process_file_with<F>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> Option<String>,
{
    if !src.is_file() || should_ignore_file(src) {
        return Ok(None);
    }
    config.ensure_system_dirs()?;
    let src_canon = ensure_source_allowed(config, src)?;
    let dest_root_canon = clean_path(
        fs::canonicalize(&config.destination_root)
            .map_err(|e| AppError::io("canonicalize SnapShelf root", e))?,
    );
    if src_canon.starts_with(&dest_root_canon) {
        return Ok(None);
    }

    let file_name = src
        .file_name()
        .ok_or_else(|| AppError::FileNotFound("Source path has no filename".to_string()))?
        .to_string_lossy()
        .into_owned();
    let hash = sha256_file(&src_canon)?;

    let (target_dir, status, reason, rule_id, duplicate_of) =
        if let Some(original) = hash_index.find_existing_original(&hash, &src_canon) {
            (
                config.duplicates_dir(),
                ActionStatus::Duplicate,
                format!("duplicate content matching {}", original.display()),
                None,
                Some(original),
            )
        } else {
            match classify_file(&src_canon, &config.rules, None) {
                ClassifyOutcome::Matched {
                    rule_id,
                    folder,
                    reason,
                } => {
                    let safe_folder = validate_folder_name(&folder)?;
                    (
                        config.destination_root.join(safe_folder),
                        ActionStatus::Moved,
                        reason,
                        Some(rule_id),
                        None,
                    )
                }
                ClassifyOutcome::NotSure { reason } => {
                    let extracted = extract_text();
                    match extracted
                        .as_deref()
                        .map(|text| classify_file(&src_canon, &config.rules, Some(text)))
                    {
                        Some(ClassifyOutcome::Matched {
                            rule_id,
                            folder,
                            reason: content_reason,
                        }) => {
                            let safe_folder = validate_folder_name(&folder)?;
                            (
                                config.destination_root.join(safe_folder),
                                ActionStatus::Moved,
                                content_reason,
                                Some(rule_id),
                                None,
                            )
                        }
                        _ => (
                            config.not_sure_dir(),
                            ActionStatus::NeedsReview,
                            reason,
                            None,
                            None,
                        ),
                    }
                }
            }
        };

    let final_dest = if config.dry_run {
        let proposed = collision_safe_path(&target_dir.join(&file_name));
        if !proposed.starts_with(&config.destination_root) {
            return Err(AppError::path_escape(&proposed));
        }
        proposed
    } else {
        fs::create_dir_all(&target_dir).map_err(|e| AppError::io("create target folder", e))?;
        let safe_target_dir = ensure_within_root(&config.destination_root, &target_dir)?;
        let proposed_dest = collision_safe_path(&safe_target_dir.join(&file_name));
        ensure_within_root(&config.destination_root, &proposed_dest)?
    };

    let final_status = if config.dry_run {
        ActionStatus::DryRun
    } else {
        safe_move_file(&src_canon, &final_dest)?;
        if status != ActionStatus::Duplicate {
            hash_index.record(hash.clone(), final_dest.clone());
        }
        status
    };

    let entry = HistoryEntry {
        id: history.next_id(),
        timestamp_ms: now_unix_ms(),
        file_name,
        source_path: src_canon,
        destination_path: final_dest,
        sha256: hash,
        status: final_status,
        reason,
        rule_id,
        duplicate_of,
        undone: false,
    };
    history.push(entry.clone());
    Ok(Some(entry))
}

pub fn undo_entry(
    entry_id: &str,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<HistoryEntry> {
    let entry = history.find_mut(entry_id)?.clone();
    if entry.status == ActionStatus::DryRun {
        return Err(AppError::UndoConflict(
            "Dry-run entries did not move any file on disk".to_string(),
        ));
    }
    if entry.undone {
        return Err(AppError::UndoConflict(
            "This move has already been undone".to_string(),
        ));
    }
    if !entry.destination_path.exists() {
        return Err(AppError::FileNotFound(format!(
            "Moved file no longer exists at {}",
            entry.destination_path.display()
        )));
    }
    if entry.source_path.exists() {
        return Err(AppError::UndoConflict(format!(
            "Cannot restore because a file already exists at {}",
            entry.source_path.display()
        )));
    }
    ensure_within_root(&config.destination_root, &entry.destination_path)?;
    let source_parent = entry
        .source_path
        .parent()
        .ok_or_else(|| AppError::path_escape(&entry.source_path))?;
    let mut allowed = config.watched_dirs.clone();
    allowed.push(config.destination_root.clone());
    let source_allowed = allowed
        .iter()
        .any(|root| root.exists() && ensure_within_root(root, source_parent).is_ok());
    if !source_allowed {
        return Err(AppError::path_escape(&entry.source_path));
    }

    safe_move_file(&entry.destination_path, &entry.source_path)?;
    hash_index.remove_if_path(&entry.sha256, &entry.destination_path);

    let slot = history.find_mut(entry_id)?;
    slot.undone = true;
    slot.status = ActionStatus::Undone;
    Ok(slot.clone())
}

pub fn assign_not_sure_file(
    entry_id: &str,
    folder_name: &str,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<HistoryEntry> {
    let clean = validate_folder_name(folder_name)?;
    if clean.eq_ignore_ascii_case(NOT_SURE_DIR) || clean.eq_ignore_ascii_case(DUPLICATES_DIR) {
        return Err(AppError::InvalidFolderName(format!(
            "Choose a subject folder instead of '{clean}'"
        )));
    }
    let current = history.find_mut(entry_id)?.clone();
    if current.status != ActionStatus::NeedsReview || current.undone {
        return Err(AppError::UndoConflict(
            "Only active 'Not sure' entries can be reassigned".to_string(),
        ));
    }
    if !current.destination_path.exists() {
        return Err(AppError::FileNotFound(format!(
            "File missing at {}",
            current.destination_path.display()
        )));
    }
    let target_dir = config.create_subject_folder(&clean)?;
    let target_file = ensure_within_root(
        &config.destination_root,
        &collision_safe_path(&target_dir.join(&current.file_name)),
    )?;
    ensure_within_root(&config.destination_root, &current.destination_path)?;
    safe_move_file(&current.destination_path, &target_file)?;
    hash_index.record(current.sha256.clone(), target_file.clone());

    let slot = history.find_mut(entry_id)?;
    slot.destination_path = target_file;
    slot.status = ActionStatus::Moved;
    slot.reason = format!("moved manually to '{clean}'");
    Ok(slot.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn setup_env() -> (tempfile::TempDir, PathBuf, AppConfig) {
        let tmp = tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let dest = tmp.path().join("SnapShelf");
        fs::create_dir_all(&downloads).unwrap();
        let mut cfg = AppConfig::with_defaults(vec![downloads.clone()], dest);
        cfg.dry_run = false;
        (tmp, downloads, cfg)
    }

    #[test]
    fn dry_run_leaves_file_untouched_and_blocks_undo() {
        let (_tmp, downloads, mut cfg) = setup_env();
        cfg.dry_run = true;
        let src = downloads.join("IT-301_lecture1.pdf");
        fs::write(&src, b"lecture data").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_file(&src, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert_eq!(entry.status, ActionStatus::DryRun);
        assert!(src.exists());
        assert!(!entry.destination_path.exists());
        assert!(matches!(
            undo_entry(&entry.id, &cfg, &mut index, &mut history),
            Err(AppError::UndoConflict(_))
        ));
    }

    #[test]
    fn routes_unsure_to_snapshelf_not_sure_and_allows_reassign_to_new_folder() {
        let (_tmp, downloads, cfg) = setup_env();
        let src = downloads.join("IMG_9021.png");
        fs::write(&src, b"random image").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_file(&src, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert_eq!(entry.status, ActionStatus::NeedsReview);
        assert!(
            entry
                .destination_path
                .starts_with(clean_path(fs::canonicalize(cfg.not_sure_dir()).unwrap()))
        );
        assert!(!src.exists());

        let moved = assign_not_sure_file(&entry.id, "IT-301", &cfg, &mut index, &mut history).unwrap();
        assert_eq!(moved.status, ActionStatus::Moved);
        assert!(moved.destination_path.starts_with(clean_path(
            fs::canonicalize(cfg.destination_root.join("IT-301")).unwrap()
        )));
        assert!(moved.destination_path.exists());
    }

    #[test]
    fn duplicates_never_delete_and_move_copy_to_duplicates_folder() {
        let (_tmp, downloads, cfg) = setup_env();
        let first = downloads.join("lecture_notes.pdf");
        let second = downloads.join("lecture_notes_copy.pdf");
        fs::write(&first, b"identical bytes").unwrap();
        fs::write(&second, b"identical bytes").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let e1 = process_file(&first, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        let e2 = process_file(&second, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();

        assert_eq!(e1.status, ActionStatus::Moved);
        assert_eq!(e2.status, ActionStatus::Duplicate);
        assert!(e1.destination_path.exists());
        assert!(e2.destination_path.exists());
        assert!(e2
            .destination_path
            .starts_with(clean_path(fs::canonicalize(cfg.duplicates_dir()).unwrap())));
    }

    #[test]
    fn collision_naming_and_undo_conflict_protection_never_overwrite() {
        let (_tmp, downloads, cfg) = setup_env();
        let school = cfg.destination_root.join("School");
        fs::create_dir_all(&school).unwrap();
        let existing = school.join("quiz.pdf");
        fs::write(&existing, b"existing content").unwrap();

        let incoming = downloads.join("quiz.pdf");
        fs::write(&incoming, b"new quiz content").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_file(&incoming, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            entry.destination_path.file_name().unwrap().to_string_lossy(),
            "quiz (1).pdf"
        );
        assert_eq!(fs::read(&existing).unwrap(), b"existing content");

        fs::write(&incoming, b"occupying original").unwrap();
        let err = undo_entry(&entry.id, &cfg, &mut index, &mut history);
        assert!(matches!(err, Err(AppError::UndoConflict(_))));
        assert!(entry.destination_path.exists());

        fs::remove_file(&incoming).unwrap();
        let undone = undo_entry(&entry.id, &cfg, &mut index, &mut history).unwrap();
        assert_eq!(undone.status, ActionStatus::Undone);
        assert!(incoming.exists());
    }

    #[test]
    fn rejects_source_outside_configured_roots() {
        let (tmp, _downloads, cfg) = setup_env();
        let outside = tmp.path().join("outside.pdf");
        fs::write(&outside, b"secret").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let err = process_file(&outside, &cfg, &mut index, &mut history, None);
        assert!(matches!(err, Err(AppError::PathEscape(_))));
        assert!(outside.exists());
    }

    #[test]
    fn ocr_text_is_never_persisted_in_history_json() {
        let (tmp, downloads, cfg) = setup_env();
        let img = downloads.join("IMG_101.png");
        fs::write(&img, b"img bytes").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        process_file(
            &img,
            &cfg,
            &mut index,
            &mut history,
            Some("my-bank-password-12345 lecture notes"),
        )
        .unwrap();

        let hist_path = tmp.path().join("history.json");
        history.save(&hist_path).unwrap();
        let raw = fs::read_to_string(&hist_path).unwrap();
        assert!(!raw.contains("my-bank-password-12345"));
    }
}
