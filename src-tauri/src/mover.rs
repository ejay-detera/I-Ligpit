use crate::classifier::{
    classify_file_with_folders, needs_content_extraction, ClassifyOutcome,
};
use crate::config::{
    now_unix_ms, validate_folder_name, AppConfig, DUPLICATES_DIR, NOT_SURE_DIR,
};
pub use crate::config::{clean_path, normalized_path_key};
use crate::duplicates::{sha256_file_bounded, HashIndex, MAX_HASH_BYTES};
use crate::error::{AppError, AppResult};
use crate::extractor::{ExtractionNote, ExtractionResult};
use crate::history::{ActionStatus, HistoryEntry, HistoryStore};
use crate::watcher::{is_lock_error, should_ignore_file};
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::Duration;

const MOVE_RETRY_ATTEMPTS: usize = 4;
pub const MAX_DROP_BATCH: usize = 10;
pub const MAX_EXTRACT_WORKERS: usize = 4;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct DropBatchSummary {
    pub processed: usize,
    pub moved: usize,
    pub needs_review: usize,
    pub duplicate: usize,
    pub dry_run: usize,
    pub skipped_folders: usize,
    pub skipped_over_limit: usize,
    pub skipped_invalid: usize,
    pub errors: Vec<String>,
}

fn normalized_trim(path: &Path) -> String {
    normalized_path_key(path)
        .trim_end_matches('\\')
        .to_string()
}

fn env_normalized(var: &str) -> Option<String> {
    std::env::var_os(var)
        .map(|v| normalized_trim(Path::new(&v)))
        .filter(|s| !s.is_empty())
}

fn matches_prefix(trimmed: &str, prefix: &str) -> bool {
    !prefix.is_empty() && (trimmed == prefix || trimmed.starts_with(&format!("{prefix}\\")))
}

fn is_protected_system_path_with(
    path: &Path,
    env_system_prefixes: &[String],
    env_appdata_prefixes: &[String],
    user_profile: Option<&str>,
    temp_dir: Option<&str>,
) -> bool {
    let trimmed_owned = normalized_trim(path);
    let trimmed = trimmed_owned.as_str();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.len() == 2 && trimmed.ends_with(':') {
        return true;
    }
    if trimmed.starts_with(r"\\") {
        let segments = trimmed
            .trim_start_matches('\\')
            .split('\\')
            .filter(|s| !s.is_empty())
            .count();
        if segments <= 2 {
            return true;
        }
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3 && bytes[1] == b':' && bytes[2] == b'\\' {
        let after_drive = &trimmed[3..];
        for seg in [
            "windows",
            "program files",
            "program files (x86)",
            "programdata",
            "$recycle.bin",
            "system volume information",
        ] {
            if matches_prefix(after_drive, seg) {
                return true;
            }
        }
        if after_drive == "users" {
            return true;
        }
    }

    if env_system_prefixes
        .iter()
        .any(|p| matches_prefix(trimmed, p))
    {
        return true;
    }

    if let Some(profile) = user_profile
        && !profile.is_empty()
        && trimmed == profile
    {
        return true;
    }

    if trimmed.split('\\').any(|seg| {
        matches!(
            seg,
            ".ssh" | ".gnupg" | ".aws" | ".azure" | ".kube" | ".docker"
        )
    }) {
        return true;
    }

    if let Some(temp) = temp_dir
        && !temp.is_empty()
        && trimmed.starts_with(&format!("{temp}\\"))
    {
        return false;
    }
    if trimmed.contains(r"\appdata\local\temp\") {
        return false;
    }

    if env_appdata_prefixes
        .iter()
        .any(|p| matches_prefix(trimmed, p))
    {
        return true;
    }

    trimmed.contains(r"\appdata\local\")
        || trimmed.contains(r"\appdata\roaming\")
        || trimmed.contains(r"\appdata\locallow\")
        || trimmed.ends_with(r"\appdata")
        || trimmed.ends_with(r"\appdata\local")
        || trimmed.ends_with(r"\appdata\roaming")
        || trimmed.ends_with(r"\appdata\locallow")
}

pub fn is_protected_system_path(path: &Path) -> bool {
    let sys_prefixes: Vec<String> = [
        "SystemRoot",
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .into_iter()
    .filter_map(env_normalized)
    .collect();
    let appdata_prefixes: Vec<String> = ["APPDATA", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(env_normalized)
        .collect();
    let user_profile = env_normalized("USERPROFILE");
    let temp_dir = normalized_trim(&std::env::temp_dir());
    is_protected_system_path_with(
        path,
        &sys_prefixes,
        &appdata_prefixes,
        user_profile.as_deref(),
        Some(temp_dir.as_str()),
    )
}

pub fn filter_dropped_paths(paths: &[PathBuf], config: &AppConfig) -> (Vec<PathBuf>, DropBatchSummary) {
    let mut summary = DropBatchSummary::default();
    let mut accepted = Vec::new();
    let dest_root_canon = fs::canonicalize(&config.destination_root)
        .ok()
        .map(clean_path);

    for path in paths {
        if path.is_dir() {
            summary.skipped_folders += 1;
            continue;
        }
        if !path.is_file()
            || should_ignore_file(path)
            || is_protected_system_path(path)
            || crate::config::has_git_ancestor(path)
        {
            summary.skipped_invalid += 1;
            continue;
        }
        let Ok(src_canon) = fs::canonicalize(path).map(clean_path) else {
            summary.skipped_invalid += 1;
            continue;
        };
        if is_protected_system_path(&src_canon) || crate::config::has_git_ancestor(&src_canon) {
            summary.skipped_invalid += 1;
            continue;
        }
        if let Some(ref dest_root) = dest_root_canon
            && src_canon.starts_with(dest_root)
        {
            summary.skipped_invalid += 1;
            continue;
        }
        if accepted.contains(&src_canon) {
            continue;
        }
        if accepted.len() >= MAX_DROP_BATCH {
            summary.skipped_over_limit += 1;
            continue;
        }
        accepted.push(src_canon);
    }

    (accepted, summary)
}

pub struct PreparedDropItem {
    pub src: PathBuf,
    pub sha256: Option<String>,
    pub extracted_text: Option<String>,
    pub extraction_note: Option<ExtractionNote>,
    pub error: Option<String>,
}

pub fn prepare_drop_batch<F, R>(
    paths: &[PathBuf],
    rules: &[crate::config::SubjectRule],
    extract_fn: F,
) -> Vec<PreparedDropItem>
where
    F: Fn(&Path) -> R + Sync,
    R: Into<ExtractionResult>,
{
    let mut results: Vec<Option<PreparedDropItem>> = (0..paths.len()).map(|_| None).collect();
    let chunks: Vec<(usize, &PathBuf)> = paths.iter().enumerate().collect();

    for group in chunks.chunks(MAX_EXTRACT_WORKERS) {
        thread::scope(|scope| {
            let handles: Vec<_> = group
                .iter()
                .map(|(idx, path)| {
                    let extract_ref = &extract_fn;
                    let path_ref = path.as_path();
                    let idx_val = *idx;
                    scope.spawn(move || {
                        let hash = match sha256_file_bounded(path_ref, MAX_HASH_BYTES) {
                            Ok(h) => h,
                            Err(err) => {
                                return (
                                    idx_val,
                                    PreparedDropItem {
                                        src: path_ref.to_path_buf(),
                                        sha256: None,
                                        extracted_text: None,
                                        extraction_note: None,
                                        error: Some(err.to_string()),
                                    },
                                );
                            }
                        };
                        let needs_content = needs_content_extraction(path_ref, rules);
                        let extraction: ExtractionResult = if needs_content {
                            extract_ref(path_ref).into()
                        } else {
                            ExtractionResult::default()
                        };
                        (
                            idx_val,
                            PreparedDropItem {
                                src: path_ref.to_path_buf(),
                                sha256: hash,
                                extracted_text: extraction.text,
                                extraction_note: extraction.note,
                                error: None,
                            },
                        )
                    })
                })
                .collect();

            for handle in handles {
                if let Ok((idx_val, item)) = handle.join() {
                    results[idx_val] = Some(item);
                }
            }
        });
    }

    results.into_iter().flatten().collect()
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

fn cross_device_move_with<F>(src: &Path, dest: &Path, mut remove_src: F) -> AppResult<()>
where
    F: FnMut(&Path) -> std::io::Result<()>,
{
    let copy_result = {
        let mut src_file = fs::File::open(src)
            .map_err(|e| AppError::io_or_locked("open source before cross-volume copy", src, e))?;
        let src_len = src_file
            .metadata()
            .map_err(|e| AppError::io_or_locked("read source size before copy", src, e))?
            .len();
        let mut dest_file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
        {
            Ok(f) => f,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                return Err(AppError::UndoConflict(format!(
                    "Destination already exists: {}",
                    dest.display()
                )));
            }
            Err(err) => return Err(AppError::io("create destination across volumes", err)),
        };
        match std::io::copy(&mut src_file, &mut dest_file) {
            Ok(copied) if copied == src_len => Ok(()),
            Ok(copied) => Err(AppError::Io(format!(
                "Copy size mismatch ({copied} != {src_len}); source preserved"
            ))),
            Err(err) => Err(AppError::io("copy across volumes", err)),
        }
    };
    if let Err(err) = copy_result {
        let _ = fs::remove_file(dest);
        return Err(err);
    }

    for attempt in 1..=MOVE_RETRY_ATTEMPTS {
        match remove_src(src) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) if is_lock_error(&err) && attempt < MOVE_RETRY_ATTEMPTS => {
                thread::sleep(Duration::from_millis(80 * attempt as u64));
            }
            Err(err) => {
                if src.exists() {
                    let _ = fs::remove_file(dest);
                }
                return if is_lock_error(&err) {
                    Err(AppError::file_locked(src))
                } else {
                    Err(AppError::io("remove source after copy", err))
                };
            }
        }
    }
    unreachable!("retry loop always returns on final attempt")
}

pub fn safe_move_file(src: &Path, dest: &Path) -> AppResult<()> {
    if dest.exists() {
        return Err(AppError::UndoConflict(format!(
            "Destination already exists: {}",
            dest.display()
        )));
    }
    let created_parent = dest.parent().is_some_and(|p| !p.exists());
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::io("create destination folder", e))?;
    }
    let result = (|| {
        for attempt in 1..=MOVE_RETRY_ATTEMPTS {
            match fs::rename(src, dest) {
                Ok(()) => return Ok(()),
                Err(err) if is_cross_device_error(&err) => {
                    return cross_device_move_with(src, dest, |p| fs::remove_file(p));
                }
                Err(err) if is_lock_error(&err) && attempt < MOVE_RETRY_ATTEMPTS => {
                    thread::sleep(Duration::from_millis(80 * attempt as u64));
                }
                Err(err) if is_lock_error(&err) => {
                    return Err(AppError::file_locked(src));
                }
                Err(err) => return Err(AppError::io("move file", err)),
            }
        }
        Err(AppError::file_locked(src))
    })();
    if result.is_err()
        && created_parent
        && let Some(parent) = dest.parent()
    {
        let _ = fs::remove_dir(parent);
    }
    result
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

pub fn process_file_with<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    process_file_inner(src, config, hash_index, history, false, None, extract_text)
}

pub fn process_watched_prepared_with<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    precomputed_hash: Option<String>,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    process_file_inner(
        src,
        config,
        hash_index,
        history,
        false,
        Some(precomputed_hash),
        extract_text,
    )
}

pub fn process_dropped_file_with<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    precomputed_hash: Option<String>,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    process_file_inner(
        src,
        config,
        hash_index,
        history,
        true,
        precomputed_hash.map(Some),
        extract_text,
    )
}

