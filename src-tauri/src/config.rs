use crate::error::{AppError, AppResult};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub const NOT_SURE_DIR: &str = "Not sure";
pub const DUPLICATES_DIR: &str = "_Duplicates";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubjectRule {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub keywords: Vec<String>,
    pub extensions: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MascotMode {
    Stand,
    #[default]
    Patrol,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PeekEdge {
    #[default]
    None,
    Top,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct MascotPosition {
    pub x: i32,
    pub y: i32,
}

pub const MASCOT_SCHEMA_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MascotConfig {
    #[serde(default)]
    pub schema_version: u8,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: MascotMode,
    #[serde(default)]
    pub peek_edge: PeekEdge,
    #[serde(default)]
    pub position: Option<MascotPosition>,
    #[serde(default = "default_true")]
    pub auto_hide_fullscreen: bool,
    #[serde(default)]
    pub sound_enabled: bool,
    #[serde(default)]
    pub reduced_motion: bool,
}

fn default_true() -> bool {
    true
}

impl Default for MascotConfig {
    fn default() -> Self {
        Self {
            schema_version: MASCOT_SCHEMA_VERSION,
            enabled: true,
            mode: MascotMode::Patrol,
            peek_edge: PeekEdge::None,
            position: None,
            auto_hide_fullscreen: true,
            sound_enabled: false,
            reduced_motion: false,
        }
    }
}

pub fn migrate_legacy_mascot_config(config: &mut AppConfig) -> bool {
    if config.mascot.schema_version >= MASCOT_SCHEMA_VERSION {
        if config.mascot.peek_edge == PeekEdge::Top {
            config.mascot.peek_edge = PeekEdge::None;
            return true;
        }
        return false;
    }
    config.mascot.schema_version = MASCOT_SCHEMA_VERSION;
    config.mascot.mode = MascotMode::Patrol;
    config.mascot.peek_edge = PeekEdge::None;
    config.mascot.position = None;
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub watched_dirs: Vec<PathBuf>,
    pub destination_root: PathBuf,
    pub dry_run: bool,
    pub paused: bool,
    pub rules: Vec<SubjectRule>,
    #[serde(default)]
    pub mascot: MascotConfig,
    #[serde(default)]
    pub first_run_completed: bool,
    #[serde(default)]
    pub tutorial_completed: bool,
    #[serde(default = "default_true")]
    pub shortcut_enabled: bool,
    #[serde(default)]
    pub auto_watch_screenshots: bool,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub rail_collapsed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_destination_roots: Vec<PathBuf>,
}

const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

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

pub fn normalized_path_key(path: &Path) -> String {
    let cleaned = clean_path(path.to_path_buf())
        .to_string_lossy()
        .replace('/', "\\");
    #[cfg(windows)]
    {
        cleaned.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        cleaned
    }
}

pub fn starter_presets() -> Vec<SubjectRule> {
    vec![
        SubjectRule {
            id: "preset-school".to_string(),
            name: "School".to_string(),
            folder: "School".to_string(),
            keywords: vec![
                "lecture",
                "syllabus",
                "assignment",
                "homework",
                "exam",
                "midterm",
                "finals",
                "quiz",
                "reviewer",
                "handout",
                "module",
                "slides",
                "worksheet",
                "lab",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            extensions: Vec::new(),
            enabled: true,
        },
        SubjectRule {
            id: "preset-screenshots".to_string(),
            name: "Screenshots".to_string(),
            folder: "Screenshots".to_string(),
            keywords: vec!["screenshot", "screen shot", "snip", "screen capture"]
                .into_iter()
                .map(String::from)
                .collect(),
            extensions: Vec::new(),
            enabled: true,
        },
    ]
}

fn canon_or_clean(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(clean_path)
        .unwrap_or_else(|_| clean_path(path.to_path_buf()))
}

fn same_normalized_path(a: &Path, b: &Path) -> bool {
    normalized_path_key(&canon_or_clean(a)) == normalized_path_key(&canon_or_clean(b))
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ka = normalized_path_key(&canon_or_clean(a));
    let kb = normalized_path_key(&canon_or_clean(b));
    ka == kb || ka.starts_with(&format!("{kb}\\")) || kb.starts_with(&format!("{ka}\\"))
}

pub(crate) fn has_git_ancestor(dir: &Path) -> bool {
    dir.ancestors().any(|ancestor| ancestor.join(".git").exists())
}

fn canonical_root_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path)
        .map(crate::mover::clean_path)
        .unwrap_or_else(|_| crate::mover::clean_path(path.to_path_buf()));
    normalized_path_key(&resolved)
}

impl AppConfig {
    pub fn with_defaults(watched_dirs: Vec<PathBuf>, destination_root: PathBuf) -> Self {
        Self {
            watched_dirs,
            destination_root,
            dry_run: true,
            paused: true,
            rules: starter_presets(),
            mascot: MascotConfig::default(),
            first_run_completed: false,
            tutorial_completed: false,
            shortcut_enabled: true,
            auto_watch_screenshots: false,
            sidebar_collapsed: false,
            rail_collapsed: false,
            previous_destination_roots: Vec::new(),
        }
    }

    pub fn not_sure_dir(&self) -> PathBuf {
        self.destination_root.join(NOT_SURE_DIR)
    }

    pub fn duplicates_dir(&self) -> PathBuf {
        self.destination_root.join(DUPLICATES_DIR)
    }

    pub fn ensure_system_dirs(&self) -> AppResult<()> {
        fs::create_dir_all(&self.destination_root)
            .map_err(|e| AppError::io("create I-Ligpit root", e))?;
        fs::create_dir_all(self.not_sure_dir())
            .map_err(|e| AppError::io("create Not sure folder", e))?;
        fs::create_dir_all(self.duplicates_dir())
            .map_err(|e| AppError::io("create _Duplicates folder", e))?;
        Ok(())
    }

    pub fn add_rule(&mut self, rule: SubjectRule) -> AppResult<SubjectRule> {
        validate_rule(&rule)?;
        if self
            .rules
            .iter()
            .any(|r| r.id == rule.id || r.name.eq_ignore_ascii_case(&rule.name))
        {
            return Err(AppError::DuplicateRule(format!(
                "A rule named '{}' already exists",
                rule.name
            )));
        }
        self.rules.push(rule.clone());
        Ok(rule)
    }

    pub fn update_rule(&mut self, updated: SubjectRule) -> AppResult<SubjectRule> {
        validate_rule(&updated)?;
        if self
            .rules
            .iter()
            .any(|r| r.id != updated.id && r.name.eq_ignore_ascii_case(&updated.name))
        {
            return Err(AppError::DuplicateRule(format!(
                "Another rule named '{}' already exists",
                updated.name
            )));
        }
        let slot = self
            .rules
            .iter_mut()
            .find(|r| r.id == updated.id)
            .ok_or_else(|| AppError::RuleNotFound(format!("Rule '{}' not found", updated.id)))?;
        *slot = updated.clone();
        Ok(updated)
    }

    pub fn known_destination_roots(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for root in std::iter::once(&self.destination_root).chain(self.previous_destination_roots.iter()) {
            let key = canonical_root_key(root);
            if seen.insert(key) {
                out.push(root.clone());
            }
        }
        out
    }

    pub fn set_destination_root(&mut self, dir: &Path) -> AppResult<PathBuf> {
        self.set_destination_root_with_drive_check(dir, crate::mover::is_fixed_local_drive)
    }

    pub fn set_destination_root_with_drive_check<F>(
        &mut self,
        dir: &Path,
        is_fixed_drive: F,
    ) -> AppResult<PathBuf>
    where
        F: FnOnce(&Path) -> bool,
    {
        if !dir.is_dir() {
            return Err(AppError::FileNotFound(format!(
                "Folder does not exist: {}",
                dir.display()
            )));
        }
        let canon = crate::mover::clean_path(
            fs::canonicalize(dir).map_err(|e| AppError::io("canonicalize library folder", e))?,
        );
        if !is_fixed_drive(&canon) {
            return Err(AppError::InvalidFolderName(
                "Library folder must be on a fixed local drive. USB and network drives are not supported in beta.".to_string(),
            ));
        }
        self.validate_destination_candidate(&canon)?;
        let is_non_empty = fs::read_dir(&canon)
            .map_err(|e| AppError::io("read library folder", e))?
            .next()
            .is_some();
        let already_library = canon
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("I-Ligpit Library"))
            && (canon.join(NOT_SURE_DIR).is_dir() || canon.join(DUPLICATES_DIR).is_dir());
        let resolved = if is_non_empty && !already_library {
            let sub = canon.join("I-Ligpit Library");
            self.validate_destination_candidate(&sub)?;
            sub
        } else {
            canon
        };
        let prev = self.destination_root.clone();
        let prev_history = self.previous_destination_roots.clone();
        let resolved_key = canonical_root_key(&resolved);
        let prev_canon = fs::canonicalize(&prev)
            .map(crate::mover::clean_path)
            .unwrap_or_else(|_| crate::mover::clean_path(prev.clone()));
        let prev_key = normalized_path_key(&prev_canon);
        if resolved_key != prev_key {
            self.previous_destination_roots.retain(|p| {
                let k = canonical_root_key(p);
                k != resolved_key && k != prev_key
            });
            self.previous_destination_roots.push(prev_canon);
        }
        self.destination_root = resolved.clone();
        if let Err(err) = self.ensure_system_dirs() {
            self.destination_root = prev;
            self.previous_destination_roots = prev_history;
            return Err(err);
        }
        Ok(resolved)
    }

    fn validate_destination_candidate(&self, candidate: &Path) -> AppResult<()> {
        if crate::mover::is_protected_system_path(candidate) {
            return Err(AppError::PathEscape(format!(
                "Refused protected system folder: {}",
                candidate.display()
            )));
        }
        if has_git_ancestor(candidate) {
            return Err(AppError::InvalidFolderName(
                "Cannot use a git repository (or folder inside one) as the I-Ligpit sorted library".to_string(),
            ));
        }
        let overlaps_watched = self
            .watched_dirs
            .iter()
            .any(|watched| paths_overlap(candidate, watched));
        if overlaps_watched {
            return Err(AppError::InvalidFolderName(
                "Sorted library folder cannot be inside or contain a watched folder".to_string(),
            ));
        }
        Ok(())
    }

    pub fn add_watched_dir(&mut self, dir: &Path) -> AppResult<PathBuf> {
        if !dir.is_dir() {
            return Err(AppError::FileNotFound(format!(
                "Folder does not exist: {}",
                dir.display()
            )));
        }
        let canon = crate::mover::clean_path(
            fs::canonicalize(dir).map_err(|e| AppError::io("canonicalize watched folder", e))?,
        );
        if crate::mover::is_protected_system_path(&canon) {
            return Err(AppError::PathEscape(format!(
                "Refused protected system folder: {}",
                canon.display()
            )));
        }
        if has_git_ancestor(&canon) {
            return Err(AppError::InvalidFolderName(
                "Cannot watch a git repository or a folder inside one".to_string(),
            ));
        }
        if paths_overlap(&canon, &self.destination_root) {
            return Err(AppError::InvalidFolderName(
                "Cannot watch the I-Ligpit destination folder or a folder containing it".to_string(),
            ));
        }
        let already_exists = self
            .watched_dirs
            .iter()
            .any(|existing| same_normalized_path(existing, &canon));
        if already_exists {
            return Err(AppError::DuplicateRule(format!(
                "Already watching '{}'",
                canon.display()
            )));
        }
        self.watched_dirs.push(canon.clone());
        Ok(canon)
    }

    pub fn remove_watched_dir(&mut self, dir: &Path) -> AppResult<()> {
        let before = self.watched_dirs.len();
        self.watched_dirs
            .retain(|existing| !same_normalized_path(existing, dir));
        if self.watched_dirs.len() == before {
            return Err(AppError::FileNotFound(format!(
                "Folder '{}' is not in watched list",
                dir.display()
            )));
        }
        if dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("Screenshots"))
        {
            self.auto_watch_screenshots = false;
        }
        Ok(())
    }

    pub fn replace_watched_dir(&mut self, old_dir: &Path, new_dir: &Path) -> AppResult<PathBuf> {
        if !new_dir.is_dir() {
            return Err(AppError::FileNotFound(format!(
                "Folder does not exist: {}",
                new_dir.display()
            )));
        }
        let Some(pos) = self
            .watched_dirs
            .iter()
            .position(|existing| same_normalized_path(existing, old_dir))
        else {
            return Err(AppError::FileNotFound(format!(
                "Folder '{}' is not in watched list",
                old_dir.display()
            )));
        };

        let new_canon = crate::mover::clean_path(
            fs::canonicalize(new_dir).map_err(|e| AppError::io("canonicalize watched folder", e))?,
        );
        if crate::mover::is_protected_system_path(&new_canon) {
            return Err(AppError::PathEscape(format!(
                "Refused protected system folder: {}",
                new_canon.display()
            )));
        }
        if has_git_ancestor(&new_canon) {
            return Err(AppError::InvalidFolderName(
                "Cannot watch a git repository or a folder inside one".to_string(),
            ));
        }
        if paths_overlap(&new_canon, &self.destination_root) {
            return Err(AppError::InvalidFolderName(
                "Cannot watch the I-Ligpit destination folder or a folder containing it".to_string(),
            ));
        }
        let duplicate_other = self.watched_dirs.iter().enumerate().any(|(idx, existing)| {
            idx != pos && same_normalized_path(existing, &new_canon)
        });
        if duplicate_other {
            return Err(AppError::DuplicateRule(format!(
                "Already watching '{}'",
                new_canon.display()
            )));
        }
        self.watched_dirs[pos] = new_canon.clone();
        Ok(new_canon)
    }

    pub fn reset_watched_dirs(&mut self, defaults: Vec<PathBuf>) -> AppResult<Vec<PathBuf>> {
        if defaults.is_empty() {
            return Err(AppError::FileNotFound(
                "Default Downloads folder was not found on this PC".to_string(),
            ));
        }
        let prev = std::mem::take(&mut self.watched_dirs);
        for dir in defaults {
            if let Err(err) = self.add_watched_dir(&dir) {
                self.watched_dirs = prev;
                return Err(err);
            }
        }
        Ok(self.watched_dirs.clone())
    }

    pub fn learn_keyword_for_folder(&mut self, folder: &str, raw_keyword: &str) -> AppResult<bool> {
        let clean_folder = validate_folder_name(folder)?;
        let kw = raw_keyword.trim().to_lowercase();
        if kw.chars().count() < 2 {
            return Ok(false);
        }
        if let Some(rule) = self
            .rules
            .iter_mut()
            .find(|r| r.folder.eq_ignore_ascii_case(&clean_folder))
        {
            if rule.keywords.iter().any(|k| k.trim().eq_ignore_ascii_case(&kw)) {
                return Ok(false);
            }
            rule.keywords.push(kw);
            rule.enabled = true;
            return Ok(true);
        }
        let mut rule_name = clean_folder.clone();
        if self
            .rules
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(&rule_name))
        {
            rule_name = format!("{clean_folder} (folder)");
        }
        let new_rule = SubjectRule {
            id: format!("rule-learned-{}-{}", now_unix_ms(), self.rules.len() + 1),
            name: rule_name,
            folder: clean_folder,
            keywords: vec![kw],
            extensions: Vec::new(),
            enabled: true,
        };
        self.rules.push(new_rule);
        Ok(true)
    }

    pub fn delete_rule(&mut self, rule_id: &str) -> AppResult<()> {
        let prev_len = self.rules.len();
        self.rules.retain(|r| r.id != rule_id);
        if self.rules.len() == prev_len {
            return Err(AppError::RuleNotFound(format!(
                "Rule '{rule_id}' not found"
            )));
        }
        Ok(())
    }

    pub fn create_subject_folder(&self, name: &str) -> AppResult<PathBuf> {
        let clean = validate_folder_name(name)?;
        if clean.eq_ignore_ascii_case(NOT_SURE_DIR) || clean.eq_ignore_ascii_case(DUPLICATES_DIR) {
            return Err(AppError::InvalidFolderName(format!(
                "'{clean}' is reserved by I-Ligpit"
            )));
        }
        self.ensure_system_dirs()?;
        let target = self.destination_root.join(&clean);
        let root_canon = fs::canonicalize(&self.destination_root)
            .map_err(|e| AppError::io("canonicalize I-Ligpit root", e))?;
        let candidate_parent = target
            .parent()
            .ok_or_else(|| AppError::path_escape(&target))?;
        let parent_canon = fs::canonicalize(candidate_parent)
            .map_err(|e| AppError::io("canonicalize parent directory", e))?;
        if parent_canon != root_canon {
            return Err(AppError::path_escape(&target));
        }
        fs::create_dir_all(&target).map_err(|e| AppError::io("create subject folder", e))?;
        Ok(target)
    }

    pub fn list_subject_folders(&self) -> AppResult<Vec<String>> {
        if !self.destination_root.exists() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.destination_root)
            .map_err(|e| AppError::io("read I-Ligpit root", e))?
        {
            let entry = entry.map_err(|e| AppError::io("read I-Ligpit folder entry", e))?;
            if !entry
                .file_type()
                .map_err(|e| AppError::io("inspect folder type", e))?
                .is_dir()
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case(NOT_SURE_DIR) || name.eq_ignore_ascii_case(DUPLICATES_DIR) {
                continue;
            }
            names.push(name);
        }
        names.sort_by_key(|n| n.to_lowercase());
        Ok(names)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFileItem {
    pub file_name: String,
    pub path: PathBuf,
    pub modified_ms: u64,
}