pub fn process_dropped_prepared_with<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    precomputed_hash: Option<String>,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    process_file_inner(
        src,
        config,
        hash_index,
        history,
        true,
        Some(precomputed_hash),
        extract_text,
    )
}

fn format_not_sure_reason(reason: &str, note: Option<ExtractionNote>) -> String {
    match note {
        Some(n) => format!("{reason}; {}", n.reason_suffix()),
        None => reason.to_string(),
    }
}

fn process_file_inner<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    user_dropped: bool,
    precomputed_hash: Option<Option<String>>,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    if !src.is_file() || should_ignore_file(src) {
        return Ok(None);
    }
    config.ensure_system_dirs()?;
    let src_canon = if user_dropped {
        let canon = clean_path(
            fs::canonicalize(src).map_err(|e| AppError::io("canonicalize dropped file", e))?,
        );
        if is_protected_system_path(&canon) {
            return Err(AppError::path_escape(&canon));
        }
        if crate::config::has_git_ancestor(&canon) {
            return Err(AppError::InvalidFolderName(
                "Cannot sort files inside a git repository".to_string(),
            ));
        }
        canon
    } else {
        ensure_source_allowed(config, src)?
    };
    let dest_root_canon = clean_path(
        fs::canonicalize(&config.destination_root)
            .map_err(|e| AppError::io("canonicalize I-Ligpit root", e))?,
    );
    if src_canon.starts_with(&dest_root_canon) {
        return Ok(None);
    }

    let file_name = src
        .file_name()
        .ok_or_else(|| AppError::FileNotFound("Source path has no filename".to_string()))?
        .to_string_lossy()
        .into_owned();
    let hash_opt = match precomputed_hash {
        Some(h) => h,
        None => sha256_file_bounded(&src_canon, MAX_HASH_BYTES)?,
    };
    let hash = hash_opt.unwrap_or_default();

    let existing_folders = config.list_subject_folders().unwrap_or_default();
    let (target_dir, status, reason, rule_id, duplicate_of, suggested_folders) = if !hash.is_empty()
        && let Some(original) = hash_index.find_existing_original(&hash, &src_canon)
    {
        (
            config.duplicates_dir(),
            ActionStatus::Duplicate,
            format!("duplicate content matching {}", original.display()),
            None,
            Some(original),
            Vec::new(),
        )
    } else {
        let initial = classify_file_with_folders(&src_canon, &config.rules, None, &existing_folders);
        let mut extraction_note = None;
        let outcome = if needs_content_extraction(&src_canon, &config.rules) {
            let extraction: ExtractionResult = extract_text().into();
            extraction_note = extraction.note;
            if let Some(text) = extraction.text {
                classify_file_with_folders(&src_canon, &config.rules, Some(&text), &existing_folders)
            } else {
                initial
            }
        } else {
            initial
        };
        match outcome {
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
                    Vec::new(),
                )
            }
            ClassifyOutcome::NotSure {
                reason,
                suggested_folders,
            } => (
                config.not_sure_dir(),
                ActionStatus::NeedsReview,
                format_not_sure_reason(&reason, extraction_note),
                None,
                None,
                suggested_folders,
            ),
        }
    };

    let mut created_target_dir = false;
    let final_dest = if config.dry_run {
        let proposed = collision_safe_path(&target_dir.join(&file_name));
        if !proposed.starts_with(&config.destination_root) {
            return Err(AppError::path_escape(&proposed));
        }
        proposed
    } else {
        created_target_dir = !target_dir.exists();
        fs::create_dir_all(&target_dir).map_err(|e| AppError::io("create target folder", e))?;
        let prep = (|| {
            let safe_target_dir = ensure_within_root(&config.destination_root, &target_dir)?;
            let proposed_dest = collision_safe_path(&safe_target_dir.join(&file_name));
            ensure_within_root(&config.destination_root, &proposed_dest)
        })();
        match prep {
            Ok(p) => p,
            Err(err) => {
                if created_target_dir {
                    let _ = fs::remove_dir(&target_dir);
                }
                return Err(err);
            }
        }
    };

    let final_status = if config.dry_run {
        ActionStatus::DryRun
    } else {
        if let Err(err) = safe_move_file(&src_canon, &final_dest) {
            if created_target_dir {
                let _ = fs::remove_dir(&target_dir);
            }
            return Err(err);
        }
        if status != ActionStatus::Duplicate && !hash.is_empty() {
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
        user_dropped,
        from_disk: false,
        returned_to: None,
        suggested_folders,
        undone_at_ms: None,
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
    let known_roots = config.known_destination_roots();
    let dest_allowed = known_roots
        .iter()
        .any(|root| root.exists() && ensure_within_root(root, &entry.destination_path).is_ok());
    if !dest_allowed {
        return Err(AppError::path_escape(&entry.destination_path));
    }
    let source_parent = entry
        .source_path
        .parent()
        .ok_or_else(|| AppError::path_escape(&entry.source_path))?;
    if entry.user_dropped {
        if is_protected_system_path(&entry.source_path) || !source_parent.is_dir() {
            return Err(AppError::path_escape(&entry.source_path));
        }
    } else {
        let mut allowed = config.watched_dirs.clone();
        allowed.extend(known_roots);
        let source_allowed = allowed
            .iter()
            .any(|root| root.exists() && ensure_within_root(root, source_parent).is_ok());
        if !source_allowed {
            return Err(AppError::path_escape(&entry.source_path));
        }
    }

    safe_move_file(&entry.destination_path, &entry.source_path)?;
    if !entry.sha256.is_empty() {
        hash_index.remove_if_path(&entry.sha256, &entry.destination_path);
    }

    let slot = history.find_mut(entry_id)?;
    slot.undone = true;
    slot.status = ActionStatus::Undone;
    slot.returned_to = Some(slot.source_path.clone());
    slot.undone_at_ms = Some(now_unix_ms());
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
    if !current.sha256.is_empty() {
        hash_index.remove_if_path(&current.sha256, &current.destination_path);
        hash_index.record(current.sha256.clone(), target_file.clone());
    }

    let slot = history.find_mut(entry_id)?;
    slot.destination_path = target_file;
    slot.status = ActionStatus::Moved;
    slot.reason = format!("moved manually to '{clean}'");
    slot.suggested_folders.clear();
    Ok(slot.clone())
}

fn validate_single_file_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(AppError::path_escape(Path::new(raw)));
    }
    let mut components = Path::new(trimmed).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed.to_string()),
        _ => Err(AppError::path_escape(Path::new(raw))),
    }
}

pub fn assign_disk_not_sure_file(
    file_name: &str,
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
    let safe_file_name = validate_single_file_name(file_name)?;
    let not_sure_root = config.not_sure_dir();
    if !not_sure_root.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Folder missing at {}",
            not_sure_root.display()
        )));
    }
    let candidate = not_sure_root.join(&safe_file_name);
    if !candidate.is_file() {
        return Err(AppError::FileNotFound(format!(
            "File missing at {}",
            candidate.display()
        )));
    }
    let src = ensure_within_root(&not_sure_root, &candidate)?;
    let target_dir = config.create_subject_folder(&clean)?;
    let target_file = ensure_within_root(
        &config.destination_root,
        &collision_safe_path(&target_dir.join(&safe_file_name)),
    )?;
    let hash = sha256_file_bounded(&src, MAX_HASH_BYTES)
        .ok()
        .flatten()
        .unwrap_or_default();
    safe_move_file(&src, &target_file)?;
    if !hash.is_empty() {
        hash_index.remove_if_path(&hash, &src);
        hash_index.record(hash.clone(), target_file.clone());
    }

    let entry = HistoryEntry {
        id: history.next_id(),
        timestamp_ms: now_unix_ms(),
        file_name: safe_file_name,
        source_path: src,
        destination_path: target_file,
        sha256: hash,
        status: ActionStatus::Moved,
        reason: format!("moved manually to '{clean}'"),
        rule_id: None,
        duplicate_of: None,
        undone: false,
        user_dropped: false,
        from_disk: false,
        returned_to: None,
        suggested_folders: Vec::new(),
        undone_at_ms: None,
    };
    history.push(entry.clone());
    Ok(entry)
}

pub fn assign_duplicate_file(
    entry_id: Option<&str>,
    file_name: &str,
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
    let dup_root = config.duplicates_dir();
    if !dup_root.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Duplicates folder missing at {}",
            dup_root.display()
        )));
    }

    let tracked_id = entry_id.filter(|id| !id.starts_with("disk-dup-"));
    if let Some(id) = tracked_id
        && let Ok(current) = history.find_mut(id).map(|e| e.clone())
    {
        if current.status != ActionStatus::Duplicate || current.undone {
            return Err(AppError::UndoConflict(
                "Only active duplicate entries can be moved".to_string(),
            ));
        }
        if !current.destination_path.is_file() {
            return Err(AppError::FileNotFound(format!(
                "Duplicate file missing at {}",
                current.destination_path.display()
            )));
        }
        let src = ensure_within_root(&dup_root, &current.destination_path)?;
        let target_dir = config.create_subject_folder(&clean)?;
        let target_file = ensure_within_root(
            &config.destination_root,
            &collision_safe_path(&target_dir.join(&current.file_name)),
        )?;
        safe_move_file(&src, &target_file)?;
        if !current.sha256.is_empty() {
            hash_index.remove_if_path(&current.sha256, &src);
            hash_index.record(current.sha256.clone(), target_file.clone());
        }
        let slot = history.find_mut(id)?;
        slot.destination_path = target_file;
        slot.status = ActionStatus::Moved;
        slot.duplicate_of = None;
        slot.reason = format!("moved duplicate to '{clean}'");
        return Ok(slot.clone());
    }

    let safe_file_name = validate_single_file_name(file_name)?;
    let candidate = dup_root.join(&safe_file_name);
    if !candidate.is_file() {
        return Err(AppError::FileNotFound(format!(
            "Duplicate file missing at {}",
            candidate.display()
        )));
    }
    let src = ensure_within_root(&dup_root, &candidate)?;
    let target_dir = config.create_subject_folder(&clean)?;
    let target_file = ensure_within_root(
        &config.destination_root,
        &collision_safe_path(&target_dir.join(&safe_file_name)),
    )?;
    let hash = sha256_file_bounded(&src, MAX_HASH_BYTES)
        .ok()
        .flatten()
        .unwrap_or_default();
    safe_move_file(&src, &target_file)?;
    if !hash.is_empty() {
        hash_index.remove_if_path(&hash, &src);
        hash_index.record(hash.clone(), target_file.clone());
    }

    let entry = HistoryEntry {
        id: history.next_id(),
        timestamp_ms: now_unix_ms(),
        file_name: safe_file_name,
        source_path: src,
        destination_path: target_file,
        sha256: hash,
        status: ActionStatus::Moved,
        reason: format!("moved duplicate to '{clean}'"),
        rule_id: None,
        duplicate_of: None,
        undone: false,
        user_dropped: false,
        from_disk: false,
        returned_to: None,
        suggested_folders: Vec::new(),
        undone_at_ms: None,
    };
    history.push(entry.clone());
    Ok(entry)
}

#[cfg(windows)]
pub fn is_fixed_local_drive(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Component;

    const DRIVE_FIXED: u32 = 3;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    }

    let cleaned = clean_path(path.to_path_buf());
    let raw = cleaned.to_string_lossy();
    if raw.starts_with(r"\\") {
        return false;
    }
    let Some(Component::Prefix(prefix)) = cleaned.components().next() else {
        return false;
    };
    let root = format!("{}\\", prefix.as_os_str().to_string_lossy());
    let mut wide: Vec<u16> = std::ffi::OsStr::new(&root).encode_wide().collect();
    wide.push(0);
    unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
}

#[cfg(not(windows))]
pub fn is_fixed_local_drive(_path: &Path) -> bool {
    true
}

#[cfg(windows)]
pub fn send_to_recycle_bin(path: &Path) -> AppResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    use windows::core::PCWSTR;

    let cleaned = clean_path(path.to_path_buf());
    let mut wide: Vec<u16> = cleaned.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let flags = FOF_ALLOWUNDO
        | FOF_NOCONFIRMATION
        | FOF_SILENT
        | FOF_NOERRORUI
        | FOF_WANTNUKEWARNING;
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err(AppError::Io(format!(
            "Unable to send file to Windows Recycle Bin or operation was cancelled (code {rc}): {}",
            cleaned.display()
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn send_to_recycle_bin(_path: &Path) -> AppResult<()> {
    Err(AppError::Io(
        "Recycle Bin deletion is supported on Windows only".to_string(),
    ))
}

pub fn delete_duplicate_file(
    entry_id: Option<&str>,
    file_name: &str,
    force: bool,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<PathBuf> {
    delete_duplicate_file_with(
        entry_id,
        file_name,
        force,
        config,
        hash_index,
        history,
        send_to_recycle_bin,
    )
}

pub fn delete_duplicate_file_with<F>(
    entry_id: Option<&str>,
    file_name: &str,
    force: bool,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    recycle_fn: F,
) -> AppResult<PathBuf>
where
    F: FnOnce(&Path) -> AppResult<()>,
{
    let dup_root = config.duplicates_dir();
    if !dup_root.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Duplicates folder missing at {}",
            dup_root.display()
        )));
    }
    let dup_root_canon = clean_path(
        fs::canonicalize(&dup_root).map_err(|e| AppError::io("canonicalize _Duplicates", e))?,
    );

    let tracked_id = entry_id.filter(|id| !id.starts_with("disk-dup-"));
    let (candidate, matched_id, matched_hash, duplicate_of) = if let Some(id) = tracked_id
        && let Ok(entry) = history.find_mut(id).map(|e| e.clone())
    {
        if entry.status != ActionStatus::Duplicate || entry.undone {
            return Err(AppError::UndoConflict(
                "Only active duplicate entries can be deleted".to_string(),
            ));
        }
        (
            entry.destination_path,
            Some(entry.id),
            if entry.sha256.is_empty() {
                None
            } else {
                Some(entry.sha256)
            },
            entry.duplicate_of,
        )
    } else {
        let safe_name = validate_single_file_name(file_name)?;
        (dup_root.join(safe_name), None, None, None)
    };

    if !candidate.is_file() {
        return Err(AppError::FileNotFound(format!(
            "Duplicate file missing or not a regular file: {}",
            candidate.display()
        )));
    }
    let safe_target = ensure_within_root(&dup_root, &candidate)?;
    if safe_target == dup_root_canon {
        return Err(AppError::path_escape(&candidate));
    }

    if !force
        && let Some(ref orig) = duplicate_of
        && !orig.is_file()
    {
        return Err(AppError::UndoConflict(format!(
            "Original file is missing at {}. Recycle this copy anyway?",
            orig.display()
        )));
    }

    recycle_fn(&safe_target)?;

    if let Some(h) = matched_hash {
        hash_index.remove_if_path(&h, &safe_target);
    }
    if let Some(id) = matched_id {
        history.remove_by_id(&id);
    } else {
        history.entries.retain(|e| {
            let dest_clean = clean_path(fs::canonicalize(&e.destination_path).unwrap_or_else(|_| e.destination_path.clone()));
            !(e.status == ActionStatus::Duplicate && !e.undone && dest_clean == safe_target)
        });
    }
    Ok(safe_target)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SubjectFolderInfo {
    pub name: String,
    pub file_count: usize,
    pub folder_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReverseAllInfo {
    pub file_count: usize,
    pub folder_count: usize,
    pub downloads_dir: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RestoreBatchSummary {
    pub moved: usize,
    pub errors: Vec<String>,
    pub removed_folder: bool,
}

fn validate_subject_folder_target(name: &str, config: &AppConfig) -> AppResult<(String, PathBuf)> {
    let clean = validate_folder_name(name)?;
    if clean.eq_ignore_ascii_case(NOT_SURE_DIR) || clean.eq_ignore_ascii_case(DUPLICATES_DIR) {
        return Err(AppError::InvalidFolderName(format!(
            "'{clean}' is reserved by I-Ligpit and cannot be deleted."
        )));
    }
    let root_canon = clean_path(
        fs::canonicalize(&config.destination_root)
            .map_err(|e| AppError::io("canonicalize I-Ligpit root", e))?,
    );
    let candidate = config.destination_root.join(&clean);
    if !candidate.exists() {
        return Err(AppError::FileNotFound(format!(
            "Folder '{clean}' was not found."
        )));
    }
    let meta = fs::symlink_metadata(&candidate)
        .map_err(|e| AppError::io("inspect subject folder", e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(AppError::path_escape(&candidate));
    }
    let target_canon = clean_path(
        fs::canonicalize(&candidate).map_err(|e| AppError::io("canonicalize subject folder", e))?,
    );
    if target_canon.parent() != Some(root_canon.as_path()) || target_canon == root_canon {
        return Err(AppError::path_escape(&candidate));
    }
    Ok((clean, target_canon))
}

fn collect_files_recursive(dir: &Path, out_files: &mut Vec<PathBuf>, out_dirs: &mut usize) -> AppResult<()> {
    for entry in fs::read_dir(dir).map_err(|e| AppError::io("read folder contents", e))? {
        let entry = entry.map_err(|e| AppError::io("read folder entry", e))?;
        let ftype = entry
            .file_type()
            .map_err(|e| AppError::io("inspect entry type", e))?;
        if ftype.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ftype.is_dir() {
            *out_dirs += 1;
            collect_files_recursive(&path, out_files, out_dirs)?;
        } else if ftype.is_file() {
            out_files.push(path);
        }
    }
    Ok(())
}

fn fallback_restore_target(
    src_canon: &Path,
    dest_root: &Path,
    base_strip_root: Option<&Path>,
    downloads_dir: &Path,
) -> AppResult<PathBuf> {
    let rel = if let Some(strip_root) = base_strip_root {
        src_canon
            .strip_prefix(strip_root)
            .ok()
            .filter(|r| !r.as_os_str().is_empty())
            .map(Path::to_path_buf)
    } else {
        src_canon.strip_prefix(dest_root).ok().and_then(|r| {
            let mut comps = r.components();
            let first = comps.next();
            let rest: PathBuf = comps.collect();
            if rest.as_os_str().is_empty() {
                first.map(|c| PathBuf::from(c.as_os_str()))
            } else {
                Some(rest)
            }
        })
    };
    let safe_rel = match rel {
        Some(r)
            if !r.as_os_str().is_empty()
                && r.components().all(|c| matches!(c, Component::Normal(_))) =>
        {
            r
        }
        _ => {
            let name = src_canon
                .file_name()
                .ok_or_else(|| AppError::FileNotFound("File has no filename".to_string()))?;
            PathBuf::from(name)
        }
    };
    let candidate = downloads_dir.join(safe_rel);
    if let Some(parent) = candidate.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::io("create restore subfolder", e))?;
    }
    let safe_candidate = ensure_within_root(downloads_dir, &candidate)?;
    Ok(collision_safe_path(&safe_candidate))
}

fn recorded_source_restore_target(
    src_canon: &Path,
    dest_root_key: &str,
    config: &AppConfig,
    history: &HistoryStore,
) -> Option<PathBuf> {
    let src_key = normalized_path_key(src_canon);
    let entry = history.entries.iter().find(|entry| {
        if entry.undone || entry.status == ActionStatus::DryRun {
            return false;
        }
        let dest_canon = fs::canonicalize(&entry.destination_path)
            .map(clean_path)
            .unwrap_or_else(|_| clean_path(entry.destination_path.clone()));
        normalized_path_key(&dest_canon) == src_key
    })?;

    if path_is_inside_dir(&entry.source_path, &[dest_root_key.to_string()])
        || is_protected_system_path(&entry.source_path)
    {
        return None;
    }
    let parent = entry.source_path.parent()?;
    if !parent.is_dir() {
        return None;
    }
    let allowed = entry.user_dropped
        || config
            .watched_dirs
            .iter()
            .any(|root| root.exists() && ensure_within_root(root, parent).is_ok());
    if !allowed {
        return None;
    }
    Some(collision_safe_path(&entry.source_path))
}

fn move_files_back(
    files: Vec<PathBuf>,
    base_strip_root: Option<&Path>,
    downloads_dir: &Path,
    prefer_recorded_source: bool,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<(usize, Vec<String>)> {
    if !downloads_dir.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Downloads folder not found at {}",
            downloads_dir.display()
        )));
    }
    let downloads_canon = clean_path(
        fs::canonicalize(downloads_dir)
            .map_err(|e| AppError::io("canonicalize Downloads folder", e))?,
    );
    let mut moved = 0usize;
    let mut errors = Vec::new();
    let dest_roots: Vec<(PathBuf, String)> = config
        .known_destination_roots()
        .into_iter()
        .filter(|r| r.exists())
        .map(|r| {
            let canon = clean_path(fs::canonicalize(&r).unwrap_or(r));
            let key = normalized_path_key(&canon);
            (canon, key)
        })
        .collect();

    for src in files {
        let src_canon = match fs::canonicalize(&src).map(clean_path) {
            Ok(p) => p,
            Err(err) => {
                errors.push(format!("Skipped {}: {err}", src.display()));
                continue;
            }
        };
        let Some((dest_root, dest_root_key)) = dest_roots
            .iter()
            .find(|(root, _)| src_canon.starts_with(root))
        else {
            errors.push(AppError::path_escape(&src).to_string());
            continue;
        };
        let orig_target = if prefer_recorded_source {
            recorded_source_restore_target(&src_canon, dest_root_key, config, history)
        } else {
            None
        };
        let restored_to_original = orig_target.is_some();
        let target = match orig_target {
            Some(p) => p,
            None => match fallback_restore_target(
                &src_canon,
                dest_root,
                base_strip_root,
                &downloads_canon,
            ) {
                Ok(p) => p,
                Err(err) => {
                    errors.push(err.to_string());
                    continue;
                }
            },
        };
        if let Err(err) = safe_move_file(&src_canon, &target) {
            errors.push(err.to_string());
            continue;
        }
        moved += 1;
        let src_key = normalized_path_key(&src_canon);
        for entry in history.entries.iter_mut() {
            if entry.status == ActionStatus::DryRun {
                continue;
            }
            if entry.undone {
                let last_seen = entry.returned_to.as_ref().unwrap_or(&entry.source_path);
                if normalized_path_key(last_seen) == src_key {
                    entry.returned_to = Some(target.clone());
                }
                continue;
            }
            let entry_dest = clean_path(
                fs::canonicalize(&entry.destination_path)
                    .unwrap_or_else(|_| entry.destination_path.clone()),
            );
            if normalized_path_key(&entry_dest) == src_key {
                if !entry.sha256.is_empty() {
                    hash_index.remove_if_path(&entry.sha256, &entry.destination_path);
                }
                entry.undone = true;
                entry.status = ActionStatus::Undone;
                entry.returned_to = Some(target.clone());
                entry.undone_at_ms = Some(now_unix_ms());
                entry.reason = if restored_to_original {
                    "restored to original folder".to_string()
                } else {
                    "restored to Downloads".to_string()
                };
            }
        }
    }

    Ok((moved, errors))
}