pub fn list_files_in_dir(dir: &Path) -> Vec<DiskFileItem> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || crate::watcher::should_ignore_file(&path) {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let modified_ms = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        out.push(DiskFileItem {
            file_name,
            path: crate::mover::clean_path(fs::canonicalize(&path).unwrap_or(path)),
            modified_ms,
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.modified_ms));
    out
}

pub fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for path in paths {
        let canon = fs::canonicalize(&path)
            .map(crate::mover::clean_path)
            .unwrap_or_else(|_| path.clone());
        if !seen.contains(&canon) {
            seen.push(canon.clone());
            out.push(canon);
        }
    }
    out
}

pub fn validate_folder_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidFolderName(
            "Folder name cannot be empty".to_string(),
        ));
    }
    if trimmed.ends_with('.') || trimmed.contains("..") {
        return Err(AppError::InvalidFolderName(format!(
            "Invalid folder name '{trimmed}'"
        )));
    }
    let bad_chars = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    if trimmed.chars().any(|c| bad_chars.contains(&c) || c.is_control()) {
        return Err(AppError::InvalidFolderName(format!(
            "Folder name '{trimmed}' contains invalid characters"
        )));
    }
    let mut components = Path::new(trimmed).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(AppError::InvalidFolderName(format!(
                "Folder name '{trimmed}' must be a single folder segment"
            )));
        }
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    if RESERVED_WINDOWS_NAMES.contains(&stem.as_str()) {
        return Err(AppError::InvalidFolderName(format!(
            "Folder name '{trimmed}' is reserved on Windows"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_rule(rule: &SubjectRule) -> AppResult<()> {
    if rule.id.trim().is_empty() || rule.name.trim().is_empty() {
        return Err(AppError::InvalidRule(
            "Rule id and name are required".to_string(),
        ));
    }
    validate_folder_name(&rule.folder)?;
    for kw in &rule.keywords {
        let trimmed = kw.trim();
        if !trimmed.is_empty() && trimmed.chars().count() < 2 {
            return Err(AppError::InvalidRule(
                "Keywords must be at least 2 characters long".to_string(),
            ));
        }
    }
    let has_keyword = rule.keywords.iter().any(|k| !k.trim().is_empty());
    let has_ext = rule.extensions.iter().any(|e| !e.trim().is_empty());
    if !has_keyword && !has_ext {
        return Err(AppError::InvalidRule(
            "Add at least one keyword or file extension".to_string(),
        ));
    }
    Ok(())
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    write_json_atomic_with_rename(path, value, |src, dst| fs::rename(src, dst))
}

fn write_json_atomic_with_rename<T: Serialize, F>(
    path: &Path,
    value: &T,
    mut rename_fn: F,
) -> AppResult<()>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::io("create state dir", e))?;
    }
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{}-{seq}", std::process::id(), now_unix_ms()));
    let payload = serde_json::to_vec_pretty(value)?;
    {
        let mut file = File::create(&tmp).map_err(|e| AppError::io("create temp state file", e))?;
        file.write_all(&payload)
            .map_err(|e| AppError::io("write temp state file", e))?;
        file.sync_all()
            .map_err(|e| AppError::io("sync temp state file", e))?;
    }
    for attempt in 1..=4 {
        match rename_fn(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if crate::watcher::is_lock_error(&e) && attempt < 4 => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(AppError::io("commit state file", e));
            }
        }
    }
    unreachable!("rename loop always returns")
}