fn remove_empty_subdirs(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ftype) = entry.file_type() else {
            continue;
        };
        if ftype.is_symlink() {
            continue;
        }
        if ftype.is_dir() {
            remove_empty_subdirs(&path);
            let _ = fs::remove_dir(&path);
        }
    }
}

pub fn inspect_subject_folder(name: &str, config: &AppConfig) -> AppResult<SubjectFolderInfo> {
    let (clean, target) = validate_subject_folder_target(name, config)?;
    let mut files = Vec::new();
    let mut folder_count = 0usize;
    collect_files_recursive(&target, &mut files, &mut folder_count)?;
    Ok(SubjectFolderInfo {
        name: clean,
        file_count: files.len(),
        folder_count,
    })
}

fn path_is_inside_dir(candidate: &Path, dir_keys: &[String]) -> bool {
    let raw_key = normalized_path_key(candidate);
    let canon_key = fs::canonicalize(candidate)
        .map(|p| normalized_path_key(&p))
        .ok();
    dir_keys.iter().any(|dir_key| {
        let prefix = format!("{dir_key}\\");
        raw_key == *dir_key
            || raw_key.starts_with(&prefix)
            || canon_key
                .as_ref()
                .is_some_and(|ck| ck == dir_key || ck.starts_with(&prefix))
    })
}

pub fn delete_subject_folder_with<F>(
    name: &str,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    recycle_fn: F,
) -> AppResult<PathBuf>
where
    F: FnOnce(&Path) -> AppResult<()>,
{
    let (clean, target) = validate_subject_folder_target(name, config)?;
    let dir_keys = vec![
        normalized_path_key(&target),
        normalized_path_key(&config.destination_root.join(&clean)),
    ];
    let affected_entry_indices: Vec<usize> = history
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            !entry.undone
                && entry.status != ActionStatus::DryRun
                && path_is_inside_dir(&entry.destination_path, &dir_keys)
        })
        .map(|(idx, _)| idx)
        .collect();
    let pre_hash_keys = hash_index.matching_keys(|p| path_is_inside_dir(p, &dir_keys));

    recycle_fn(&target)?;

    hash_index.remove_matching(|p| {
        pre_hash_keys.contains(&normalized_path_key(p)) || path_is_inside_dir(p, &dir_keys)
    });
    for idx in affected_entry_indices {
        if let Some(entry) = history.entries.get_mut(idx) {
            if !entry.sha256.is_empty() {
                hash_index.remove_if_path(&entry.sha256, &entry.destination_path);
            }
            entry.undone = true;
            entry.status = ActionStatus::Undone;
            entry.reason = format!("folder '{clean}' moved to Recycle Bin");
        }
    }
    Ok(target)
}