pub fn mark_tutorial_completed(config: &mut AppConfig, path: &Path) -> AppResult<()> {
    let previous = config.tutorial_completed;
    config.tutorial_completed = true;
    write_json_atomic(path, config).inspect_err(|_| config.tutorial_completed = previous)
}

pub fn save_panel_layout(
    config: &mut AppConfig,
    path: &Path,
    sidebar_collapsed: bool,
    rail_collapsed: bool,
) -> AppResult<()> {
    let prev_sidebar = config.sidebar_collapsed;
    let prev_rail = config.rail_collapsed;
    config.sidebar_collapsed = sidebar_collapsed;
    config.rail_collapsed = rail_collapsed;
    write_json_atomic(path, config).inspect_err(|_| {
        config.sidebar_collapsed = prev_sidebar;
        config.rail_collapsed = prev_rail;
    })
}

pub fn read_json_or_default<T: DeserializeOwned>(path: &Path, default: impl FnOnce() -> T) -> AppResult<T> {
    if !path.exists() {
        return Ok(default());
    }
    let bytes = fs::read(path).map_err(|e| AppError::io("read state file", e))?;
    let payload = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(serde_json::from_slice(payload)?)
}

pub fn read_json_or_recover<T: DeserializeOwned>(
    path: &Path,
    default: impl FnOnce() -> T,
) -> AppResult<(T, Option<String>)> {
    if !path.exists() {
        return Ok((default(), None));
    }
    let bytes = fs::read(path).map_err(|e| AppError::io("read state file", e))?;
    let payload = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    match serde_json::from_slice(payload) {
        Ok(val) => Ok((val, None)),
        Err(err) => {
            let mut backup_os = path.as_os_str().to_os_string();
            backup_os.push(format!(".corrupt-{}.bak", now_unix_ms()));
            let backup_path = PathBuf::from(backup_os);
            let _ = fs::rename(path, &backup_path);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let backup_name = backup_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| backup_path.display().to_string());
            Ok((
                default(),
                Some(format!(
                    "Recovered from corrupt {name} ({err}); saved backup as {backup_name} and loaded defaults."
                )),
            ))
        }
    }
}