pub fn delete_subject_folder(
    name: &str,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<PathBuf> {
    delete_subject_folder_with(name, config, hash_index, history, send_to_recycle_bin)
}

pub fn restore_and_delete_subject_folder(
    name: &str,
    downloads_dir: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<RestoreBatchSummary> {
    let (_clean, target) = validate_subject_folder_target(name, config)?;
    let mut files = Vec::new();
    let mut _dirs = 0usize;
    collect_files_recursive(&target, &mut files, &mut _dirs)?;
    let (moved, errors) = move_files_back(
        files,
        Some(&target),
        downloads_dir,
        true,
        config,
        hash_index,
        history,
    )?;
    let mut removed_folder = false;
    if errors.is_empty() {
        remove_empty_subdirs(&target);
        if fs::remove_dir(&target).is_ok() {
            removed_folder = true;
        }
    }
    Ok(RestoreBatchSummary {
        moved,
        errors,
        removed_folder,
    })
}

fn collect_restorable_files(
    config: &AppConfig,
    history: &HistoryStore,
) -> AppResult<(Vec<PathBuf>, usize)> {
    let mut files = Vec::new();
    let mut seen_files = std::collections::HashSet::new();
    let mut seen_dirs = std::collections::HashSet::new();
    let roots: Vec<PathBuf> = config
        .known_destination_roots()
        .into_iter()
        .filter(|r| r.is_dir())
        .map(|r| fs::canonicalize(&r).map(clean_path).unwrap_or_else(|_| clean_path(r)))
        .collect();

    let mut push_file = |candidate: PathBuf, root_canon: &Path| {
        let Ok(canon) = fs::canonicalize(&candidate).map(clean_path) else {
            return;
        };
        if !canon.is_file() {
            return;
        }
        let key = normalized_path_key(&canon);
        if seen_files.insert(key) {
            if let Some(parent) = canon.parent()
                && parent != root_canon
            {
                seen_dirs.insert(normalized_path_key(parent));
            }
            files.push(canon);
        }
    };

    for root in &roots {
        for app_dir in [root.join(NOT_SURE_DIR), root.join(DUPLICATES_DIR)] {
            if !app_dir.is_dir() {
                continue;
            }
            let mut dir_files = Vec::new();
            let mut _dirs = 0usize;
            collect_files_recursive(&app_dir, &mut dir_files, &mut _dirs)?;
            for f in dir_files {
                push_file(f, root);
            }
        }
    }

    for entry in &history.entries {
        if entry.undone || entry.status == ActionStatus::DryRun {
            continue;
        }
        if !entry.destination_path.is_file() {
            continue;
        }
        if let Some(root) = roots
            .iter()
            .find(|r| ensure_within_root(r, &entry.destination_path).is_ok())
        {
            push_file(entry.destination_path.clone(), root);
        }
    }

    Ok((files, seen_dirs.len()))
}

pub fn inspect_reverse_all(
    downloads_dir: &Path,
    config: &AppConfig,
    history: &HistoryStore,
) -> AppResult<ReverseAllInfo> {
    if !config.known_destination_roots().iter().any(|r| r.exists()) {
        return Ok(ReverseAllInfo {
            file_count: 0,
            folder_count: 0,
            downloads_dir: clean_path(downloads_dir.to_path_buf())
                .to_string_lossy()
                .into_owned(),
        });
    }
    let (files, folder_count) = collect_restorable_files(config, history)?;
    Ok(ReverseAllInfo {
        file_count: files.len(),
        folder_count,
        downloads_dir: clean_path(downloads_dir.to_path_buf())
            .to_string_lossy()
            .into_owned(),
    })
}

pub fn reverse_all_moves_to_downloads(
    downloads_dir: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<RestoreBatchSummary> {
    if !downloads_dir.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Downloads folder not found at {}",
            downloads_dir.display()
        )));
    }
    if !config.known_destination_roots().iter().any(|r| r.exists()) {
        return Ok(RestoreBatchSummary {
            moved: 0,
            errors: Vec::new(),
            removed_folder: false,
        });
    }
    let (files, _folder_count) = collect_restorable_files(config, history)?;
    let (moved, errors) = move_files_back(
        files,
        None,
        downloads_dir,
        true,
        config,
        hash_index,
        history,
    )?;
    Ok(RestoreBatchSummary {
        moved,
        errors,
        removed_folder: false,
    })
}