pub fn cleanup_stale_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy()) else {
            continue;
        };
        if !name.contains(".tmp-") {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age.as_secs() >= 3600);
        if old {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn starter_presets_include_only_school_and_screenshots_and_are_deletable() {
        let tmp = tempdir().unwrap();
        let mut cfg = AppConfig::with_defaults(vec![tmp.path().join("Downloads")], tmp.path().join("SnapShelf"));
        let names: Vec<_> = cfg.rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["School", "Screenshots"]);
        assert!(cfg.dry_run);

        cfg.delete_rule("preset-school").unwrap();
        cfg.delete_rule("preset-screenshots").unwrap();
        assert!(cfg.rules.is_empty());
        assert!(matches!(cfg.delete_rule("preset-school"), Err(AppError::RuleNotFound(_))));
    }

    #[test]
    fn rejects_invalid_and_reserved_folder_names() {
        for bad in ["", "   ", "../outside", "a/b", "a\\b", "C:", "CON", "CONIN$", "CONOUT$", "nul.txt", "trail.", "Not sure", "_Duplicates"] {
            let tmp = tempdir().unwrap();
            let cfg = AppConfig::with_defaults(vec![], tmp.path().join("SnapShelf"));
            assert!(
                cfg.create_subject_folder(bad).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn creates_valid_subject_folder_and_persists_json_atomically() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("SnapShelf");
        let cfg = AppConfig::with_defaults(vec![], root.clone());
        let created = cfg.create_subject_folder("IT-301").unwrap();
        assert_eq!(created, root.join("IT-301"));
        assert!(created.is_dir());
        assert!(cfg.not_sure_dir().is_dir());
        assert!(cfg.duplicates_dir().is_dir());

        let state_path = tmp.path().join("config.json");
        write_json_atomic(&state_path, &cfg).unwrap();
        let mut updated = cfg.clone();
        updated.dry_run = false;
        write_json_atomic(&state_path, &updated).unwrap();
        let reloaded: AppConfig = read_json_or_default(&state_path, || cfg.clone()).unwrap();
        assert!(!reloaded.dry_run);
        assert_eq!(cfg.list_subject_folders().unwrap(), vec!["IT-301"]);
    }

    #[test]
    fn rejects_empty_rule_without_keywords_or_extensions() {
        let tmp = tempdir().unwrap();
        let mut cfg = AppConfig::with_defaults(vec![], tmp.path().join("SnapShelf"));
        let err = cfg.add_rule(SubjectRule {
            id: "r1".into(),
            name: "Empty".into(),
            folder: "Empty".into(),
            keywords: vec!["   ".into()],
            extensions: vec![],
            enabled: true,
        });
        assert!(matches!(err, Err(AppError::InvalidRule(_))));

        let short_kw = cfg.add_rule(SubjectRule {
            id: "r2".into(),
            name: "TooShort".into(),
            folder: "TooShort".into(),
            keywords: vec!["a".into()],
            extensions: vec![],
            enabled: true,
        });
        assert!(matches!(short_kw, Err(AppError::InvalidRule(_))));
    }

    #[test]
    fn legacy_config_without_mascot_deserializes_with_defaults() {
        let raw = r#"{
            "watched_dirs": [],
            "destination_root": "C:\\SnapShelf",
            "dry_run": true,
            "paused": false,
            "rules": []
        }"#;
        let cfg: AppConfig = serde_json::from_str(raw).unwrap();
        assert!(cfg.mascot.enabled);
        assert_eq!(cfg.mascot.mode, MascotMode::Patrol);
        assert_eq!(cfg.mascot.peek_edge, PeekEdge::None);
        assert!(cfg.mascot.auto_hide_fullscreen);
        assert!(!cfg.mascot.sound_enabled);
        assert!(!cfg.first_run_completed);
    }

    #[test]
    fn invalid_mascot_mode_string_is_rejected_by_serde() {
        let bad = r#"{
            "enabled": true,
            "mode": "teleport",
            "peek_edge": "none",
            "position": null,
            "auto_hide_fullscreen": true,
            "sound_enabled": false,
            "reduced_motion": false
        }"#;
        assert!(serde_json::from_str::<MascotConfig>(bad).is_err());
    }

    #[test]
    fn migrates_legacy_mascot_schema_once_and_preserves_user_choices_after() {
        let mut cfg = AppConfig::with_defaults(vec![], PathBuf::from("C:\\SnapShelf"));
        cfg.mascot.schema_version = 0;
        cfg.mascot.mode = MascotMode::Stand;
        cfg.mascot.peek_edge = PeekEdge::Right;
        cfg.mascot.position = Some(MascotPosition { x: 1800, y: 800 });

        assert!(migrate_legacy_mascot_config(&mut cfg));
        assert_eq!(cfg.mascot.schema_version, MASCOT_SCHEMA_VERSION);
        assert_eq!(cfg.mascot.mode, MascotMode::Patrol);
        assert_eq!(cfg.mascot.peek_edge, PeekEdge::None);
        assert!(cfg.mascot.position.is_none());

        cfg.mascot.mode = MascotMode::Stand;
        cfg.mascot.peek_edge = PeekEdge::Left;
        assert!(!migrate_legacy_mascot_config(&mut cfg));
        assert_eq!(cfg.mascot.mode, MascotMode::Stand);
        assert_eq!(cfg.mascot.peek_edge, PeekEdge::Left);
    }

    #[test]
    fn watched_dir_validation_rejects_system_dest_missing_and_duplicates() {
        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("SnapShelf");
        let sub_dest = dest.join("School");
        let valid = tmp.path().join("ExtraDownloads");
        fs::create_dir_all(&sub_dest).unwrap();
        fs::create_dir_all(&valid).unwrap();

        let mut cfg = AppConfig::with_defaults(vec![], dest.clone());
        assert!(cfg.add_watched_dir(Path::new(r"C:\Windows")).is_err());
        assert!(cfg.add_watched_dir(&dest).is_err());
        assert!(cfg.add_watched_dir(&sub_dest).is_err());
        assert!(cfg.add_watched_dir(&tmp.path().join("does-not-exist")).is_err());

        let added = cfg.add_watched_dir(&valid).unwrap();
        assert_eq!(cfg.watched_dirs.len(), 1);
        assert!(matches!(cfg.add_watched_dir(&valid), Err(AppError::DuplicateRule(_))));
        assert_eq!(dedup_paths(vec![valid.clone(), added.clone()]).len(), 1);

        cfg.remove_watched_dir(&valid).unwrap();
        assert!(cfg.watched_dirs.is_empty());
        assert!(matches!(cfg.remove_watched_dir(&valid), Err(AppError::FileNotFound(_))));
    }

    #[test]
    fn replace_and_reset_watched_dirs_validate_and_preserve_on_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("Library");
        let downloads = tmp.path().join("Downloads");
        let desktop = tmp.path().join("Desktop");
        let extra = tmp.path().join("Extra");
        fs::create_dir_all(&dest).unwrap();
        fs::create_dir_all(&downloads).unwrap();
        fs::create_dir_all(&desktop).unwrap();
        fs::create_dir_all(&extra).unwrap();

        let mut cfg = AppConfig::with_defaults(vec![downloads.clone(), extra.clone()], dest.clone());

        assert!(cfg.replace_watched_dir(&tmp.path().join("missing"), &desktop).is_err());
        assert!(cfg.replace_watched_dir(&downloads, Path::new(r"C:\Windows")).is_err());
        assert!(cfg.replace_watched_dir(&downloads, &dest).is_err());
        assert!(matches!(
            cfg.replace_watched_dir(&downloads, &extra),
            Err(AppError::DuplicateRule(_))
        ));
        assert_eq!(cfg.watched_dirs.len(), 2);

        let replaced = cfg.replace_watched_dir(&extra, &desktop).unwrap();
        assert_eq!(cfg.watched_dirs[1], replaced);

        assert!(cfg.reset_watched_dirs(vec![]).is_err());
        assert!(cfg.reset_watched_dirs(vec![dest]).is_err());
        assert_eq!(cfg.watched_dirs.len(), 2);

        let reset = cfg.reset_watched_dirs(vec![downloads.clone()]).unwrap();
        assert_eq!(reset.len(), 1);
        assert_eq!(cfg.watched_dirs.len(), 1);
    }

    #[test]
    fn learn_keyword_deduplicates_and_creates_rule_for_new_folder() {
        let tmp = tempdir().unwrap();
        let mut cfg = AppConfig::with_defaults(vec![], tmp.path().join("SnapShelf"));

        assert!(!cfg.learn_keyword_for_folder("School", " ").unwrap());
        assert!(!cfg.learn_keyword_for_folder("School", "a").unwrap());
        assert!(!cfg.learn_keyword_for_folder("School", "LECTURE").unwrap());
        assert!(cfg.learn_keyword_for_folder("School", "handouts-v2").unwrap());
        assert!(!cfg.learn_keyword_for_folder("School", "handouts-v2").unwrap());

        assert!(cfg.learn_keyword_for_folder("CS-204", "cs204").unwrap());
        let created = cfg.rules.iter().find(|r| r.folder == "CS-204").unwrap();
        assert_eq!(created.keywords, vec!["cs204"]);
    }

    #[test]
    fn set_destination_root_rejects_git_repo_watched_overlap_and_system_paths() {
        let tmp = tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let watched_sub = watched.join("Sub");
        let repo = tmp.path().join("MyRepo");
        let new_lib = tmp.path().join("SortedFiles");
        fs::create_dir_all(&watched_sub).unwrap();
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&new_lib).unwrap();

        let mut cfg = AppConfig::with_defaults(vec![watched.clone()], tmp.path().join("SnapShelf"));
        let repo_docs = repo.join("docs");
        fs::create_dir_all(&repo_docs).unwrap();
        assert!(cfg.set_destination_root(Path::new(r"C:\Windows")).is_err());
        assert!(cfg.set_destination_root(&tmp.path().join("missing")).is_err());
        assert!(cfg.set_destination_root(&repo).is_err());
        assert!(cfg.set_destination_root(&repo_docs).is_err());
        assert!(cfg.add_watched_dir(&repo).is_err());
        assert!(cfg.add_watched_dir(&repo_docs).is_err());
        assert!(cfg.replace_watched_dir(&watched, &repo_docs).is_err());
        assert!(cfg.set_destination_root(&watched).is_err());
        assert!(cfg.set_destination_root(&watched_sub).is_err());

        let updated = cfg.set_destination_root(&new_lib).unwrap();
        assert_eq!(updated, crate::mover::clean_path(fs::canonicalize(&new_lib).unwrap()));
        assert!(cfg.not_sure_dir().is_dir());
        assert!(cfg.duplicates_dir().is_dir());
    }

    #[test]
    fn set_destination_root_creates_library_subfolder_for_non_empty_dir() {
        let tmp = tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let docs = tmp.path().join("Documents");
        fs::create_dir_all(&watched).unwrap();
        fs::create_dir_all(&docs).unwrap();
        fs::write(docs.join("existing.txt"), b"keep me").unwrap();

        let mut cfg = AppConfig::with_defaults(vec![watched], tmp.path().join("Initial"));
        let updated = cfg.set_destination_root(&docs).unwrap();
        let expected = crate::mover::clean_path(fs::canonicalize(&docs).unwrap()).join("I-Ligpit Library");
        assert_eq!(updated, expected);
        assert!(docs.join("existing.txt").exists());
        assert!(expected.join(NOT_SURE_DIR).is_dir());
        assert!(expected.join(DUPLICATES_DIR).is_dir());

        let reused = cfg.set_destination_root(&expected).unwrap();
        assert_eq!(reused, expected);
    }

    #[test]
    fn set_destination_root_rejects_non_fixed_drive() {
        let tmp = tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let usb = tmp.path().join("UsbDrive");
        let initial = tmp.path().join("Initial");
        fs::create_dir_all(&watched).unwrap();
        fs::create_dir_all(&usb).unwrap();

        let mut cfg = AppConfig::with_defaults(vec![watched], initial.clone());
        let err = cfg
            .set_destination_root_with_drive_check(&usb, |_| false)
            .unwrap_err();
        assert!(err.to_string().contains("fixed local drive"));
        assert_eq!(cfg.destination_root, initial);
    }

    #[test]
    fn with_defaults_starts_paused_in_preview_mode() {
        let tmp = tempdir().unwrap();
        let cfg = AppConfig::with_defaults(
            vec![tmp.path().join("Downloads")],
            tmp.path().join("Library"),
        );
        assert!(cfg.paused);
        assert!(cfg.dry_run);
    }

    #[test]
    fn read_json_or_default_strips_windows_utf8_bom() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("bom-config.json");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(
            br#"{"watched_dirs":[],"destination_root":"C:\\SnapShelf Library","dry_run":true,"paused":false,"rules":[]}"#,
        );
        fs::write(&file, bytes).unwrap();

        let loaded: AppConfig =
            read_json_or_default(&file, || AppConfig::with_defaults(vec![], PathBuf::from(".")))
                .unwrap();
        assert_eq!(loaded.destination_root, PathBuf::from(r"C:\SnapShelf Library"));
        assert!(loaded.dry_run);
    }

    #[test]
    fn read_json_or_recover_backs_up_corrupt_file_and_returns_defaults() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("config.json");
        fs::write(&file, b"{ not valid json").unwrap();

        let (cfg, warn) = read_json_or_recover(&file, || {
            AppConfig::with_defaults(vec![], tmp.path().join("Library"))
        })
        .unwrap();
        assert!(warn.is_some());
        assert!(!file.exists());
        assert!(cfg.dry_run);
        let backups: Vec<_> = fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("config.json.corrupt-"))
            .collect();
        assert_eq!(backups.len(), 1);
    }

    #[test]
    fn write_json_atomic_retries_lock_errors_and_cleans_up_on_persistent_failure() {
        let tmp = tempdir().unwrap();
        let target = tmp.path().join("state.json");
        let mut attempts = 0usize;
        write_json_atomic_with_rename(&target, &serde_json::json!({ "ok": true }), |src, dst| {
            attempts += 1;
            if attempts < 3 {
                Err(std::io::Error::from_raw_os_error(32))
            } else {
                fs::rename(src, dst)
            }
        })
        .unwrap();
        assert_eq!(attempts, 3);
        assert!(target.is_file());

        let fail_target = tmp.path().join("fail.json");
        let err = write_json_atomic_with_rename(&fail_target, &serde_json::json!({ "ok": false }), |_, _| {
            Err(std::io::Error::from_raw_os_error(32))
        });
        assert!(err.is_err());
        let leftovers: Vec<_> = fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn tutorial_flag_is_saved_and_rolled_back_when_the_save_fails() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("config.json");
        let mut cfg = AppConfig::with_defaults(vec![], tmp.path().join("Library"));
        mark_tutorial_completed(&mut cfg, &file).unwrap();
        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(saved.tutorial_completed);

        let blocker = tmp.path().join("blocker");
        fs::write(&blocker, b"x").unwrap();
        let mut unsaved = AppConfig::with_defaults(vec![], tmp.path().join("Library"));
        assert!(mark_tutorial_completed(&mut unsaved, &blocker.join("config.json")).is_err());
        assert!(!unsaved.tutorial_completed);
    }

    #[test]
    fn config_saved_before_the_tutorial_existed_still_needs_it() {
        let cfg = AppConfig::with_defaults(vec![], PathBuf::from("Library"));
        let mut value = serde_json::to_value(cfg).unwrap();
        value.as_object_mut().unwrap().remove("tutorial_completed");
        let loaded: AppConfig = serde_json::from_value(value).unwrap();
        assert!(!loaded.tutorial_completed);
    }

    #[test]
    fn panel_layout_persists_and_rolls_back_on_error() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("config.json");
        let mut cfg = AppConfig::with_defaults(vec![tmp.path().join("Downloads")], tmp.path().join("Lib"));
        save_panel_layout(&mut cfg, &file, true, true).unwrap();
        let loaded = read_json_or_default(&file, || {
            AppConfig::with_defaults(vec![tmp.path().join("Downloads")], tmp.path().join("Lib"))
        })
        .unwrap();
        assert!(loaded.sidebar_collapsed);
        assert!(loaded.rail_collapsed);

        let blocker = tmp.path().join("blocker");
        fs::write(&blocker, b"x").unwrap();
        assert!(save_panel_layout(&mut cfg, &blocker.join("config.json"), false, false).is_err());
        assert!(cfg.sidebar_collapsed);
        assert!(cfg.rail_collapsed);
    }

    #[test]
    fn set_destination_root_tracks_previous_roots_without_duplicates() {
        let tmp = tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let lib1 = tmp.path().join("Lib1");
        let lib2 = tmp.path().join("Lib2");
        fs::create_dir_all(&watched).unwrap();
        fs::create_dir_all(&lib1).unwrap();
        fs::create_dir_all(&lib2).unwrap();

        let mut cfg = AppConfig::with_defaults(vec![watched], lib1.clone());
        let resolved2 = cfg.set_destination_root_with_drive_check(&lib2, |_| true).unwrap();
        assert_eq!(cfg.destination_root, resolved2);
        assert_eq!(cfg.previous_destination_roots.len(), 1);
        assert_eq!(canonical_root_key(&cfg.previous_destination_roots[0]), canonical_root_key(&lib1));

        let resolved1 = cfg.set_destination_root_with_drive_check(&lib1, |_| true).unwrap();
        assert_eq!(canonical_root_key(&cfg.destination_root), canonical_root_key(&resolved1));
        assert_eq!(cfg.previous_destination_roots.len(), 1);
        assert_eq!(canonical_root_key(&cfg.previous_destination_roots[0]), canonical_root_key(&resolved2));
        assert_eq!(cfg.known_destination_roots().len(), 2);
    }
}