pub fn rescan_single_not_sure_file_with<F, R>(
    src: &Path,
    config: &AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
    precomputed_hash: Option<Option<String>>,
    extract_text: F,
) -> AppResult<Option<HistoryEntry>>
where
    F: FnOnce() -> R,
    R: Into<ExtractionResult>,
{
    if !src.is_file() || should_ignore_file(src) {
        return Ok(None);
    }
    config.ensure_system_dirs()?;
    let not_sure_root = config.not_sure_dir();
    let src_canon = ensure_within_root(&not_sure_root, src)?;
    let file_name = src_canon
        .file_name()
        .ok_or_else(|| AppError::FileNotFound("Not sure file has no filename".to_string()))?
        .to_string_lossy()
        .into_owned();

    let hash = match precomputed_hash {
        Some(h) => h.unwrap_or_default(),
        None => sha256_file_bounded(&src_canon, MAX_HASH_BYTES)?.unwrap_or_default(),
    };

    let (target_dir, status, reason, rule_id, duplicate_of) = if !hash.is_empty()
        && let Some(original) = hash_index.find_existing_original(&hash, &src_canon)
    {
        (
            config.duplicates_dir(),
            ActionStatus::Duplicate,
            format!("re-scan: duplicate content matching {}", original.display()),
            None,
            Some(original),
        )
    } else {
        let existing_folders = config.list_subject_folders().unwrap_or_default();
        let initial = classify_file_with_folders(&src_canon, &config.rules, None, &existing_folders);
        let outcome = if needs_content_extraction(&src_canon, &config.rules) {
            let extraction: ExtractionResult = extract_text().into();
            if let Some(text) = extraction.text {
                classify_file_with_folders(&src_canon, &config.rules, Some(&text), &existing_folders)
            } else {
                initial
            }
        } else {
            initial
        };
        let ClassifyOutcome::Matched {
            rule_id,
            folder,
            reason,
        } = outcome
        else {
            return Ok(None);
        };
        let safe_folder = validate_folder_name(&folder)?;
        if safe_folder.eq_ignore_ascii_case(NOT_SURE_DIR)
            || safe_folder.eq_ignore_ascii_case(DUPLICATES_DIR)
        {
            return Ok(None);
        }
        (
            config.destination_root.join(&safe_folder),
            ActionStatus::Moved,
            format!("re-scan: {reason}"),
            Some(rule_id),
            None,
        )
    };

    let mut created_target_dir = false;
    let final_dest = if config.dry_run {
        let proposed = collision_safe_path(&target_dir.join(&file_name));
        if !proposed.starts_with(&config.destination_root) {
            return Err(AppError::path_escape(&proposed));
        }
        proposed
    } else {
        created_target_dir = !target_dir.exists();
        fs::create_dir_all(&target_dir).map_err(|e| AppError::io("create target folder", e))?;
        let prep = (|| {
            let safe_target_dir = ensure_within_root(&config.destination_root, &target_dir)?;
            let proposed_dest = collision_safe_path(&safe_target_dir.join(&file_name));
            ensure_within_root(&config.destination_root, &proposed_dest)
        })();
        match prep {
            Ok(p) => p,
            Err(err) => {
                if created_target_dir {
                    let _ = fs::remove_dir(&target_dir);
                }
                return Err(err);
            }
        }
    };

    if config.dry_run {
        let entry = HistoryEntry {
            id: history.next_id(),
            timestamp_ms: now_unix_ms(),
            file_name,
            source_path: src_canon,
            destination_path: final_dest,
            sha256: String::new(),
            status: ActionStatus::DryRun,
            reason,
            rule_id,
            duplicate_of,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        };
        history.push(entry.clone());
        return Ok(Some(entry));
    }

    if let Err(err) = safe_move_file(&src_canon, &final_dest) {
        if created_target_dir {
            let _ = fs::remove_dir(&target_dir);
        }
        return Err(err);
    }
    if !hash.is_empty() {
        hash_index.remove_if_path(&hash, &src_canon);
        if status != ActionStatus::Duplicate {
            hash_index.record(hash.clone(), final_dest.clone());
        }
    }

    let src_key = normalized_path_key(&src_canon);
    if let Some(existing) = history.entries.iter_mut().find(|e| {
        e.status == ActionStatus::NeedsReview
            && !e.undone
            && normalized_path_key(&e.destination_path) == src_key
    }) {
        existing.destination_path = final_dest;
        existing.status = status;
        existing.rule_id = rule_id;
        existing.duplicate_of = duplicate_of;
        existing.reason = reason;
        existing.timestamp_ms = now_unix_ms();
        existing.suggested_folders.clear();
        return Ok(Some(existing.clone()));
    }

    let entry = HistoryEntry {
        id: history.next_id(),
        timestamp_ms: now_unix_ms(),
        file_name,
        source_path: src_canon,
        destination_path: final_dest,
        sha256: hash,
        status,
        reason,
        rule_id,
        duplicate_of,
        undone: false,
        user_dropped: false,
        from_disk: false,
        returned_to: None,
        suggested_folders: Vec::new(),
        undone_at_ms: None,
    };
    history.push(entry.clone());
    Ok(Some(entry))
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
        let first = downloads.join("lecture_syllabus_notes.pdf");
        let second = downloads.join("lecture_syllabus_notes_copy.pdf");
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
        let existing = school.join("quiz_reviewer.pdf");
        fs::write(&existing, b"existing content").unwrap();

        let incoming = downloads.join("quiz_reviewer.pdf");
        fs::write(&incoming, b"new quiz content").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_file(&incoming, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            entry.destination_path.file_name().unwrap().to_string_lossy(),
            "quiz_reviewer (1).pdf"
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

    #[test]
    fn drop_batch_caps_at_ten_skips_folders_partials_and_system_paths() {
        let (tmp, _downloads, cfg) = setup_env();
        let desktop = tmp.path().join("Desktop");
        let sub = desktop.join("Folder");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&cfg.destination_root).unwrap();
        let inside_dest = cfg.destination_root.join("already_here.pdf");
        fs::write(&inside_dest, b"x").unwrap();
        let partial = desktop.join("dl.pdf.crdownload");
        fs::write(&partial, b"partial").unwrap();

        let mut raw_paths = vec![sub, inside_dest, partial, PathBuf::from(r"C:\Windows\System32\cmd.exe")];
        for i in 0..14 {
            let p = desktop.join(format!("lecture_{i}.pdf"));
            fs::write(&p, format!("data-{i}")).unwrap();
            raw_paths.push(p);
        }

        let (accepted, summary) = filter_dropped_paths(&raw_paths, &cfg);
        assert_eq!(accepted.len(), MAX_DROP_BATCH);
        assert_eq!(summary.skipped_folders, 1);
        assert_eq!(summary.skipped_over_limit, 4);
        assert_eq!(summary.skipped_invalid, 3);
        assert!(is_protected_system_path(Path::new(
            r"C:\Users\demo\AppData\Roaming\SnapShelf\config.json"
        )));
        assert!(is_protected_system_path(Path::new(
            r"C:\Users\demo\AppData\Local\Programs\tool.exe"
        )));
        assert!(is_protected_system_path(Path::new(
            r"C:\Program Files\Tool\readme.txt"
        )));
        assert!(is_protected_system_path(Path::new(
            r"D:\Windows\System32\cmd.exe"
        )));
        assert!(is_protected_system_path(Path::new(
            r"E:\Program Files\AppData\Local\Temp\evil.exe"
        )));
        assert!(is_protected_system_path(Path::new(
            r"C:\Users\demo\.ssh\id_rsa"
        )));
        assert!(is_protected_system_path(Path::new(
            r"C:\Users\demo\.aws\credentials"
        )));
        assert!(is_protected_system_path(Path::new(r"C:\Users")));
        assert!(is_protected_system_path(Path::new(r"\\server\share")));
        assert!(!is_protected_system_path(Path::new(
            r"\\server\share\Downloads\file.pdf"
        )));
        assert!(is_protected_system_path_with(
            Path::new(r"F:\CustomRoot"),
            &[r"f:\customroot".to_string()],
            &[],
            Some(r"c:\users\alice"),
            None,
        ));
        assert!(is_protected_system_path_with(
            Path::new(r"C:\Users\Alice"),
            &[],
            &[],
            Some(r"c:\users\alice"),
            None,
        ));
        assert!(!is_protected_system_path_with(
            Path::new(r"C:\Users\Alice\Downloads"),
            &[],
            &[],
            Some(r"c:\users\alice"),
            None,
        ));
    }

    #[test]
    fn user_dropped_file_sorts_and_undoes_safely_without_overwriting() {
        let (tmp, _downloads, cfg) = setup_env();
        let desktop = tmp.path().join("Desktop");
        fs::create_dir_all(&desktop).unwrap();
        let file = desktop.join("IT-301_lecture_drop.pdf");
        fs::write(&file, b"dropped bytes").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_dropped_file_with(&file, &cfg, &mut index, &mut history, None, || None)
            .unwrap()
            .unwrap();
        assert!(entry.user_dropped);
        assert_eq!(entry.status, ActionStatus::Moved);
        assert!(!file.exists());
        assert!(entry.destination_path.exists());

        fs::write(&file, b"new occupying file").unwrap();
        assert!(matches!(
            undo_entry(&entry.id, &cfg, &mut index, &mut history),
            Err(AppError::UndoConflict(_))
        ));
        fs::remove_file(&file).unwrap();
        let undone = undo_entry(&entry.id, &cfg, &mut index, &mut history).unwrap();
        assert_eq!(undone.status, ActionStatus::Undone);
        assert!(file.exists());
    }

    #[test]
    fn prepare_drop_batch_skips_extraction_for_filename_matches_and_drops_ocr_text() {
        let (tmp, _downloads, cfg) = setup_env();
        let f_match = tmp.path().join("midterm_exam_notes.pdf");
        let f_unsure = tmp.path().join("mystery.pdf");
        fs::write(&f_match, b"filename match").unwrap();
        fs::write(&f_unsure, b"needs content").unwrap();

        let called = std::sync::atomic::AtomicUsize::new(0);
        let prepared = prepare_drop_batch(&[f_match, f_unsure], &cfg.rules, |_p| {
            called.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some("secret-token-xyz lecture".to_string())
        });
        assert_eq!(prepared.len(), 2);
        assert_eq!(called.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(prepared[0].extracted_text.is_none());
        assert!(prepared[1].extracted_text.is_some());

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        for item in prepared {
            let text = item.extracted_text;
            let _ = process_dropped_file_with(
                &item.src,
                &cfg,
                &mut index,
                &mut history,
                item.sha256,
                || text,
            )
            .unwrap();
        }
        let hist_path = tmp.path().join("history.json");
        history.save(&hist_path).unwrap();
        let raw = fs::read_to_string(&hist_path).unwrap();
        assert!(!raw.contains("secret-token-xyz"));
    }

    #[test]
    fn assign_disk_not_sure_moves_file_and_rejects_path_escape() {
        let (_tmp, _downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let disk_file = cfg.not_sure_dir().join("mystery_doc.pdf");
        fs::write(&disk_file, b"disk review file").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        assert!(matches!(
            assign_disk_not_sure_file("../escape.pdf", "School", &cfg, &mut index, &mut history),
            Err(AppError::PathEscape(_))
        ));
        assert!(matches!(
            assign_disk_not_sure_file("..\\escape.pdf", "School", &cfg, &mut index, &mut history),
            Err(AppError::PathEscape(_))
        ));
        assert!(matches!(
            assign_disk_not_sure_file("..", "School", &cfg, &mut index, &mut history),
            Err(AppError::PathEscape(_))
        ));
        assert!(matches!(
            assign_disk_not_sure_file(".", "School", &cfg, &mut index, &mut history),
            Err(AppError::PathEscape(_))
        ));

        let double_dot = cfg.not_sure_dir().join("Student, Alex P..xlsx");
        fs::write(&double_dot, b"double dot name").unwrap();
        let moved_dd =
            assign_disk_not_sure_file("Student, Alex P..xlsx", "School", &cfg, &mut index, &mut history)
                .unwrap();
        assert_eq!(moved_dd.status, ActionStatus::Moved);
        assert!(!double_dot.exists());
        assert!(moved_dd.destination_path.exists());

        let moved = assign_disk_not_sure_file("mystery_doc.pdf", "IT-301", &cfg, &mut index, &mut history)
            .unwrap();
        assert_eq!(moved.status, ActionStatus::Moved);
        assert!(!disk_file.exists());
        assert!(moved.destination_path.exists());
    }

    #[test]
    fn duplicate_move_and_recycle_delete_enforce_duplicates_boundary() {
        let (_tmp, downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();

        let outside = downloads.join("precious.pdf");
        fs::write(&outside, b"do not delete").unwrap();
        let dup_a = cfg.duplicates_dir().join("dup_a.pdf");
        let dup_b = cfg.duplicates_dir().join("dup_b.pdf");
        fs::write(&dup_a, b"copy a").unwrap();
        fs::write(&dup_b, b"copy b").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        assert!(matches!(
            delete_duplicate_file_with(
                None,
                "../Downloads/precious.pdf",
                false,
                &cfg,
                &mut index,
                &mut history,
                |_| panic!("recycle_fn must not run on path escape"),
            ),
            Err(AppError::PathEscape(_))
        ));
        assert!(outside.exists());

        let moved = assign_duplicate_file(None, "dup_a.pdf", "School", &cfg, &mut index, &mut history)
            .unwrap();
        assert_eq!(moved.status, ActionStatus::Moved);
        assert!(!dup_a.exists());
        assert!(moved.destination_path.exists());
    }

    #[test]
    fn inspect_delete_restore_folder_and_reverse_all_stay_safe() {
        let (_tmp, downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let math = cfg.create_subject_folder("Math").unwrap();
        let week1 = math.join("Week1");
        fs::create_dir_all(&week1).unwrap();
        fs::write(week1.join("quiz.pdf"), b"quiz").unwrap();
        fs::write(math.join("syllabus.pdf"), b"syl").unwrap();
        fs::write(cfg.not_sure_dir().join("mystery.txt"), b"mys").unwrap();
        fs::write(downloads.join("syllabus.pdf"), b"existing").unwrap();

        assert!(inspect_subject_folder("Not sure", &cfg).is_err());
        assert!(inspect_subject_folder("_Duplicates", &cfg).is_err());
        assert!(inspect_subject_folder("../Downloads", &cfg).is_err());
        assert!(inspect_subject_folder("Missing", &cfg).is_err());

        let info = inspect_subject_folder("Math", &cfg).unwrap();
        assert_eq!(info.file_count, 2);
        assert_eq!(info.folder_count, 1);

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let syllabus_hash = crate::duplicates::sha256_file(&math.join("syllabus.pdf")).unwrap();
        let tracked_math = HistoryEntry {
            id: "evt-math-1".into(),
            timestamp_ms: 1,
            file_name: "syllabus.pdf".into(),
            source_path: downloads.join("syllabus.pdf"),
            destination_path: math.join("syllabus.pdf"),
            sha256: syllabus_hash.clone(),
            status: ActionStatus::Moved,
            reason: "matched".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        };
        index.record(syllabus_hash.clone(), math.join("syllabus.pdf"));
        history.push(tracked_math);

        assert!(
            delete_subject_folder_with("Math", &cfg, &mut index, &mut history, |_| {
                Err(AppError::Io("mock failure".into()))
            })
            .is_err()
        );
        assert!(!history.entries[0].undone);
        assert_eq!(
            index.find_existing_original(&syllabus_hash, &downloads.join("other.pdf")),
            Some(math.join("syllabus.pdf"))
        );

        let mut recycled = None;
        let target =
            delete_subject_folder_with("Math", &cfg, &mut index, &mut history, |p| {
                recycled = Some(p.to_path_buf());
                Ok(())
            })
            .unwrap();
        assert_eq!(recycled, Some(target));
        assert!(history.entries[0].undone);
        assert_eq!(history.entries[0].status, ActionStatus::Undone);
        assert_eq!(
            index.find_existing_original(&syllabus_hash, &downloads.join("other.pdf")),
            None
        );
        assert!(
            delete_subject_folder_with("Not sure", &cfg, &mut index, &mut history, |_| Ok(()))
                .is_err()
        );

        let res = restore_and_delete_subject_folder("Math", &downloads, &cfg, &mut index, &mut history)
            .unwrap();
        assert_eq!(res.moved, 2);
        assert!(res.errors.is_empty());
        assert!(res.removed_folder);
        assert!(!math.exists());
        assert_eq!(fs::read(downloads.join("syllabus.pdf")).unwrap(), b"existing");
        assert_eq!(fs::read(downloads.join("syllabus (1).pdf")).unwrap(), b"syl");
        assert!(downloads.join("Week1").join("quiz.pdf").exists());

        let rev_info = inspect_reverse_all(&downloads, &cfg, &history).unwrap();
        assert_eq!(rev_info.file_count, 1);

        let rev = reverse_all_moves_to_downloads(&downloads, &cfg, &mut index, &mut history).unwrap();
        assert_eq!(rev.moved, 1);
        assert!(rev.errors.is_empty());
        assert!(downloads.join("mystery.txt").exists());
    }

    #[test]
    fn reverse_all_restores_to_recorded_source_path_with_downloads_fallback() {
        let (tmp, downloads, mut cfg) = setup_env();
        let screenshots = tmp.path().join("Screenshots");
        let missing_dir = tmp.path().join("GoneDir");
        fs::create_dir_all(&screenshots).unwrap();
        fs::create_dir_all(&missing_dir).unwrap();
        cfg.add_watched_dir(&screenshots).unwrap();
        cfg.add_watched_dir(&missing_dir).unwrap();

        let shot = screenshots.join("Screenshot 2026-12-25.png");
        let gone_file = missing_dir.join("IT-301_notes.pdf");
        fs::write(&shot, b"png").unwrap();
        fs::write(&gone_file, b"pdf").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let e1 = process_file(&shot, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        let e2 = process_file(&gone_file, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert!(e1.destination_path.exists());
        assert!(e2.destination_path.exists());

        fs::remove_dir_all(&missing_dir).unwrap();

        let rev = reverse_all_moves_to_downloads(&downloads, &cfg, &mut index, &mut history).unwrap();
        assert_eq!(rev.moved, 2);
        assert!(rev.errors.is_empty());
        assert!(shot.exists());
        assert!(downloads.join("IT-301_notes.pdf").exists());
        let returned = history.find_mut(&e2.id).unwrap().returned_to.clone().unwrap();
        assert!(returned.ends_with("IT-301_notes.pdf") && returned.is_file());
    }

    #[test]
    fn reverse_all_updates_where_an_already_undone_file_went() {
        let (_tmp, downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        fs::write(cfg.not_sure_dir().join("appendix.docx"), b"doc").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let moved = assign_disk_not_sure_file("appendix.docx", "Appendix", &cfg, &mut index, &mut history).unwrap();
        undo_entry(&moved.id, &cfg, &mut index, &mut history).unwrap();

        reverse_all_moves_to_downloads(&downloads, &cfg, &mut index, &mut history).unwrap();

        let returned = history.find_mut(&moved.id).unwrap().returned_to.clone().unwrap();
        assert!(returned.ends_with("appendix.docx") && returned.is_file());
        assert!(!returned.to_string_lossy().contains("Not sure"));
    }

    #[test]
    fn reverse_all_skips_unrelated_files_outside_app_folders() {
        let (_tmp, downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let personal = cfg.destination_root.join("personal.txt");
        let taxes_dir = cfg.destination_root.join("Taxes");
        fs::create_dir_all(&taxes_dir).unwrap();
        let tax_file = taxes_dir.join("2025.pdf");
        fs::write(&personal, b"personal").unwrap();
        fs::write(&tax_file, b"taxes").unwrap();
        fs::write(cfg.not_sure_dir().join("mystery.txt"), b"mys").unwrap();
        fs::write(cfg.duplicates_dir().join("dup.pdf"), b"dup").unwrap();

        let src_note = downloads.join("IT-301_notes.pdf");
        fs::write(&src_note, b"notes").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let moved = process_file(&src_note, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert!(moved.destination_path.exists());

        let rev_info = inspect_reverse_all(&downloads, &cfg, &history).unwrap();
        assert_eq!(rev_info.file_count, 3);

        let rev = reverse_all_moves_to_downloads(&downloads, &cfg, &mut index, &mut history).unwrap();
        assert_eq!(rev.moved, 3);
        assert!(rev.errors.is_empty());
        assert!(personal.exists());
        assert!(tax_file.exists());
        assert!(src_note.exists());
        assert!(downloads.join("mystery.txt").exists());
        assert!(downloads.join("dup.pdf").exists());
    }

    #[cfg(windows)]
    #[test]
    fn fixed_local_drive_rejects_unc_and_accepts_local_repo() {
        assert!(!is_fixed_local_drive(Path::new(r"\\server\share\lib")));
        assert!(is_fixed_local_drive(Path::new(env!("CARGO_MANIFEST_DIR"))));
    }

    #[test]
    fn restore_and_delete_restores_to_recorded_source_and_drop_rejects_git_repo() {
        let (tmp, downloads, mut cfg) = setup_env();
        let screenshots = tmp.path().join("Screenshots");
        let repo = tmp.path().join("MyRepo");
        fs::create_dir_all(&screenshots).unwrap();
        fs::create_dir_all(repo.join(".git")).unwrap();
        let repo_file = repo.join("README.md");
        fs::write(&repo_file, b"repo readme").unwrap();
        cfg.add_watched_dir(&screenshots).unwrap();

        let (accepted, summary) = filter_dropped_paths(std::slice::from_ref(&repo_file), &cfg);
        assert!(accepted.is_empty(), "drop inside git repo must be refused");
        assert_eq!(summary.skipped_invalid, 1);

        let shot = screenshots.join("Screenshot 2026-12-26.png");
        fs::write(&shot, b"png bytes").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let moved = process_file(&shot, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert!(moved.destination_path.exists());
        let folder = moved
            .destination_path
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let res = restore_and_delete_subject_folder(&folder, &downloads, &cfg, &mut index, &mut history)
            .unwrap();
        assert_eq!(res.moved, 1);
        assert!(shot.exists(), "should restore back to Screenshots, not Downloads");
        assert!(!downloads.join("Screenshot 2026-12-26.png").exists());
    }

    #[test]
    fn duplicate_recycle_delete_removes_tracked_duplicate() {
        let (_tmp, _downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let dup_b = cfg.duplicates_dir().join("dup_b.pdf");
        fs::write(&dup_b, b"copy b").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        let deleted = delete_duplicate_file_with(
            None,
            "dup_b.pdf",
            false,
            &cfg,
            &mut index,
            &mut history,
            |p| {
                fs::remove_file(p).map_err(|e| AppError::io("mock recycle", e))
            },
        )
        .unwrap();
        assert_eq!(deleted.file_name().unwrap(), "dup_b.pdf");
        assert!(!dup_b.exists());
    }

    #[test]
    fn delete_duplicate_warns_when_original_is_missing_unless_forced() {
        let (_tmp, downloads, cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let missing_orig = cfg.destination_root.join("School").join("orig.pdf");
        let dup_b = cfg.duplicates_dir().join("orig_copy.pdf");
        fs::write(&dup_b, b"copy").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        history.push(HistoryEntry {
            id: "dup-missing-orig".into(),
            timestamp_ms: 1,
            file_name: "orig_copy.pdf".into(),
            source_path: downloads.join("orig_copy.pdf"),
            destination_path: dup_b.clone(),
            sha256: "abc".into(),
            status: ActionStatus::Duplicate,
            reason: "dup".into(),
            rule_id: None,
            duplicate_of: Some(missing_orig),
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        let err = delete_duplicate_file_with(
            Some("dup-missing-orig"),
            "orig_copy.pdf",
            false,
            &cfg,
            &mut index,
            &mut history,
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("Original file is missing"));
        assert!(dup_b.exists());

        delete_duplicate_file_with(
            Some("dup-missing-orig"),
            "orig_copy.pdf",
            true,
            &cfg,
            &mut index,
            &mut history,
            |p| fs::remove_file(p).map_err(|e| AppError::io("mock recycle", e)),
        )
        .unwrap();
        assert!(!dup_b.exists());
    }

    #[test]
    fn rescan_not_sure_moves_newly_matched_and_leaves_unmatched_untouched() {
        let (_tmp, _downloads, mut cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        let matched = cfg.not_sure_dir().join("cs204_lab1.pdf");
        let still_unsure = cfg.not_sure_dir().join("random_999.png");
        fs::write(&matched, b"lab bytes").unwrap();
        fs::write(&still_unsure, b"random image").unwrap();

        cfg.add_rule(crate::config::SubjectRule {
            id: "rule-cs204".into(),
            name: "CS-204".into(),
            folder: "CS-204".into(),
            keywords: vec!["cs204".into()],
            extensions: vec![],
            enabled: true,
        })
        .unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        let res1 = rescan_single_not_sure_file_with(&matched, &cfg, &mut index, &mut history, None, || None)
            .unwrap()
            .unwrap();
        assert_eq!(res1.status, ActionStatus::Moved);
        assert!(!matched.exists());
        assert!(res1.destination_path.exists());

        let res2 = rescan_single_not_sure_file_with(&still_unsure, &cfg, &mut index, &mut history, None, || None)
            .unwrap();
        assert!(res2.is_none());
        assert!(still_unsure.exists());
    }

    #[test]
    fn oversized_precomputed_none_hash_sorts_without_duplicate_crash() {
        let (_tmp, downloads, cfg) = setup_env();
        let big = downloads.join("lecture_syllabus_recording.mp4");
        fs::write(&big, b"placeholder").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_watched_prepared_with(&big, &cfg, &mut index, &mut history, None, || None)
            .unwrap()
            .unwrap();
        assert_eq!(entry.status, ActionStatus::Moved);
        assert!(entry.sha256.is_empty());
        assert!(entry.destination_path.exists());
    }

    #[test]
    fn screenshot_and_preset_names_run_content_extraction_and_prefer_user_rule() {
        let (tmp, downloads, mut cfg) = setup_env();
        cfg.add_rule(crate::config::SubjectRule {
            id: "rule-it301".into(),
            name: "IT-301".into(),
            folder: "IT-301".into(),
            keywords: vec!["it-301".into(), "normalization".into()],
            extensions: vec![],
            enabled: true,
        })
        .unwrap();

        let shot = downloads.join("Screenshot 2026-12-25.png");
        fs::write(&shot, b"fake png bytes").unwrap();
        let pdf = downloads.join("Lecture_04.pdf");
        fs::write(&pdf, b"fake pdf bytes").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        let e_shot = process_file(
            &shot,
            &cfg,
            &mut index,
            &mut history,
            Some("secret-token IT 301 Midterm Lecture"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(e_shot.status, ActionStatus::Moved);
        assert!(e_shot.destination_path.to_string_lossy().contains("IT-301"));
        assert!(!e_shot.reason.contains("secret-token"));

        let e_pdf = process_file(
            &pdf,
            &cfg,
            &mut index,
            &mut history,
            Some("Database normalization lecture"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(e_pdf.status, ActionStatus::Moved);
        assert!(e_pdf.destination_path.to_string_lossy().contains("IT-301"));

        let hist_path = tmp.path().join("history.json");
        history.save(&hist_path).unwrap();
        let raw = fs::read_to_string(&hist_path).unwrap();
        assert!(!raw.contains("secret-token"));
    }

    #[test]
    fn ambiguous_tie_and_existing_folder_match_populate_suggested_folders_without_ocr_leak() {
        let (tmp, downloads, mut cfg) = setup_env();
        cfg.create_subject_folder("Receipts").unwrap();
        cfg.add_rule(crate::config::SubjectRule {
            id: "rule-bio".into(),
            name: "Biology".into(),
            folder: "Biology".into(),
            keywords: vec!["cell".into()],
            extensions: vec![],
            enabled: true,
        })
        .unwrap();
        cfg.add_rule(crate::config::SubjectRule {
            id: "rule-chem".into(),
            name: "Chemistry".into(),
            folder: "Chemistry".into(),
            keywords: vec!["molecule".into()],
            extensions: vec![],
            enabled: true,
        })
        .unwrap();

        let tie_file = downloads.join("IMG_1111.png");
        fs::write(&tie_file, b"tie").unwrap();
        let receipt_file = downloads.join("IMG_2222.png");
        fs::write(&receipt_file, b"receipt").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();

        let e_tie = process_file(
            &tie_file,
            &cfg,
            &mut index,
            &mut history,
            Some("private-code-99 cell molecule"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(e_tie.status, ActionStatus::NeedsReview);
        assert_eq!(e_tie.suggested_folders, vec!["Biology", "Chemistry"]);
        assert!(!e_tie.reason.contains("private-code-99"));

        let e_rec = process_file(
            &receipt_file,
            &cfg,
            &mut index,
            &mut history,
            Some("private-pin-88 receipts total"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(e_rec.status, ActionStatus::NeedsReview);
        assert_eq!(e_rec.suggested_folders, vec!["Receipts"]);

        let hist_path = tmp.path().join("history.json");
        history.save(&hist_path).unwrap();
        let raw = fs::read_to_string(&hist_path).unwrap();
        assert!(!raw.contains("private-code-99"));
        assert!(!raw.contains("private-pin-88"));
    }

    #[test]
    fn cross_device_move_refuses_overwrite_and_cleans_dest_on_locked_source() {
        let tmp = tempdir().unwrap();
        let src = tmp.path().join("src.pdf");
        let existing_dest = tmp.path().join("existing.pdf");
        fs::write(&src, b"new bytes").unwrap();
        fs::write(&existing_dest, b"keep me").unwrap();

        let err_exists = cross_device_move_with(&src, &existing_dest, |_| Ok(()));
        assert!(matches!(err_exists, Err(AppError::UndoConflict(_))));
        assert_eq!(fs::read(&existing_dest).unwrap(), b"keep me");
        assert!(src.exists());

        let locked_dest = tmp.path().join("locked_dest.pdf");
        let err_locked = cross_device_move_with(&src, &locked_dest, |_| {
            Err(std::io::Error::from_raw_os_error(32))
        });
        assert!(matches!(err_locked, Err(AppError::FileLocked(_))));
        assert!(!locked_dest.exists());
        assert_eq!(fs::read(&src).unwrap(), b"new bytes");
    }

    #[test]
    fn rescan_not_sure_routes_duplicates_without_overwriting_original_hash() {
        let (_tmp, downloads, mut cfg) = setup_env();
        cfg.ensure_system_dirs().unwrap();
        cfg.add_rule(crate::config::SubjectRule {
            id: "rule-bio".into(),
            name: "Biology".into(),
            folder: "Biology".into(),
            keywords: vec!["bio101".into()],
            extensions: vec![],
            enabled: true,
        })
        .unwrap();

        let orig = downloads.join("bio101_notes.pdf");
        fs::write(&orig, b"shared biology notes").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let orig_entry = process_file(&orig, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        assert_eq!(orig_entry.status, ActionStatus::Moved);

        let copy_in_ns = cfg.not_sure_dir().join("bio101_copy.pdf");
        fs::write(&copy_in_ns, b"shared biology notes").unwrap();
        let rescanned =
            rescan_single_not_sure_file_with(&copy_in_ns, &cfg, &mut index, &mut history, None, || {
                None
            })
            .unwrap()
            .unwrap();

        assert_eq!(rescanned.status, ActionStatus::Duplicate);
        assert!(!copy_in_ns.exists());
        assert!(rescanned
            .destination_path
            .starts_with(clean_path(fs::canonicalize(cfg.duplicates_dir()).unwrap())));
        assert_eq!(
            index.find_existing_original(&orig_entry.sha256, &downloads.join("probe.pdf")),
            Some(orig_entry.destination_path.clone())
        );

        let moved_dup =
            assign_duplicate_file(Some(&rescanned.id), "bio101_copy.pdf", "School", &cfg, &mut index, &mut history)
                .unwrap();
        assert_eq!(moved_dup.status, ActionStatus::Moved);
        assert_eq!(
            index.find_existing_original(&orig_entry.sha256, &downloads.join("probe2.pdf")),
            Some(orig_entry.destination_path)
        );
    }

    #[test]
    fn extraction_note_appears_in_not_sure_reason_without_leaking_text() {
        let (_tmp, downloads, mut cfg) = setup_env();
        cfg.dry_run = false;
        let pdf = downloads.join("protected_scan.pdf");
        fs::write(&pdf, b"encrypted payload").unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry = process_watched_prepared_with(&pdf, &cfg, &mut index, &mut history, None, || {
            ExtractionResult {
                text: None,
                note: Some(ExtractionNote::EncryptedPdf),
            }
        })
        .unwrap()
        .unwrap();

        assert_eq!(entry.status, ActionStatus::NeedsReview);
        assert!(entry.reason.contains("encrypted PDF"));
        assert!(!entry.reason.contains("encrypted payload"));
    }

    #[cfg(windows)]
    #[test]
    fn locked_move_returns_friendly_error_and_removes_empty_new_folder() {
        use std::os::windows::fs::OpenOptionsExt;

        let (_tmp, downloads, mut cfg) = setup_env();
        cfg.dry_run = false;
        let locked = downloads.join("lecture_locked.pdf");
        fs::write(&locked, b"lecture bytes").unwrap();
        let _guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(1)
            .open(&locked)
            .unwrap();

        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let err = process_file(&locked, &cfg, &mut index, &mut history, None).unwrap_err();
        assert!(matches!(err, AppError::FileLocked(_)));
        let msg = err.to_string();
        assert!(msg.contains("lecture_locked.pdf is open in another program."));
        assert!(!msg.contains("os error 32"));
        assert!(
            !cfg.destination_root.join("School").exists(),
            "empty School folder created for a failed move must be cleaned up"
        );
    }

    #[test]
    fn undo_and_reverse_all_work_after_changing_destination_root() {
        let (tmp, downloads, mut cfg) = setup_env();
        cfg.dry_run = false;
        let old_lib = cfg.destination_root.clone();
        let new_lib = tmp.path().join("NewLibrary");
        let outside = tmp.path().join("Outside");
        fs::create_dir_all(&new_lib).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let src_a = downloads.join("lecture_a.pdf");
        let src_b = downloads.join("lecture_b.pdf");
        fs::write(&src_a, b"alpha").unwrap();
        fs::write(&src_b, b"beta").unwrap();
        let mut index = HashIndex::default();
        let mut history = HistoryStore::default();
        let entry_a = process_file(&src_a, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();
        let entry_b = process_file(&src_b, &cfg, &mut index, &mut history, None)
            .unwrap()
            .unwrap();

        let outside_file = outside.join("stranger.pdf");
        fs::write(&outside_file, b"stranger").unwrap();
        history.push(HistoryEntry {
            id: "evt-outside".into(),
            timestamp_ms: 1,
            file_name: "stranger.pdf".into(),
            source_path: downloads.join("stranger.pdf"),
            destination_path: outside_file,
            sha256: String::new(),
            status: ActionStatus::Moved,
            reason: "bad".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        cfg.set_destination_root_with_drive_check(&new_lib, |_| true)
            .unwrap();
        let expected_old = fs::canonicalize(&old_lib).map(clean_path).unwrap_or(old_lib);
        assert_eq!(cfg.previous_destination_roots, vec![expected_old]);

        undo_entry(&entry_a.id, &cfg, &mut index, &mut history).unwrap();
        assert!(src_a.is_file());
        assert!(!entry_a.destination_path.exists());

        assert!(matches!(
            undo_entry("evt-outside", &cfg, &mut index, &mut history),
            Err(AppError::PathEscape(_))
        ));

        let info = inspect_reverse_all(&downloads, &cfg, &history).unwrap();
        assert_eq!(info.file_count, 1);
        let summary = reverse_all_moves_to_downloads(&downloads, &cfg, &mut index, &mut history)
            .unwrap();
        assert_eq!(summary.moved, 1);
        assert!(summary.errors.is_empty());
        assert!(src_b.is_file());
        assert!(!entry_b.destination_path.exists());
    }
}
