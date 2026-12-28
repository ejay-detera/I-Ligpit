pub mod classifier;
pub mod config;
pub mod duplicates;
pub mod error;
pub mod extractor;
pub mod history;
pub mod mascot;
pub mod mover;
pub mod watcher;

use classifier::RulePreviewResult;
use config::{
    cleanup_stale_temp_files, dedup_paths, list_files_in_dir, migrate_legacy_mascot_config,
    mark_tutorial_completed, normalized_path_key, now_unix_ms, read_json_or_recover,
    save_panel_layout, write_json_atomic, AppConfig,
    DiskFileItem, MascotMode, MascotPosition, PeekEdge, SubjectRule,
};
use duplicates::{
    sha256_file_bounded, sha256_file_bounded_cancellable, HashIndex, HashOutcome, MAX_HASH_BYTES,
};
use error::{AppError, AppResult};
use history::{ActionStatus, HistoryEntry, HistoryStore};
use mascot::{
    anchor_popover, clamp_to_work_areas, default_corner_position, detect_outer_peek_edge,
    estimate_throw_velocity, floor_y_for, is_programmatic_move_echo, next_rest_ticks,
    pick_next_roam_waypoint, should_undock_from_drag, side_tab_position, step_air_physics,
    step_towards_x, undock_position, window_size_for_edge, PetState, PhysicsBody, WorkRect,
    MASCOT_HEIGHT, MASCOT_WIDTH, PATROL_STEP_PX, POPOVER_HEIGHT, POPOVER_WIDTH,
};
use mover::{filter_dropped_paths, prepare_drop_batch};
use notify::RecommendedWatcher;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, DragDropEvent, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as AutostartExt};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

const GLOBAL_SHORTCUT_LABEL: &str = "Alt+Shift+S";
const MAX_SCAN_BATCH: usize = 50;
const SCAN_BROADCAST_EVERY: usize = 4;
const HEAVY_PACE_MS: u64 = 45;
static NEXT_SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub active: bool,
    pub kind: String,
    pub current: usize,
    pub total: usize,
    pub remaining: usize,
    pub batch_number: usize,
    pub paused: bool,
    pub auto_continue: bool,
    pub current_file: Option<String>,
    pub source_label: Option<String>,
    pub moved: usize,
    pub needs_review: usize,
    pub duplicate: usize,
    pub dry_run: usize,
    pub cancelled: bool,
    pub done: bool,
}

fn filter_unseen_not_sure(files: Vec<PathBuf>, seen: &HashSet<String>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|p| !seen.contains(&normalized_path_key(p)))
        .collect()
}

#[cfg(windows)]
fn set_below_normal_thread_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[cfg(not(windows))]
fn set_below_normal_thread_priority() {}

fn reconcile_disk_entries(
    history: &[HistoryEntry],
    not_sure_files: &[DiskFileItem],
    dup_files: &[DiskFileItem],
) -> (Vec<HistoryEntry>, usize) {
    let not_sure_disk_keys: HashSet<String> = not_sure_files
        .iter()
        .map(|item| normalized_path_key(&item.path))
        .collect();
    let dup_disk_keys: HashSet<String> = dup_files
        .iter()
        .map(|item| normalized_path_key(&item.path))
        .collect();

    let mut tracked_review: HashSet<String> = HashSet::new();
    let mut tracked_dups: HashSet<String> = HashSet::new();
    let mut pending_review = 0usize;
    let mut combined: Vec<HistoryEntry> = Vec::with_capacity(history.len() + not_sure_files.len() + dup_files.len());

    for entry in history {
        if !entry.undone {
            let key = normalized_path_key(&entry.destination_path);
            match entry.status {
                ActionStatus::NeedsReview => {
                    if !not_sure_disk_keys.contains(&key) {
                        continue;
                    }
                    pending_review += 1;
                    tracked_review.insert(key);
                }
                ActionStatus::Duplicate => {
                    if !dup_disk_keys.contains(&key) {
                        continue;
                    }
                    tracked_dups.insert(key);
                }
                _ => {}
            }
        }
        combined.push(entry.clone());
    }

    for item in not_sure_files {
        let key = normalized_path_key(&item.path);
        if tracked_review.insert(key) {
            pending_review += 1;
            combined.push(HistoryEntry {
                id: format!("disk-review-{}", item.file_name),
                timestamp_ms: item.modified_ms,
                file_name: item.file_name.clone(),
                source_path: item.path.clone(),
                destination_path: item.path.clone(),
                sha256: String::new(),
                status: ActionStatus::NeedsReview,
                reason: "found in Not sure folder".to_string(),
                rule_id: None,
                duplicate_of: None,
                undone: false,
                user_dropped: false,
                from_disk: true,
                returned_to: None,
                suggested_folders: Vec::new(),
            undone_at_ms: None,
            });
        }
    }

    for item in dup_files {
        let key = normalized_path_key(&item.path);
        if tracked_dups.insert(key) {
            combined.push(HistoryEntry {
                id: format!("disk-dup-{}", item.file_name),
                timestamp_ms: item.modified_ms,
                file_name: item.file_name.clone(),
                source_path: item.path.clone(),
                destination_path: item.path.clone(),
                sha256: String::new(),
                status: ActionStatus::Duplicate,
                reason: "found in _Duplicates folder".to_string(),
                rule_id: None,
                duplicate_of: None,
                undone: false,
                user_dropped: false,
                from_disk: true,
                returned_to: None,
                suggested_folders: Vec::new(),
            undone_at_ms: None,
            });
        }
    }

    combined.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
    (combined, pending_review)
}

fn default_global_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyS)
}

#[derive(Debug, Clone, Serialize)]
pub struct AppSnapshot {
    pub snapshot_seq: u64,
    pub config: AppConfig,
    pub subject_folders: Vec<String>,
    pub history: Vec<HistoryEntry>,
    pub pending_review_count: usize,
    pub shortcut_label: String,
    pub shortcut_status: Option<String>,
    pub autostart_enabled: bool,
    pub default_download_dir: Option<String>,
    pub startup_warning: Option<String>,
    pub missing_watched_dirs: Vec<String>,
    pub lost_undone_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchAssignItem {
    pub entry_id: String,
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchAssignResult {
    pub snapshot: AppSnapshot,
    pub moved: usize,
    pub moved_ids: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchUndoResult {
    pub snapshot: AppSnapshot,
    pub undone: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MascotUiState {
    pub enabled: bool,
    pub mode: MascotMode,
    pub peek_edge: PeekEdge,
    pub peek_expanded: bool,
    pub hidden_for_fullscreen: bool,
    pub hidden_for_main_window: bool,
    pub sound_enabled: bool,
    pub reduced_motion: bool,
    pub paused: bool,
    pub dry_run: bool,
    pub pending_review_count: usize,
    pub patrol_dir: i32,
    pub is_walking: bool,
    pub pet_state: PetState,
}

#[derive(Debug, Clone, Serialize)]
struct MascotGaze {
    x: f32,
    y: f32,
}

struct TrayControls {
    pause_item: CheckMenuItem<Wry>,
    dry_run_item: CheckMenuItem<Wry>,
    mascot_item: CheckMenuItem<Wry>,
}

struct MascotRuntime {
    pos_x: i32,
    pos_y: i32,
    patrol_dir: i32,
    is_walking: bool,
    pet_state: PetState,
    physics: PhysicsBody,
    drag_samples: Vec<(u64, i32, i32)>,
    landing_until_ms: u64,
    roam_target_x: Option<i32>,
    roam_rest_ticks: u16,
    roam_seed: u64,
    hovering: bool,
    popover_open: bool,
    hidden_for_fullscreen: bool,
    main_window_open: bool,
    expected_pos: Option<(i32, i32)>,
    ignore_move_until_ms: u64,
    dragging: bool,
    last_user_move_ms: u64,
    last_physics_ms: u64,
}

impl Default for MascotRuntime {
    fn default() -> Self {
        Self {
            pos_x: 0,
            pos_y: 0,
            patrol_dir: -1,
            is_walking: false,
            pet_state: PetState::Idle,
            physics: PhysicsBody {
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
            },
            drag_samples: Vec::new(),
            landing_until_ms: 0,
            roam_target_x: None,
            roam_rest_ticks: 24,
            roam_seed: 0x9e37_79b9_7f4a_7c15,
            hovering: false,
            popover_open: false,
            hidden_for_fullscreen: false,
            main_window_open: false,
            expected_pos: None,
            ignore_move_until_ms: 0,
            dragging: false,
            last_user_move_ms: 0,
            last_physics_ms: 0,
        }
    }
}

struct CoreState {
    config_path: PathBuf,
    hash_index_path: PathBuf,
    history_path: PathBuf,
    config: AppConfig,
    hash_index: HashIndex,
    history: HistoryStore,
    _watcher: Option<RecommendedWatcher>,
    watcher_tx: mpsc::Sender<PathBuf>,
    missing_watched_dirs: Vec<PathBuf>,
    tray: Option<TrayControls>,
    shortcut_status: Option<String>,
    mascot_rt: MascotRuntime,
    drop_in_flight: Arc<AtomicBool>,
    scan_in_flight: Arc<AtomicBool>,
    scan_cancel: Arc<AtomicBool>,
    scan_paused: Arc<AtomicBool>,
    scan_auto_continue: Arc<AtomicBool>,
    in_flight_paths: watcher::InFlightSet,
    dry_run_seen: HashSet<String>,
    not_sure_seen: HashSet<String>,
    cached_pending_review: usize,
    startup_warning: Option<String>,
}

pub struct ManagedState(Mutex<CoreState>);

impl CoreState {
    fn snapshot(&mut self, app: &AppHandle) -> AppResult<AppSnapshot> {
        let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
        let not_sure_files = list_files_in_dir(&self.config.not_sure_dir());
        let dup_files = list_files_in_dir(&self.config.duplicates_dir());
        let mut search_dirs: Vec<PathBuf> = app.path().download_dir().ok().into_iter().collect();
        search_dirs.extend(self.config.watched_dirs.iter().cloned());
        search_dirs.push(self.config.not_sure_dir());
        let lost_undone_ids = self.history.locate_undone(&search_dirs).into_iter().collect();
        let (reconciled, pending_review_count) =
            reconcile_disk_entries(&self.history.entries, &not_sure_files, &dup_files);
        self.cached_pending_review = pending_review_count;
        let default_download_dir = app
            .path()
            .download_dir()
            .ok()
            .map(|p| mover::clean_path(p).to_string_lossy().into_owned());
        let missing_watched_dirs: Vec<String> = self
            .config
            .watched_dirs
            .iter()
            .filter(|dir| {
                !dir.is_dir()
                    || self
                        .missing_watched_dirs
                        .iter()
                        .any(|m| normalized_path_key(m) == normalized_path_key(dir))
            })
            .map(|p| mover::clean_path(p.clone()).to_string_lossy().into_owned())
            .collect();
        Ok(AppSnapshot {
            snapshot_seq: NEXT_SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed),
            config: self.config.clone(),
            subject_folders: self.config.list_subject_folders()?,
            history: reconciled,
            pending_review_count,
            shortcut_label: GLOBAL_SHORTCUT_LABEL.to_string(),
            shortcut_status: self.shortcut_status.clone(),
            autostart_enabled,
            default_download_dir,
            startup_warning: self.startup_warning.clone(),
            missing_watched_dirs,
            lost_undone_ids,
        })
    }

    fn reload_watcher(&mut self) -> Option<AppError> {
        self._watcher = None;
        match watcher::start_watcher(&self.config.watched_dirs, self.watcher_tx.clone()) {
            Ok((w, missing)) => {
                self._watcher = Some(w);
                self.missing_watched_dirs = missing;
                None
            }
            Err(err) => {
                self.missing_watched_dirs = self
                    .config
                    .watched_dirs
                    .iter()
                    .filter(|d| !d.is_dir())
                    .cloned()
                    .collect();
                Some(err)
            }
        }
    }

    fn mascot_ui_state(&self) -> MascotUiState {
        MascotUiState {
            enabled: self.config.mascot.enabled,
            mode: self.config.mascot.mode,
            peek_edge: self.config.mascot.peek_edge,
            peek_expanded: self.mascot_rt.hovering || self.mascot_rt.popover_open,
            hidden_for_fullscreen: self.mascot_rt.hidden_for_fullscreen,
            hidden_for_main_window: self.mascot_rt.main_window_open,
            sound_enabled: self.config.mascot.sound_enabled,
            reduced_motion: self.config.mascot.reduced_motion,
            paused: self.config.paused,
            dry_run: self.config.dry_run,
            pending_review_count: self.cached_pending_review,
            patrol_dir: self.mascot_rt.patrol_dir,
            is_walking: self.mascot_rt.is_walking,
            pet_state: self.mascot_rt.pet_state,
        }
    }

    fn persist_config(&self) -> AppResult<()> {
        write_json_atomic(&self.config_path, &self.config)
    }

    fn persist_runtime(&self) -> AppResult<()> {
        self.hash_index.save(&self.hash_index_path)?;
        self.history.save(&self.history_path)
    }

    fn sync_tray(&self) {
        if let Some(tray) = &self.tray {
            let _ = tray.pause_item.set_checked(self.config.paused);
            let _ = tray.dry_run_item.set_checked(self.config.dry_run);
            let _ = tray.mascot_item.set_checked(self.config.mascot.enabled);
        }
    }
}

fn lock_state<'a>(
    state: &'a State<'_, ManagedState>,
) -> AppResult<std::sync::MutexGuard<'a, CoreState>> {
    state
        .0
        .lock()
        .map_err(|_| AppError::StateLock("Internal state lock poisoned".to_string()))
}

fn logical_work_areas(app: &AppHandle) -> Vec<WorkRect> {
    let Ok(monitors) = app.available_monitors() else {
        return Vec::new();
    };
    monitors
        .into_iter()
        .map(|m| {
            let scale = m.scale_factor().max(0.5);
            let wa = m.work_area();
            WorkRect {
                x: (wa.position.x as f64 / scale).round() as i32,
                y: (wa.position.y as f64 / scale).round() as i32,
                width: (wa.size.width as f64 / scale).round() as i32,
                height: (wa.size.height as f64 / scale).round() as i32,
            }
        })
        .collect()
}

fn broadcast_state(app: &AppHandle, snap: &AppSnapshot, mascot_ui: &MascotUiState) {
    let _ = app.emit("iligpit://state-changed", snap);
    let _ = app.emit("iligpit://mascot-state", mascot_ui);
}

fn apply_mascot_position(app: &AppHandle, x: i32, y: i32) {
    if let Some(window) = app.get_webview_window("mascot") {
        {
            let managed = app.state::<ManagedState>();
            if let Ok(mut guard) = managed.0.lock() {
                if guard.mascot_rt.dragging {
                    return;
                }
                guard.mascot_rt.expected_pos = Some((x, y));
                guard.mascot_rt.ignore_move_until_ms = now_unix_ms() + 180;
                guard.mascot_rt.pos_x = x;
                guard.mascot_rt.pos_y = y;
            }
        }
        let _ = window.set_position(LogicalPosition::new(x as f64, y as f64));
    }
}

fn apply_mascot_geometry(app: &AppHandle, x: i32, y: i32, width: i32, height: i32) {
    if let Some(window) = app.get_webview_window("mascot") {
        let managed = app.state::<ManagedState>();
        if let Ok(mut guard) = managed.0.lock() {
            guard.mascot_rt.expected_pos = Some((x, y));
            guard.mascot_rt.ignore_move_until_ms = now_unix_ms() + 260;
            guard.mascot_rt.pos_x = x;
            guard.mascot_rt.pos_y = y;
        }
        let _ = window.set_size(LogicalSize::new(width as f64, height as f64));
        let _ = window.set_position(LogicalPosition::new(x as f64, y as f64));
    }
}

fn should_show_mascot(
    enabled: bool,
    hidden_for_fullscreen: bool,
    main_window_open: bool,
) -> bool {
    enabled && !hidden_for_fullscreen && !main_window_open
}

fn sync_mascot_visibility_and_pos(app: &AppHandle) {
    let areas = logical_work_areas(app);
    let (should_show, target_x, target_y, target_w, target_h, ui_state) = {
        let managed = app.state::<ManagedState>();
        let Ok(mut guard) = managed.0.lock() else {
            return;
        };
        if guard.config.mascot.peek_edge == PeekEdge::Top {
            guard.config.mascot.peek_edge = PeekEdge::None;
        }
        let edge = guard.config.mascot.peek_edge;
        let (tw, th) = window_size_for_edge(edge);
        let show = should_show_mascot(
            guard.config.mascot.enabled,
            guard.mascot_rt.hidden_for_fullscreen,
            guard.mascot_rt.main_window_open,
        );
        let base = guard.config.mascot.position.map(|p| (p.x, p.y));
        let (idx, (cx, cy)) = if let Some((bx, by)) = base {
            clamp_to_work_areas(bx, by, tw, th, &areas)
        } else if let Some(&first) = areas.first() {
            (0, default_corner_position(first, tw, th))
        } else {
            (0, (40, 40))
        };
        let (tx, ty) = if let Some(&rect) = areas.get(idx) {
            match edge {
                PeekEdge::Left | PeekEdge::Right => side_tab_position(rect, edge, cy),
                PeekEdge::None | PeekEdge::Top => (cx, cy),
            }
        } else {
            (cx, cy)
        };
        guard.mascot_rt.pos_x = tx;
        guard.mascot_rt.pos_y = ty;
        if edge != PeekEdge::None {
            guard.mascot_rt.is_walking = false;
            guard.mascot_rt.roam_target_x = None;
        }
        (show, tx, ty, tw, th, guard.mascot_ui_state())
    };

    if let Some(window) = app.get_webview_window("mascot") {
        if should_show {
            apply_mascot_geometry(app, target_x, target_y, target_w, target_h);
            let _ = window.show();
        } else {
            let _ = window.hide();
        }
    }
    let _ = app.emit("iligpit://mascot-state", &ui_state);
}

fn hide_popover_window(app: &AppHandle) {
    if let Some(pop) = app.get_webview_window("popover") {
        let _ = pop.hide();
    }
    let managed = app.state::<ManagedState>();
    if let Ok(mut guard) = managed.0.lock() {
        guard.mascot_rt.popover_open = false;
    }
    sync_mascot_visibility_and_pos(app);
}

fn set_main_window_open(app: &AppHandle, open: bool) {
    let changed = {
        let managed = app.state::<ManagedState>();
        let Ok(mut guard) = managed.0.lock() else {
            return;
        };
        let changed = guard.mascot_rt.main_window_open != open;
        guard.mascot_rt.main_window_open = open;
        if open {
            guard.mascot_rt.popover_open = false;
            guard.mascot_rt.dragging = false;
            guard.mascot_rt.drag_samples.clear();
            guard.mascot_rt.is_walking = false;
            guard.mascot_rt.roam_target_x = None;
            if matches!(
                guard.mascot_rt.pet_state,
                PetState::Falling | PetState::Landing | PetState::Walking
            ) {
                guard.mascot_rt.pet_state = PetState::Idle;
            }
        }
        changed
    };
    if changed {
        if open && let Some(pop) = app.get_webview_window("popover") {
            let _ = pop.hide();
        }
        sync_mascot_visibility_and_pos(app);
    }
}

fn show_main_window(app: &AppHandle, view: Option<&str>) {
    set_main_window_open(app, true);
    hide_popover_window(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if let Some(target_view) = view {
        let _ = app.emit("iligpit://navigate-view", target_view);
    }
}

fn toggle_popover_internal(app: &AppHandle) {
    let main_open = {
        let managed = app.state::<ManagedState>();
        managed
            .0
            .lock()
            .map(|g| g.mascot_rt.main_window_open)
            .unwrap_or(false)
    };
    if main_open {
        show_main_window(app, None);
        return;
    }

    let areas = logical_work_areas(app);
    let Some(pop) = app.get_webview_window("popover") else {
        show_main_window(app, None);
        return;
    };

    let (was_open, mascot_x, mascot_y, edge, idx) = {
        let managed = app.state::<ManagedState>();
        let Ok(mut guard) = managed.0.lock() else {
            return;
        };
        if guard.mascot_rt.popover_open {
            guard.mascot_rt.popover_open = false;
            (true, 0, 0, PeekEdge::None, 0)
        } else {
            guard.mascot_rt.popover_open = true;
            guard.mascot_rt.is_walking = false;
            let edge = guard.config.mascot.peek_edge;
            let (mw, mh) = window_size_for_edge(edge);
            let (i, (cx, cy)) = clamp_to_work_areas(
                guard.mascot_rt.pos_x,
                guard.mascot_rt.pos_y,
                mw,
                mh,
                &areas,
            );
            (false, cx, cy, edge, i)
        }
    };

    if was_open {
        let _ = pop.hide();
        sync_mascot_visibility_and_pos(app);
        return;
    }

    sync_mascot_visibility_and_pos(app);
    let (mw, mh) = window_size_for_edge(edge);
    let (px, py) = if let Some(&wa) = areas.get(idx) {
        anchor_popover(
            WorkRect {
                x: mascot_x,
                y: mascot_y,
                width: mw,
                height: mh,
            },
            POPOVER_WIDTH,
            POPOVER_HEIGHT,
            wa,
            edge,
        )
    } else {
        (40, 40)
    };
    let _ = pop.set_position(LogicalPosition::new(px as f64, py as f64));
    let _ = pop.show();
    let _ = pop.set_focus();
}

fn folder_display_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn resolve_scan_target_dirs(
    watched_dirs: &[PathBuf],
    target_dir: Option<&str>,
) -> AppResult<(Vec<PathBuf>, String)> {
    let Some(raw) = target_dir.map(str::trim).filter(|s| !s.is_empty()) else {
        let label = if watched_dirs.len() == 1 {
            folder_display_name(&watched_dirs[0])
        } else {
            "All watched folders".to_string()
        };
        return Ok((watched_dirs.to_vec(), label));
    };
    let target_path = PathBuf::from(raw);
    let target_canon = std::fs::canonicalize(&target_path)
        .map(mover::clean_path)
        .unwrap_or_else(|_| mover::clean_path(target_path.clone()));
    let matched = watched_dirs.iter().find(|existing| {
        let ex_canon = std::fs::canonicalize(existing)
            .map(mover::clean_path)
            .unwrap_or_else(|_| mover::clean_path(existing.to_path_buf()));
        ex_canon == target_canon || existing.as_path() == target_path.as_path()
    });
    match matched {
        Some(dir) => Ok((vec![dir.clone()], folder_display_name(dir))),
        None => Err(AppError::path_escape(&target_path)),
    }
}

fn dir_is_still_watched(file: &std::path::Path, current_watched_dirs: &[PathBuf]) -> bool {
    let Some(parent) = file.parent() else {
        return false;
    };
    let parent_key = normalized_path_key(parent);
    current_watched_dirs
        .iter()
        .any(|dir| normalized_path_key(dir) == parent_key)
}

fn start_background_scan(
    app: &AppHandle,
    kind: &str,
    auto_continue: bool,
    continue_pass: bool,
    target_dir: Option<String>,
) -> AppResult<ScanProgress> {
    let kind_owned = kind.to_string();
    let (scan_in_flight, scan_cancel, scan_paused, scan_auto_continue, in_flight_paths, resolved_dirs, source_label) = {
        let managed = app.state::<ManagedState>();
        let mut guard = managed
            .0
            .lock()
            .map_err(|_| AppError::StateLock("Internal state lock poisoned".to_string()))?;
        if guard.config.paused {
            return Err(AppError::StateLock(
                "Sorting is paused. Resume sorting before scanning.".to_string(),
            ));
        }
        if !continue_pass {
            guard.dry_run_seen.clear();
        }
        let (dirs, label) = if kind_owned == "not_sure" {
            if !continue_pass {
                guard.not_sure_seen.clear();
            }
            (Vec::new(), "Not sure".to_string())
        } else {
            resolve_scan_target_dirs(&guard.config.watched_dirs, target_dir.as_deref())?
        };
        (
            guard.scan_in_flight.clone(),
            guard.scan_cancel.clone(),
            guard.scan_paused.clone(),
            guard.scan_auto_continue.clone(),
            guard.in_flight_paths.clone(),
            dirs,
            label,
        )
    };

    if scan_in_flight.swap(true, Ordering::SeqCst) {
        return Err(AppError::StateLock(
            "A scan is already running. Wait or stop it first.".to_string(),
        ));
    }
    scan_cancel.store(false, Ordering::SeqCst);
    scan_paused.store(false, Ordering::SeqCst);
    scan_auto_continue.store(auto_continue, Ordering::SeqCst);

    let initial = ScanProgress {
        active: true,
        kind: kind_owned.clone(),
        current: 0,
        total: 0,
        remaining: 0,
        batch_number: 1,
        paused: false,
        auto_continue,
        current_file: None,
        source_label: Some(source_label),
        moved: 0,
        needs_review: 0,
        duplicate: 0,
        dry_run: 0,
        cancelled: false,
        done: false,
    };

    let app_handle = app.clone();
    let _ = app_handle.emit("iligpit://scan-progress", &initial);
    let _ = app_handle.emit("iligpit://mascot-scanning", true);

    let mut progress = initial.clone();
    thread::spawn(move || {
        set_below_normal_thread_priority();

        let mut batch_number = 0usize;
        let mut watched_pass_seen: HashSet<String> = HashSet::new();

        loop {
            batch_number += 1;
            progress.batch_number = batch_number;

            let (not_sure_dir, dry_run, dry_seen, not_sure_seen, current_watched_dirs) = {
                let managed = app_handle.state::<ManagedState>();
                let Ok(guard) = managed.0.lock() else {
                    scan_in_flight.store(false, Ordering::SeqCst);
                    let _ = app_handle.emit("iligpit://mascot-scanning", false);
                    return;
                };
                (
                    guard.config.not_sure_dir(),
                    guard.config.dry_run,
                    guard.dry_run_seen.clone(),
                    guard.not_sure_seen.clone(),
                    guard.config.watched_dirs.clone(),
                )
            };

            let mut all_files: Vec<PathBuf> = Vec::new();
            if kind_owned == "not_sure" {
                for item in list_files_in_dir(&not_sure_dir) {
                    all_files.push(item.path);
                }
                if !not_sure_seen.is_empty() {
                    let unseen = filter_unseen_not_sure(all_files, &not_sure_seen);
                    all_files = unseen;
                }
            } else {
                for dir in &resolved_dirs {
                    let dir_key = normalized_path_key(dir);
                    if !current_watched_dirs
                        .iter()
                        .any(|w| normalized_path_key(w) == dir_key)
                    {
                        continue;
                    }
                    match watcher::list_candidate_files(dir) {
                        Ok(files) => all_files.extend(files),
                        Err(err) => {
                            let _ = app_handle.emit("iligpit://error", err);
                        }
                    }
                }
                if !watched_pass_seen.is_empty() {
                    all_files = filter_unseen_not_sure(all_files, &watched_pass_seen);
                }
            }

            if dry_run && !dry_seen.is_empty() {
                let unseen = filter_unseen_not_sure(all_files.clone(), &dry_seen);
                if !unseen.is_empty() {
                    all_files = unseen;
                } else if batch_number == 1 {
                    let managed = app_handle.state::<ManagedState>();
                    if let Ok(mut guard) = managed.0.lock() {
                        guard.dry_run_seen.clear();
                    }
                } else {
                    all_files.clear();
                }
            }

            let total_candidates = all_files.len();
            let batch: Vec<PathBuf> = all_files.into_iter().take(MAX_SCAN_BATCH).collect();
            let batch_total = batch.len();
            let remaining_after_batch = total_candidates.saturating_sub(batch_total);

            progress.current = 0;
            progress.total = batch_total;
            progress.remaining = remaining_after_batch;
            progress.current_file = None;
            progress.paused = scan_paused.load(Ordering::SeqCst);
            progress.auto_continue = scan_auto_continue.load(Ordering::SeqCst);
            let _ = app_handle.emit("iligpit://scan-progress", &progress);

            if batch_total == 0 {
                if kind_owned == "not_sure" {
                    let managed = app_handle.state::<ManagedState>();
                    if let Ok(mut guard) = managed.0.lock() {
                        guard.not_sure_seen.clear();
                    }
                }
                break;
            }

            let mut dirty = false;
            let mut since_checkpoint = 0usize;

            for (idx, file) in batch.into_iter().enumerate() {
                if scan_paused.load(Ordering::SeqCst) {
                    progress.paused = true;
                    progress.auto_continue = scan_auto_continue.load(Ordering::SeqCst);
                    let _ = app_handle.emit("iligpit://scan-progress", &progress);
                    while scan_paused.load(Ordering::SeqCst) {
                        if scan_cancel.load(Ordering::SeqCst) {
                            break;
                        }
                        let still_auto = scan_auto_continue.load(Ordering::SeqCst);
                        if still_auto != progress.auto_continue {
                            progress.auto_continue = still_auto;
                            let _ = app_handle.emit("iligpit://scan-progress", &progress);
                        }
                        thread::sleep(Duration::from_millis(120));
                    }
                    progress.paused = false;
                    let _ = app_handle.emit("iligpit://scan-progress", &progress);
                }

                if scan_cancel.load(Ordering::SeqCst) {
                    progress.cancelled = true;
                    progress.remaining = remaining_after_batch + batch_total.saturating_sub(idx);
                    break;
                }

                let file_label = file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let file_key = normalized_path_key(&file);
                progress.current = idx;
                progress.current_file = Some(file_label);
                progress.auto_continue = scan_auto_continue.load(Ordering::SeqCst);
                let _ = app_handle.emit("iligpit://scan-progress", &progress);

                let Some(_in_flight_guard) = in_flight_paths.try_acquire(&file) else {
                    progress.current = idx + 1;
                    continue;
                };

                let (rules, live_watched_dirs) = {
                    let managed = app_handle.state::<ManagedState>();
                    let Ok(guard) = managed.0.lock() else {
                        scan_in_flight.store(false, Ordering::SeqCst);
                        let _ = app_handle.emit("iligpit://mascot-scanning", false);
                        return;
                    };
                    (guard.config.rules.clone(), guard.config.watched_dirs.clone())
                };

                if kind_owned != "not_sure" && !dir_is_still_watched(&file, &live_watched_dirs) {
                    progress.current = idx + 1;
                    continue;
                }

                if !file.is_file() || watcher::should_ignore_file(&file) {
                    if kind_owned == "not_sure" {
                        let managed = app_handle.state::<ManagedState>();
                        if let Ok(mut guard) = managed.0.lock() {
                            guard.not_sure_seen.insert(file_key);
                        }
                    } else {
                        watched_pass_seen.insert(file_key);
                    }
                    progress.current = idx + 1;
                    continue;
                }

                let hash_opt = match sha256_file_bounded_cancellable(&file, MAX_HASH_BYTES, &scan_cancel) {
                    Ok(HashOutcome::Ready(h)) => h,
                    Ok(HashOutcome::Cancelled) => {
                        progress.cancelled = true;
                        progress.remaining = remaining_after_batch + batch_total.saturating_sub(idx);
                        break;
                    }
                    Err(err) => {
                        let _ = app_handle.emit("iligpit://error", err);
                        if kind_owned == "not_sure" {
                            let managed = app_handle.state::<ManagedState>();
                            if let Ok(mut guard) = managed.0.lock() {
                                guard.not_sure_seen.insert(file_key);
                            }
                        } else {
                            watched_pass_seen.insert(file_key);
                        }
                        progress.current = idx + 1;
                        continue;
                    }
                };

                let modified_ms = if kind_owned == "not_sure" {
                    None
                } else {
                    file_modified_ms(&file)
                };

                if kind_owned != "not_sure" {
                    let mut pre_stop_paused = false;
                    let mut pre_skip = false;
                    let mut pre_checkpoint = None;
                    {
                        let managed = app_handle.state::<ManagedState>();
                        if let Ok(mut guard) = managed.0.lock() {
                            if guard.config.paused {
                                pre_stop_paused = true;
                            } else {
                                let record_manual = !guard.config.dry_run;
                                let CoreState {
                                    hash_index,
                                    history,
                                    ..
                                } = &mut *guard;
                                let check = check_or_record_restored_file(
                                    history,
                                    hash_index,
                                    &file,
                                    hash_opt.as_deref(),
                                    modified_ms,
                                    record_manual,
                                );
                                if check != RestoredCheck::Process {
                                    pre_skip = true;
                                    watched_pass_seen.insert(file_key.clone());
                                    if check == RestoredCheck::SkipRecorded {
                                        dirty = true;
                                        since_checkpoint += 1;
                                        if let Err(err) = guard.persist_runtime() {
                                            let _ = app_handle.emit("iligpit://error", err);
                                        } else {
                                            dirty = false;
                                        }
                                        if since_checkpoint >= SCAN_BROADCAST_EVERY {
                                            since_checkpoint = 0;
                                            if let Ok(snap) = guard.snapshot(&app_handle) {
                                                pre_checkpoint =
                                                    Some((snap, guard.mascot_ui_state()));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if pre_stop_paused {
                        progress.cancelled = true;
                        progress.remaining = remaining_after_batch + batch_total.saturating_sub(idx);
                        break;
                    }
                    if let Some((snap, mui)) = pre_checkpoint {
                        broadcast_state(&app_handle, &snap, &mui);
                    }
                    if pre_skip {
                        progress.current = idx + 1;
                        let _ = app_handle.emit("iligpit://scan-progress", &progress);
                        continue;
                    }
                }

                let needs_content = classifier::needs_content_extraction(&file, &rules);
                let is_known_dup = if let Some(ref h) = hash_opt {
                    let managed = app_handle.state::<ManagedState>();
                    managed
                        .0
                        .lock()
                        .ok()
                        .and_then(|mut g| g.hash_index.find_existing_original(h, &file))
                        .is_some()
                } else {
                    false
                };

                let will_extract = needs_content && !is_known_dup;
                let did_heavy =
                    will_extract && (extractor::is_pdf(&file) || extractor::is_ocr_image(&file));
                let extraction = if will_extract {
                    extractor::extract_text_with_note(&file)
                } else {
                    extractor::ExtractionResult::default()
                };

                let mut checkpoint_out = None;
                let mut emitted_entry = None;
                let mut stop_paused = false;

                {
                    let managed = app_handle.state::<ManagedState>();
                    if let Ok(mut guard) = managed.0.lock() {
                        if guard.config.paused {
                            stop_paused = true;
                        } else {
                            let CoreState {
                                config,
                                hash_index,
                                history,
                                ..
                            } = &mut *guard;
                            let step_res = if kind_owned == "not_sure" {
                                mover::rescan_single_not_sure_file_with(
                                    &file,
                                    config,
                                    hash_index,
                                    history,
                                    Some(hash_opt),
                                    || extraction,
                                )
                            } else {
                                let check = check_or_record_restored_file(
                                    history,
                                    hash_index,
                                    &file,
                                    hash_opt.as_deref(),
                                    modified_ms,
                                    !config.dry_run,
                                );
                                match check {
                                    RestoredCheck::Skip => Ok(None),
                                    RestoredCheck::SkipRecorded => {
                                        dirty = true;
                                        since_checkpoint += 1;
                                        if let Err(err) = guard.persist_runtime() {
                                            let _ = app_handle.emit("iligpit://error", err);
                                        } else {
                                            dirty = false;
                                        }
                                        if since_checkpoint >= SCAN_BROADCAST_EVERY {
                                            since_checkpoint = 0;
                                            if let Ok(snap) = guard.snapshot(&app_handle) {
                                                checkpoint_out =
                                                    Some((snap, guard.mascot_ui_state()));
                                            }
                                        }
                                        watched_pass_seen.insert(file_key.clone());
                                        Ok(None)
                                    }
                                    RestoredCheck::Process => mover::process_watched_prepared_with(
                                        &file,
                                        config,
                                        hash_index,
                                        history,
                                        hash_opt,
                                        || extraction,
                                    ),
                                }
                            };

                            if kind_owned == "not_sure" {
                                guard.not_sure_seen.insert(file_key);
                            } else {
                                watched_pass_seen.insert(file_key);
                            }

                            if guard.config.dry_run {
                                guard.dry_run_seen.insert(normalized_path_key(&file));
                            }

                            match step_res {
                                Ok(Some(entry)) => {
                                    match entry.status {
                                        ActionStatus::Moved => progress.moved += 1,
                                        ActionStatus::NeedsReview => progress.needs_review += 1,
                                        ActionStatus::Duplicate => progress.duplicate += 1,
                                        ActionStatus::DryRun => progress.dry_run += 1,
                                        ActionStatus::Undone => {}
                                    }
                                    dirty = true;
                                    since_checkpoint += 1;
                                    emitted_entry = Some(entry);
                                    if let Err(err) = guard.persist_runtime() {
                                        let _ = app_handle.emit("iligpit://error", err);
                                    } else {
                                        dirty = false;
                                    }
                                    if since_checkpoint >= SCAN_BROADCAST_EVERY {
                                        since_checkpoint = 0;
                                        if let Ok(snap) = guard.snapshot(&app_handle) {
                                            checkpoint_out =
                                                Some((snap, guard.mascot_ui_state()));
                                        }
                                    }
                                }
                                Ok(None) => {}
                                Err(err) => {
                                    let _ = app_handle.emit("iligpit://error", err);
                                }
                            }
                        }
                    }
                }

                if stop_paused {
                    progress.cancelled = true;
                    progress.remaining = remaining_after_batch + batch_total.saturating_sub(idx);
                    break;
                }

                if let Some(entry) = emitted_entry {
                    let _ = app_handle.emit("iligpit://activity", &entry);
                    if entry.status == ActionStatus::NeedsReview {
                        let _ = app_handle.emit("iligpit://needs-review", &entry);
                    }
                }
                if let Some((snap, mui)) = checkpoint_out {
                    broadcast_state(&app_handle, &snap, &mui);
                }

                progress.current = idx + 1;
                let _ = app_handle.emit("iligpit://scan-progress", &progress);

                if did_heavy && idx + 1 < batch_total && !scan_cancel.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(HEAVY_PACE_MS));
                }
            }

            let final_out = {
                let managed = app_handle.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    if remaining_after_batch == 0 && !progress.cancelled {
                        guard.dry_run_seen.clear();
                        if kind_owned == "not_sure" {
                            guard.not_sure_seen.clear();
                        }
                    }
                    if dirty
                        && let Err(err) = guard.persist_runtime()
                    {
                        let _ = app_handle.emit("iligpit://error", err);
                    }
                    guard
                        .snapshot(&app_handle)
                        .ok()
                        .map(|s| (s, guard.mascot_ui_state()))
                })
            };

            if let Some((snap, mui)) = final_out {
                broadcast_state(&app_handle, &snap, &mui);
            }

            if progress.cancelled || remaining_after_batch == 0 {
                break;
            }
            if !scan_auto_continue.load(Ordering::SeqCst) {
                break;
            }

            for _ in 0..3 {
                if scan_cancel.load(Ordering::SeqCst) {
                    progress.cancelled = true;
                    break;
                }
                if scan_paused.load(Ordering::SeqCst) {
                    progress.paused = true;
                    progress.auto_continue = scan_auto_continue.load(Ordering::SeqCst);
                    let _ = app_handle.emit("iligpit://scan-progress", &progress);
                    while scan_paused.load(Ordering::SeqCst) && !scan_cancel.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(120));
                    }
                    progress.paused = false;
                }
                thread::sleep(Duration::from_millis(80));
            }
            if progress.cancelled {
                break;
            }
        }

        progress.active = false;
        progress.paused = false;
        progress.done = true;
        progress.auto_continue = scan_auto_continue.load(Ordering::SeqCst);
        progress.current_file = None;
        let _ = app_handle.emit("iligpit://scan-progress", &progress);
        let _ = app_handle.emit("iligpit://mascot-scanning", false);
        scan_paused.store(false, Ordering::SeqCst);
        scan_in_flight.store(false, Ordering::SeqCst);
    });

    Ok(initial)
}

fn run_drop_batch(app: AppHandle, raw_paths: Vec<PathBuf>) {
    let (in_flight, in_flight_paths) = {
        let managed = app.state::<ManagedState>();
        let Ok(guard) = managed.0.lock() else {
            return;
        };
        (guard.drop_in_flight.clone(), guard.in_flight_paths.clone())
    };

    if in_flight.swap(true, Ordering::SeqCst) {
        let _ = app.emit(
            "iligpit://error",
            AppError::StateLock("Iggy is still sorting the previous drop. Try again in a moment.".to_string()),
        );
        return;
    }

    thread::spawn(move || {
        let _ = app.emit("iligpit://mascot-scanning", true);

        let (accepted, mut summary, rules_snapshot) = {
            let managed = app.state::<ManagedState>();
            let Ok(guard) = managed.0.lock() else {
                in_flight.store(false, Ordering::SeqCst);
                let _ = app.emit("iligpit://mascot-scanning", false);
                return;
            };
            let (acc, sum) = filter_dropped_paths(&raw_paths, &guard.config);
            (acc, sum, guard.config.rules.clone())
        };

        let mut claim_guards = Vec::new();
        let mut claimed_paths = Vec::new();
        for path in accepted {
            if let Some(guard) = in_flight_paths.try_acquire(&path) {
                claim_guards.push(guard);
                claimed_paths.push(path);
            }
        }

        let prepared =
            prepare_drop_batch(&claimed_paths, &rules_snapshot, extractor::extract_text_with_note);

        let mut new_entries = Vec::new();
        let mut persist_err = None;
        let mut snap_out = None;
        let mut mascot_ui_out = None;

        {
            let managed = app.state::<ManagedState>();
            if let Ok(mut guard) = managed.0.lock() {
                for item in prepared {
                    if let Some(err_msg) = item.error {
                        summary.errors.push(err_msg);
                        continue;
                    }
                    let extraction = extractor::ExtractionResult {
                        text: item.extracted_text,
                        note: item.extraction_note,
                    };
                    let CoreState {
                        config,
                        hash_index,
                        history,
                        ..
                    } = &mut *guard;
                    match mover::process_dropped_prepared_with(
                        &item.src,
                        config,
                        hash_index,
                        history,
                        item.sha256,
                        || extraction,
                    ) {
                        Ok(Some(entry)) => {
                            summary.processed += 1;
                            match entry.status {
                                ActionStatus::Moved => summary.moved += 1,
                                ActionStatus::NeedsReview => summary.needs_review += 1,
                                ActionStatus::Duplicate => summary.duplicate += 1,
                                ActionStatus::DryRun => summary.dry_run += 1,
                                ActionStatus::Undone => {}
                            }
                            new_entries.push(entry);
                        }
                        Ok(None) => summary.skipped_invalid += 1,
                        Err(err) => summary.errors.push(err.to_string()),
                    }
                }
                if !new_entries.is_empty()
                    && let Err(err) = guard.persist_runtime()
                {
                    persist_err = Some(err);
                }
                snap_out = guard.snapshot(&app).ok();
                mascot_ui_out = Some(guard.mascot_ui_state());
            }
        }

        if let Some(err) = persist_err {
            let _ = app.emit("iligpit://error", err);
        }
        if let Some(entry) = new_entries.last() {
            let _ = app.emit("iligpit://activity", entry);
            if new_entries.iter().any(|e| e.status == ActionStatus::NeedsReview) {
                let _ = app.emit("iligpit://needs-review", entry);
            }
        }
        if let (Some(snap), Some(mui)) = (snap_out, mascot_ui_out) {
            broadcast_state(&app, &snap, &mui);
        }
        drop(claim_guards);
        let _ = app.emit("iligpit://drop-batch-result", &summary);
        let _ = app.emit("iligpit://mascot-scanning", false);
        in_flight.store(false, Ordering::SeqCst);
    });
}

fn build_mascot_context_menu(app: &AppHandle, state: &CoreState) -> tauri::Result<Menu<Wry>> {
    let open_item = MenuItem::with_id(app, "m_open", "Open I-Ligpit", true, None::<&str>)?;
    let undock_item = MenuItem::with_id(
        app,
        "m_undock",
        "Bring Iggy out",
        state.config.mascot.peek_edge != PeekEdge::None,
        None::<&str>,
    )?;
    let scan_item = MenuItem::with_id(app, "m_scan", "Scan now", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let patrol_item = CheckMenuItem::with_id(
        app,
        "m_patrol",
        "Auto-walk",
        true,
        state.config.mascot.mode == MascotMode::Patrol,
        None::<&str>,
    )?;
    let pause_item = CheckMenuItem::with_id(
        app,
        "m_pause",
        "Pause sorting",
        true,
        state.config.paused,
        None::<&str>,
    )?;
    let dry_run_item = CheckMenuItem::with_id(
        app,
        "m_dry_run",
        "Dry-run preview",
        true,
        state.config.dry_run,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let hide_item = MenuItem::with_id(app, "m_hide", "Hide Iggy", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &undock_item,
            &scan_item,
            &sep1,
            &patrol_item,
            &pause_item,
            &dry_run_item,
            &sep2,
            &hide_item,
        ],
    )
}

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        "open" | "m_open" => show_main_window(app, None),
        "scan" | "m_scan" => {
            if let Err(err) = start_background_scan(app, "watched", false, false, None) {
                let _ = app.emit("iligpit://error", err);
            }
        }
        "pause" | "m_pause" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.paused = !guard.config.paused;
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("iligpit://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot(app).ok().map(|s| (s, guard.mascot_ui_state()))
                })
            };
            if let Some((snap, mui)) = result {
                broadcast_state(app, &snap, &mui);
            }
        }
        "dry_run" | "m_dry_run" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.dry_run = !guard.config.dry_run;
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("iligpit://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot(app).ok().map(|s| (s, guard.mascot_ui_state()))
                })
            };
            if let Some((snap, mui)) = result {
                broadcast_state(app, &snap, &mui);
            }
        }
        "mascot_toggle" | "m_hide" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.mascot.enabled = if id == "m_hide" {
                        false
                    } else {
                        !guard.config.mascot.enabled
                    };
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("iligpit://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot(app).ok().map(|s| (s, guard.mascot_ui_state()))
                })
            };
            hide_popover_window(app);
            sync_mascot_visibility_and_pos(app);
            if let Some((snap, mui)) = result {
                broadcast_state(app, &snap, &mui);
            }
        }
        "m_undock" => {
            undock_mascot_internal(app);
        }
        "m_patrol" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.mascot.mode = if guard.config.mascot.mode == MascotMode::Patrol {
                        guard.mascot_rt.is_walking = false;
                        guard.mascot_rt.roam_target_x = None;
                        MascotMode::Stand
                    } else {
                        guard.mascot_rt.roam_rest_ticks = 12;
                        MascotMode::Patrol
                    };
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("iligpit://error", err);
                    }
                    guard.snapshot(app).ok().map(|s| (s, guard.mascot_ui_state()))
                })
            };
            sync_mascot_visibility_and_pos(app);
            if let Some((snap, mui)) = result {
                broadcast_state(app, &snap, &mui);
            }
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

#[tauri::command]
fn get_state(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    lock_state(&state)?.snapshot(&app)
}

#[tauri::command]
fn get_mascot_state(state: State<'_, ManagedState>) -> AppResult<MascotUiState> {
    Ok(lock_state(&state)?.mascot_ui_state())
}

#[tauri::command]
fn set_dry_run(
    enabled: bool,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.dry_run = enabled;
        guard.dry_run_seen.clear();
        guard.persist_config()?;
        guard.sync_tray();
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_paused(
    paused: bool,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.paused = paused;
        guard.persist_config()?;
        guard.sync_tray();
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_mascot_settings(
    enabled: Option<bool>,
    mode: Option<MascotMode>,
    auto_hide_fullscreen: Option<bool>,
    sound_enabled: Option<bool>,
    reduced_motion: Option<bool>,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        if let Some(v) = enabled {
            guard.config.mascot.enabled = v;
        }
        if let Some(m) = mode {
            guard.config.mascot.mode = m;
            if m == MascotMode::Stand {
                guard.mascot_rt.is_walking = false;
                guard.mascot_rt.roam_target_x = None;
            } else {
                guard.mascot_rt.roam_rest_ticks = 12;
            }
        }
        if let Some(v) = auto_hide_fullscreen {
            guard.config.mascot.auto_hide_fullscreen = v;
        }
        if let Some(v) = sound_enabled {
            guard.config.mascot.sound_enabled = v;
        }
        if let Some(v) = reduced_motion {
            guard.config.mascot.reduced_motion = v;
        }
        guard.persist_config()?;
        guard.sync_tray();
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    if !mui.enabled {
        hide_popover_window(&app);
    }
    sync_mascot_visibility_and_pos(&app);
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

fn undock_mascot_internal(app: &AppHandle) {
    let areas = logical_work_areas(app);
    let result = {
        let managed = app.state::<ManagedState>();
        managed.0.lock().ok().and_then(|mut guard| {
            let prev_edge = guard.config.mascot.peek_edge;
            let (tw, th) = window_size_for_edge(prev_edge);
            let (idx, (_, cy)) = clamp_to_work_areas(
                guard.mascot_rt.pos_x,
                guard.mascot_rt.pos_y,
                tw,
                th,
                &areas,
            );
            let (ux, uy) = areas
                .get(idx)
                .map(|&wa| undock_position(wa, prev_edge, cy))
                .unwrap_or((40, 40));
            let floor_y = areas
                .get(idx)
                .map(|&wa| floor_y_for(wa, MASCOT_HEIGHT))
                .unwrap_or(uy);
            guard.config.mascot.peek_edge = PeekEdge::None;
            guard.config.mascot.position = Some(MascotPosition { x: ux, y: uy });
            guard.mascot_rt.roam_target_x = None;
            guard.mascot_rt.roam_rest_ticks = 40;
            if uy < floor_y - 4 {
                guard.mascot_rt.pet_state = PetState::Falling;
                guard.mascot_rt.physics = PhysicsBody {
                    x: ux as f64,
                    y: uy as f64,
                    vx: if prev_edge == PeekEdge::Left { 140.0 } else { -140.0 },
                    vy: 0.0,
                };
                guard.mascot_rt.last_physics_ms = now_unix_ms();
            } else {
                guard.mascot_rt.pet_state = PetState::Idle;
            }
            if let Err(err) = guard.persist_config() {
                let _ = app.emit("iligpit://error", err);
            }
            guard.snapshot(app).ok().map(|s| (s, guard.mascot_ui_state()))
        })
    };
    hide_popover_window(app);
    sync_mascot_visibility_and_pos(app);
    if let Some((snap, mui)) = result {
        broadcast_state(app, &snap, &mui);
    }
}

#[tauri::command]
fn undock_mascot(app: AppHandle) -> AppResult<()> {
    undock_mascot_internal(&app);
    Ok(())
}

fn should_release_drag(mouse_down: bool, idle_ms: u64) -> bool {
    !mouse_down || idle_ms >= 15_000
}

fn begin_drag_state(rt: &mut MascotRuntime, now_ms: u64) {
    rt.dragging = true;
    rt.expected_pos = None;
    rt.ignore_move_until_ms = 0;
    rt.is_walking = false;
    rt.roam_target_x = None;
    rt.pet_state = PetState::Dragged;
    rt.last_user_move_ms = now_ms;
    rt.drag_samples.clear();
}

#[tauri::command]
fn start_mascot_drag(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<bool> {
    if !mascot::is_left_mouse_down() {
        return Ok(false);
    }
    let Some(window) = app.get_webview_window("mascot") else {
        return Err(AppError::Io("Mascot window is unavailable".to_string()));
    };
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        mascot::clear_stuck_drag_flag(hwnd);
    }
    let mui = {
        let mut guard = lock_state(&state)?;
        begin_drag_state(&mut guard.mascot_rt, now_unix_ms());
        guard.mascot_ui_state()
    };
    let _ = app.emit("iligpit://mascot-state", &mui);
    if let Err(err) = window.start_dragging() {
        let rollback_ui = {
            let mut guard = lock_state(&state)?;
            guard.mascot_rt.dragging = false;
            guard.mascot_rt.pet_state = PetState::Idle;
            guard.mascot_rt.drag_samples.clear();
            guard.mascot_ui_state()
        };
        let _ = app.emit("iligpit://mascot-state", &rollback_ui);
        return Err(AppError::Io(format!("Unable to drag Iggy: {err}")));
    }
    Ok(true)
}

#[tauri::command]
fn set_mascot_hover(hovering: bool, app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let mui = {
        let mut guard = lock_state(&state)?;
        guard.mascot_rt.hovering = hovering;
        if hovering && guard.mascot_rt.is_walking {
            guard.mascot_rt.is_walking = false;
            Some(guard.mascot_ui_state())
        } else {
            None
        }
    };
    if let Some(ui) = mui {
        let _ = app.emit("iligpit://mascot-state", &ui);
    }
    Ok(())
}

#[tauri::command]
fn toggle_popover(app: AppHandle) -> AppResult<()> {
    toggle_popover_internal(&app);
    Ok(())
}

#[tauri::command]
fn hide_popover(app: AppHandle) -> AppResult<()> {
    hide_popover_window(&app);
    Ok(())
}

#[tauri::command]
fn open_main_window(view: Option<String>, app: AppHandle) -> AppResult<()> {
    show_main_window(&app, view.as_deref());
    Ok(())
}

const MAX_ERROR_LOG_BYTES: u64 = 256 * 1024;

fn append_error_log(data_dir: &Path, category: &str, message: &str) {
    use std::io::Write;

    let _ = std::fs::create_dir_all(data_dir);
    let log_path = data_dir.join("error.log");
    if let Ok(meta) = std::fs::metadata(&log_path)
        && meta.len() >= MAX_ERROR_LOG_BYTES
    {
        let backup = data_dir.join("error.log.old");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(&log_path, &backup);
    }
    let clean: String = message
        .chars()
        .take(500)
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
    {
        let _ = writeln!(file, "[{}] [{}] {}", config::now_unix_ms(), category, clean);
    }
}

fn install_panic_logger(data_dir: PathBuf) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic payload omitted".to_string()
        };
        append_error_log(&data_dir, "panic", &format!("{loc} {msg}"));
        prev(info);
    }));
}

#[tauri::command]
fn open_data_folder(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<()> {
    require_main_window(&window)?;
    let dir = {
        let guard = lock_state(&state)?;
        guard
            .config_path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| AppError::FileNotFound("Data folder not found".to_string()))?
    };
    let _ = std::fs::create_dir_all(&dir);
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| AppError::Io(format!("Unable to open data folder: {e}")))
}

#[tauri::command]
fn open_destination_root(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let root = {
        let guard = lock_state(&state)?;
        guard.config.ensure_system_dirs()?;
        guard.config.destination_root.clone()
    };
    app.opener()
        .open_path(root.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| AppError::Io(format!("Unable to open I-Ligpit folder: {e}")))
}

#[tauri::command]
fn open_mascot_menu(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let menu = {
        let guard = lock_state(&state)?;
        build_mascot_context_menu(&app, &guard)
            .map_err(|e| AppError::Io(format!("Build Iggy menu: {e}")))?
    };
    if let Some(window) = app.get_webview_window("mascot") {
        let _ = window.popup_menu(&menu);
    }
    Ok(())
}

fn require_main_label(label: &str) -> AppResult<()> {
    if label != "main" {
        return Err(AppError::PathEscape(format!(
            "Window '{label}' is not permitted to perform this action"
        )));
    }
    Ok(())
}

fn require_main_window(window: &tauri::WebviewWindow) -> AppResult<()> {
    require_main_label(window.label())
}

#[tauri::command]
fn add_rule(
    rule: SubjectRule,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let added = guard.config.add_rule(rule)?;
        guard.config.create_subject_folder(&added.folder)?;
        guard.not_sure_seen.clear();
        guard.dry_run_seen.clear();
        guard.persist_config()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn update_rule(
    rule: SubjectRule,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let updated = guard.config.update_rule(rule)?;
        guard.config.create_subject_folder(&updated.folder)?;
        guard.not_sure_seen.clear();
        guard.dry_run_seen.clear();
        guard.persist_config()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn delete_rule(
    rule_id: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.delete_rule(&rule_id)?;
        guard.not_sure_seen.clear();
        guard.dry_run_seen.clear();
        guard.persist_config()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn create_subject_folder(
    name: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.create_subject_folder(&name)?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn inspect_subject_folder(
    name: String,
    window: tauri::WebviewWindow,
    state: State<'_, ManagedState>,
) -> AppResult<mover::SubjectFolderInfo> {
    require_main_window(&window)?;
    let guard = lock_state(&state)?;
    mover::inspect_subject_folder(&name, &guard.config)
}

#[tauri::command]
fn delete_subject_folder(
    name: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        mover::delete_subject_folder(&name, config, hash_index, history)?;
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreCommandResult {
    pub snapshot: AppSnapshot,
    pub moved: usize,
    pub errors: Vec<String>,
    pub removed_folder: bool,
}

#[tauri::command]
fn restore_and_delete_subject_folder(
    name: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<RestoreCommandResult> {
    require_main_window(&window)?;
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| AppError::FileNotFound(format!("Downloads folder not found: {e}")))?;
    if !downloads.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Downloads folder not found at {}",
            downloads.display()
        )));
    }
    let (summary, snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        let summary = mover::restore_and_delete_subject_folder(
            &name,
            &downloads,
            config,
            hash_index,
            history,
        )?;
        if summary.moved > 0 {
            guard.config.paused = true;
            guard.persist_config()?;
            guard.persist_runtime()?;
            guard.sync_tray();
        }
        (summary, guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(RestoreCommandResult {
        snapshot: snap,
        moved: summary.moved,
        errors: summary.errors,
        removed_folder: summary.removed_folder,
    })
}

#[tauri::command]
fn inspect_reverse_all(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<mover::ReverseAllInfo> {
    require_main_window(&window)?;
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| AppError::FileNotFound(format!("Downloads folder not found: {e}")))?;
    let guard = lock_state(&state)?;
    mover::inspect_reverse_all(&downloads, &guard.config, &guard.history)
}

#[tauri::command]
fn reverse_all_moves_to_downloads(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<RestoreCommandResult> {
    require_main_window(&window)?;
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| AppError::FileNotFound(format!("Downloads folder not found: {e}")))?;
    if !downloads.is_dir() {
        return Err(AppError::FileNotFound(format!(
            "Downloads folder not found at {}",
            downloads.display()
        )));
    }
    let (summary, snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        let summary =
            mover::reverse_all_moves_to_downloads(&downloads, config, hash_index, history)?;
        if summary.moved > 0 {
            guard.config.paused = true;
            guard.persist_config()?;
            guard.persist_runtime()?;
            guard.sync_tray();
        }
        (summary, guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(RestoreCommandResult {
        snapshot: snap,
        moved: summary.moved,
        errors: summary.errors,
        removed_folder: summary.removed_folder,
    })
}

#[tauri::command]
fn clear_dry_run_history(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard
            .history
            .entries
            .retain(|e| e.status != ActionStatus::DryRun);
        guard.dry_run_seen.clear();
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn clear_activity_history(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.history.entries.clear();
        guard.dry_run_seen.clear();
        guard.not_sure_seen.clear();
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn reset_hash_index(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.hash_index = HashIndex::default();
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn undo_move(
    entry_id: String,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        mover::undo_entry(&entry_id, config, hash_index, history)?;
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn assign_not_sure_file(
    entry_id: String,
    folder_name: String,
    file_name: Option<String>,
    learn_keyword: Option<String>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        if let Some(stripped) = entry_id.strip_prefix("disk-review-") {
            let target_name = file_name.as_deref().unwrap_or(stripped);
            mover::assign_disk_not_sure_file(target_name, &folder_name, config, hash_index, history)?;
        } else {
            mover::assign_not_sure_file(&entry_id, &folder_name, config, hash_index, history)?;
        }
        guard.persist_runtime()?;
        if let Some(kw) = learn_keyword.as_deref()
            && guard.config.learn_keyword_for_folder(&folder_name, kw)?
        {
            guard.persist_config()?;
        }
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

fn apply_assign_not_sure_batch(
    items: &[BatchAssignItem],
    folder_name: &str,
    learn_keyword: Option<&str>,
    config: &mut AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<(usize, Vec<String>, Vec<String>, bool)> {
    if items.is_empty() {
        return Err(AppError::HistoryEntryNotFound(
            "Select at least one file to move.".to_string(),
        ));
    }
    let clean_folder = config::validate_folder_name(folder_name).map_err(|_| {
        if folder_name.trim().is_empty() {
            AppError::InvalidFolderName(
                "Pick an existing folder or enter a new folder name.".to_string(),
            )
        } else {
            AppError::InvalidFolderName(format!(
                "Invalid folder name '{folder_name}'. Avoid \\ / : * ? \" < > | or trailing dots."
            ))
        }
    })?;
    if clean_folder.eq_ignore_ascii_case(config::NOT_SURE_DIR)
        || clean_folder.eq_ignore_ascii_case(config::DUPLICATES_DIR)
    {
        return Err(AppError::InvalidFolderName(format!(
            "Choose a subject folder instead of '{clean_folder}'."
        )));
    }
    let mut moved_ids = Vec::new();
    let mut errors = Vec::new();
    for item in items {
        let res = if let Some(stripped) = item.entry_id.strip_prefix("disk-review-") {
            let target_name = item.file_name.as_deref().unwrap_or(stripped);
            mover::assign_disk_not_sure_file(
                target_name,
                &clean_folder,
                config,
                hash_index,
                history,
            )
        } else {
            mover::assign_not_sure_file(&item.entry_id, &clean_folder, config, hash_index, history)
        };
        match res {
            Ok(entry) => moved_ids.push(entry.id),
            Err(err) => errors.push(err.to_string()),
        }
    }
    let moved = moved_ids.len();
    let mut config_changed = false;
    if moved > 0
        && let Some(kw) = learn_keyword.map(str::trim).filter(|s| !s.is_empty())
    {
        config_changed = config.learn_keyword_for_folder(&clean_folder, kw)?;
    }
    Ok((moved, moved_ids, errors, config_changed))
}

fn apply_undo_moves_batch(
    entry_ids: &[String],
    config: &mut AppConfig,
    hash_index: &mut HashIndex,
    history: &mut HistoryStore,
) -> AppResult<(usize, Vec<String>)> {
    if entry_ids.is_empty() {
        return Err(AppError::HistoryEntryNotFound(
            "Select at least one file to undo.".to_string(),
        ));
    }
    let mut seen = HashSet::new();
    let mut undone = 0usize;
    let mut errors = Vec::new();
    for id in entry_ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let label = history
            .entries
            .iter()
            .find(|e| e.id == *id)
            .map(|e| e.file_name.clone())
            .unwrap_or_else(|| id.clone());
        match mover::undo_entry(id, config, hash_index, history) {
            Ok(_) => undone += 1,
            Err(err) => errors.push(format!("{label}: {err}")),
        }
    }
    Ok((undone, errors))
}

#[tauri::command]
fn undo_moves_batch(
    entry_ids: Vec<String>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<BatchUndoResult> {
    require_main_window(&window)?;
    let (undone, errors, snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        let (undone, errors) = apply_undo_moves_batch(&entry_ids, config, hash_index, history)?;
        if undone > 0 {
            guard.persist_runtime()?;
        }
        (undone, errors, guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    if undone > 0 {
        broadcast_state(&app, &snap, &mui);
    }
    Ok(BatchUndoResult {
        snapshot: snap,
        undone,
        errors,
    })
}

#[tauri::command]
fn assign_not_sure_batch(
    items: Vec<BatchAssignItem>,
    folder_name: String,
    learn_keyword: Option<String>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<BatchAssignResult> {
    require_main_window(&window)?;
    let (moved, moved_ids, errors, snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        let (moved, moved_ids, errors, config_changed) = apply_assign_not_sure_batch(
            &items,
            &folder_name,
            learn_keyword.as_deref(),
            config,
            hash_index,
            history,
        )?;
        if moved > 0 {
            guard.persist_runtime()?;
        }
        if config_changed {
            guard.persist_config()?;
        }
        (moved, moved_ids, errors, guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    if moved > 0 {
        broadcast_state(&app, &snap, &mui);
    }
    Ok(BatchAssignResult {
        snapshot: snap,
        moved,
        moved_ids,
        errors,
    })
}

#[tauri::command]
fn assign_duplicate_file(
    entry_id: Option<String>,
    file_name: String,
    folder_name: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        mover::assign_duplicate_file(
            entry_id.as_deref(),
            &file_name,
            &folder_name,
            config,
            hash_index,
            history,
        )?;
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn delete_duplicate_file(
    entry_id: Option<String>,
    file_name: String,
    force: Option<bool>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let CoreState {
            config,
            hash_index,
            history,
            ..
        } = &mut *guard;
        mover::delete_duplicate_file(
            entry_id.as_deref(),
            &file_name,
            force.unwrap_or(false),
            config,
            hash_index,
            history,
        )?;
        guard.persist_runtime()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_destination_root(
    path: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.set_destination_root(std::path::Path::new(&path))?;
        guard.persist_config()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn add_watched_dir(
    path: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui, watch_err) = {
        let mut guard = lock_state(&state)?;
        guard.config.add_watched_dir(std::path::Path::new(&path))?;
        guard.persist_config()?;
        let err = guard.reload_watcher();
        (guard.snapshot(&app)?, guard.mascot_ui_state(), err)
    };
    if let Some(err) = watch_err {
        let _ = app.emit("iligpit://error", err);
    }
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn replace_watched_dir(
    old_path: String,
    new_path: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui, watch_err) = {
        let mut guard = lock_state(&state)?;
        guard
            .config
            .replace_watched_dir(std::path::Path::new(&old_path), std::path::Path::new(&new_path))?;
        guard.persist_config()?;
        let err = guard.reload_watcher();
        (guard.snapshot(&app)?, guard.mascot_ui_state(), err)
    };
    if let Some(err) = watch_err {
        let _ = app.emit("iligpit://error", err);
    }
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn reset_watched_dirs_to_default(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let defaults = app
        .path()
        .download_dir()
        .map(|dl| vec![dl])
        .unwrap_or_default();
    let (snap, mui, watch_err) = {
        let mut guard = lock_state(&state)?;
        guard.config.reset_watched_dirs(defaults)?;
        guard.persist_config()?;
        let err = guard.reload_watcher();
        (guard.snapshot(&app)?, guard.mascot_ui_state(), err)
    };
    if let Some(err) = watch_err {
        let _ = app.emit("iligpit://error", err);
    }
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn remove_watched_dir(
    path: String,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui, watch_err) = {
        let mut guard = lock_state(&state)?;
        guard.config.remove_watched_dir(std::path::Path::new(&path))?;
        guard.persist_config()?;
        let err = guard.reload_watcher();
        (guard.snapshot(&app)?, guard.mascot_ui_state(), err)
    };
    if let Some(err) = watch_err {
        let _ = app.emit("iligpit://error", err);
    }
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn preview_rule_match(
    sample_filename: String,
    state: State<'_, ManagedState>,
) -> AppResult<RulePreviewResult> {
    let guard = lock_state(&state)?;
    Ok(classifier::preview_rule_match(&sample_filename, &guard.config.rules))
}

#[tauri::command]
fn suggest_keyword(file_name: String) -> Option<String> {
    classifier::suggest_keyword_from_filename(&file_name)
}

#[tauri::command]
fn complete_tutorial(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let config_path = guard.config_path.clone();
        mark_tutorial_completed(&mut guard.config, &config_path)?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_panel_layout(
    sidebar_collapsed: bool,
    rail_collapsed: bool,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let config_path = guard.config_path.clone();
        save_panel_layout(&mut guard.config, &config_path, sidebar_collapsed, rail_collapsed)?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_shortcut_enabled(
    enabled: bool,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let shortcut = default_global_shortcut();
    let status = if enabled {
        match app.global_shortcut().register(shortcut) {
            Ok(()) => None,
            Err(err) => Some(format!(
                "Could not register {GLOBAL_SHORTCUT_LABEL} (may be used by another app): {err}"
            )),
        }
    } else {
        let _ = app.global_shortcut().unregister(shortcut);
        None
    };

    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.shortcut_enabled = enabled;
        guard.shortcut_status = status;
        guard.persist_config()?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_autostart(
    enabled: bool,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    require_main_window(&window)?;
    let res = if enabled {
        app.autolaunch().enable()
    } else {
        app.autolaunch().disable()
    };
    res.map_err(|e| AppError::Io(format!("Unable to update Windows startup setting: {e}")))?;

    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        (guard.snapshot(&app)?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn scan_now(
    auto_continue: Option<bool>,
    continue_pass: Option<bool>,
    target_dir: Option<String>,
    app: AppHandle,
) -> AppResult<ScanProgress> {
    start_background_scan(
        &app,
        "watched",
        auto_continue.unwrap_or(false),
        continue_pass.unwrap_or(false),
        target_dir,
    )
}

#[tauri::command]
fn rescan_not_sure(
    auto_continue: Option<bool>,
    continue_pass: Option<bool>,
    app: AppHandle,
) -> AppResult<ScanProgress> {
    start_background_scan(
        &app,
        "not_sure",
        auto_continue.unwrap_or(false),
        continue_pass.unwrap_or(false),
        None,
    )
}

#[tauri::command]
fn set_scan_paused(paused: bool, state: State<'_, ManagedState>) -> AppResult<()> {
    let guard = lock_state(&state)?;
    guard.scan_paused.store(paused, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
fn set_scan_auto_continue(enabled: bool, state: State<'_, ManagedState>) -> AppResult<()> {
    let guard = lock_state(&state)?;
    guard.scan_auto_continue.store(enabled, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
fn cancel_scan(state: State<'_, ManagedState>) -> AppResult<()> {
    let guard = lock_state(&state)?;
    guard.scan_cancel.store(true, Ordering::SeqCst);
    guard.scan_paused.store(false, Ordering::SeqCst);
    Ok(())
}

fn discover_screenshots_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Ok(pic) = app.path().picture_dir() {
        let shots = pic.join("Screenshots");
        if shots.is_dir() {
            found.push(shots);
        }
    }
    for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(od) = std::env::var_os(env_key) {
            let shots = PathBuf::from(od).join("Pictures").join("Screenshots");
            if shots.is_dir() {
                found.push(shots);
            }
        }
    }
    dedup_paths(found)
}

fn default_paths(app: &AppHandle) -> (Vec<PathBuf>, PathBuf, PathBuf) {
    let mut watched = Vec::new();
    if let Ok(dl) = app.path().download_dir() {
        watched.push(dl);
    }
    watched.extend(discover_screenshots_dirs(app));
    let watched = dedup_paths(watched);
    let docs = app.path().document_dir().unwrap_or_else(|_| PathBuf::from("."));
    let dest = docs.join("I-Ligpit Library");
    let data_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| dest.join(".iligpit"));
    (watched, dest, data_dir)
}

fn migrate_legacy_snapshelf_data(data_dir: &std::path::Path) -> bool {
    if data_dir.join("config.json").exists() {
        return false;
    }
    let Some(parent) = data_dir.parent() else {
        return false;
    };
    let legacy_dir = parent.join("com.snapshelf.app");
    if !legacy_dir.is_dir() || !legacy_dir.join("config.json").exists() {
        return false;
    }
    if std::fs::create_dir_all(data_dir).is_err() {
        return false;
    }
    let mut copied = false;
    for file in ["config.json", "history.json", "hashes.json"] {
        let src = legacy_dir.join(file);
        let dst = data_dir.join(file);
        if src.is_file() && !dst.exists() && std::fs::copy(&src, &dst).is_ok() {
            copied = true;
        }
    }
    copied
}

fn build_tray(
    app: &AppHandle,
    paused: bool,
    dry_run: bool,
    mascot_enabled: bool,
) -> tauri::Result<TrayControls> {
    let open_item = MenuItem::with_id(app, "open", "Open I-Ligpit", true, None::<&str>)?;
    let scan_item = MenuItem::with_id(app, "scan", "Scan now", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let mascot_item =
        CheckMenuItem::with_id(app, "mascot_toggle", "Show Iggy", true, mascot_enabled, None::<&str>)?;
    let pause_item = CheckMenuItem::with_id(app, "pause", "Pause sorting", true, paused, None::<&str>)?;
    let dry_run_item =
        CheckMenuItem::with_id(app, "dry_run", "Dry-run preview", true, dry_run, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit I-Ligpit", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &scan_item,
            &sep1,
            &mascot_item,
            &pause_item,
            &dry_run_item,
            &sep2,
            &quit_item,
        ],
    )?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("I-Ligpit — On-device file sorter")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle(), None);
            }
        })
        .on_menu_event(|app, event| handle_menu_event(app, event.id.as_ref()));

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let _ = builder.build(app)?;
    Ok(TrayControls {
        pause_item,
        dry_run_item,
        mascot_item,
    })
}

const LOCKED_RETRY_BACKOFF_SECS: [u64; 3] = [2, 10, 30];
const MAX_RETRY_QUEUE_LEN: usize = 128;

struct RetryQueue {
    items: Vec<(String, PathBuf, usize, std::time::Instant)>,
}

impl RetryQueue {
    fn new() -> Self {
        Self { items: Vec::new() }
    }

    fn schedule(&mut self, path: PathBuf, attempt: usize, now: std::time::Instant) -> bool {
        let Some(&delay_secs) = LOCKED_RETRY_BACKOFF_SECS.get(attempt) else {
            return false;
        };
        let next_attempt = attempt + 1;
        let key = normalized_path_key(&path);
        if let Some(existing) = self.items.iter_mut().find(|(k, _, _, _)| k == &key) {
            existing.2 = existing.2.max(next_attempt);
            existing.3 = now + Duration::from_secs(delay_secs);
            return true;
        }
        if self.items.len() >= MAX_RETRY_QUEUE_LEN {
            self.items.remove(0);
        }
        self.items
            .push((key, path, next_attempt, now + Duration::from_secs(delay_secs)));
        true
    }

    fn next_wait(&self, now: std::time::Instant) -> Option<Duration> {
        self.items
            .iter()
            .map(|(_, _, _, due)| due.saturating_duration_since(now))
            .min()
    }

    fn pop_due(&mut self, now: std::time::Instant) -> Option<(PathBuf, usize)> {
        let pos = self.items.iter().position(|(_, _, _, due)| *due <= now)?;
        let (_, path, attempt, _) = self.items.remove(pos);
        Some((path, attempt))
    }
}

fn file_modified_ms(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestoredCheck {
    Process,
    Skip,
    SkipRecorded,
}

fn file_name_eq_ignore_case(a: &Path, b: &Path) -> bool {
    match (a.file_name(), b.file_name()) {
        (Some(an), Some(bn)) => {
            an.to_string_lossy().to_lowercase() == bn.to_string_lossy().to_lowercase()
        }
        _ => false,
    }
}

fn entry_matches_file_name(entry: &HistoryEntry, path: &Path) -> bool {
    file_name_eq_ignore_case(Path::new(&entry.file_name), path)
        || file_name_eq_ignore_case(&entry.destination_path, path)
}

fn check_or_record_restored_file(
    history: &mut HistoryStore,
    hash_index: &mut HashIndex,
    path: &Path,
    file_hash: Option<&str>,
    modified_ms: Option<u64>,
    record_manual_restore: bool,
) -> RestoredCheck {
    let target_key = normalized_path_key(path);
    let already_undone = history.entries.iter().any(|entry| {
        if !entry.undone || entry.reason.ends_with("moved to Recycle Bin") {
            return false;
        }
        let path_matches = normalized_path_key(&entry.source_path) == target_key
            || entry
                .returned_to
                .as_ref()
                .is_some_and(|p| normalized_path_key(p) == target_key);
        if !path_matches {
            return false;
        }
        match (entry.sha256.is_empty(), file_hash) {
            (false, Some(hash)) => entry.sha256 == hash,
            (true, None) => modified_ms.is_some_and(|mtime| mtime <= entry.timestamp_ms),
            _ => false,
        }
    });
    if already_undone {
        return RestoredCheck::Skip;
    }

    let mut matched_any = false;
    let mut name_match_gone_idx = None;
    let mut any_gone_idx = None;
    for (idx, entry) in history.entries.iter().enumerate() {
        if entry.undone
            || entry.reason.ends_with("moved to Recycle Bin")
            || !matches!(
                entry.status,
                ActionStatus::Moved | ActionStatus::Duplicate | ActionStatus::NeedsReview
            )
            || normalized_path_key(&entry.destination_path) == target_key
        {
            continue;
        }
        if !modified_ms.is_some_and(|mtime| mtime <= entry.timestamp_ms) {
            continue;
        }
        let content_matches = match (entry.sha256.is_empty(), file_hash) {
            (false, Some(hash)) => entry.sha256 == hash,
            (true, None) => entry_matches_file_name(entry, path),
            _ => false,
        };
        if !content_matches {
            continue;
        }
        let dest_exists = entry.destination_path.is_file();
        if dest_exists && normalized_path_key(&entry.source_path) != target_key {
            continue;
        }
        matched_any = true;
        if !dest_exists {
            if any_gone_idx.is_none() {
                any_gone_idx = Some(idx);
            }
            if entry_matches_file_name(entry, path) && name_match_gone_idx.is_none() {
                name_match_gone_idx = Some(idx);
                break;
            }
        }
    }

    if !matched_any {
        return RestoredCheck::Process;
    }

    if record_manual_restore
        && let Some(idx) = name_match_gone_idx.or(any_gone_idx)
    {
        let entry = &mut history.entries[idx];
        if !entry.sha256.is_empty() {
            hash_index.remove_if_path(&entry.sha256, &entry.destination_path);
        }
        entry.undone = true;
        entry.status = ActionStatus::Undone;
        entry.returned_to = Some(path.to_path_buf());
        entry.undone_at_ms = Some(now_unix_ms());
        entry.reason = "you moved it back".to_string();
        return RestoredCheck::SkipRecorded;
    }

    RestoredCheck::Skip
}

fn spawn_file_processor(app: AppHandle, rx: mpsc::Receiver<PathBuf>) {
    thread::spawn(move || {
        set_below_normal_thread_priority();
        let mut retries = RetryQueue::new();

        loop {
            let now = std::time::Instant::now();
            let next_job = if let Some((path, attempt)) = retries.pop_due(now) {
                Some((path, attempt))
            } else if let Some(wait) = retries.next_wait(now) {
                match rx.recv_timeout(wait.min(Duration::from_millis(250))) {
                    Ok(path) => Some((path, 0)),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(path) => Some((path, 0)),
                    Err(_) => return,
                }
            };

            let Some((path, attempt)) = next_job else {
                continue;
            };

            let in_flight_paths = {
                let managed = app.state::<ManagedState>();
                let Ok(guard) = managed.0.lock() else {
                    continue;
                };
                guard.in_flight_paths.clone()
            };

            let Some(_in_flight_guard) = in_flight_paths.try_acquire(&path) else {
                continue;
            };

            match watcher::wait_until_stable(&path, 2, Duration::from_millis(150)) {
                Ok(()) => {}
                Err(AppError::FileNotFound(_)) => continue,
                Err(AppError::FileLocked(_)) => {
                    if !retries.schedule(path.clone(), attempt, std::time::Instant::now()) {
                        let _ = app.emit("iligpit://error", AppError::file_locked(&path));
                    }
                    continue;
                }
                Err(err) => {
                    let _ = app.emit("iligpit://error", err);
                    continue;
                }
            }

            let rules_opt = {
                let managed = app.state::<ManagedState>();
                let Ok(guard) = managed.0.lock() else {
                    let _ = app.emit(
                        "iligpit://error",
                        AppError::StateLock("Internal state lock poisoned".to_string()),
                    );
                    continue;
                };
                if guard.config.paused {
                    None
                } else {
                    Some(guard.config.rules.clone())
                }
            };
            let Some(rules) = rules_opt else {
                continue;
            };

            if !path.is_file() || watcher::should_ignore_file(&path) {
                continue;
            }
            let hash_opt = match sha256_file_bounded(&path, MAX_HASH_BYTES) {
                Ok(h) => h,
                Err(err) => {
                    let _ = app.emit("iligpit://error", err);
                    continue;
                }
            };
            let modified_ms = file_modified_ms(&path);
            let skip_out = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    let _ = app.emit(
                        "iligpit://error",
                        AppError::StateLock("Internal state lock poisoned".to_string()),
                    );
                    continue;
                };
                let record_manual = !guard.config.dry_run;
                let CoreState {
                    hash_index,
                    history,
                    ..
                } = &mut *guard;
                let check = check_or_record_restored_file(
                    history,
                    hash_index,
                    &path,
                    hash_opt.as_deref(),
                    modified_ms,
                    record_manual,
                );
                if check == RestoredCheck::SkipRecorded {
                    if let Err(err) = guard.persist_runtime() {
                        let _ = app.emit("iligpit://error", err);
                    }
                    let out = guard
                        .snapshot(&app)
                        .ok()
                        .map(|s| (s, guard.mascot_ui_state()));
                    (true, out)
                } else {
                    (check == RestoredCheck::Skip, None)
                }
            };
            if let Some((snap, mui)) = skip_out.1 {
                broadcast_state(&app, &snap, &mui);
            }
            if skip_out.0 {
                continue;
            }
            let needs_content = classifier::needs_content_extraction(&path, &rules);
            let is_known_dup = if let Some(ref h) = hash_opt {
                let managed = app.state::<ManagedState>();
                managed
                    .0
                    .lock()
                    .ok()
                    .and_then(|mut g| g.hash_index.find_existing_original(h, &path))
                    .is_some()
            } else {
                false
            };
            let extraction = if needs_content && !is_known_dup {
                extractor::extract_text_with_note(&path)
            } else {
                extractor::ExtractionResult::default()
            };

            let result = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    let _ = app.emit(
                        "iligpit://error",
                        AppError::StateLock("Internal state lock poisoned".to_string()),
                    );
                    continue;
                };
                if guard.config.paused {
                    continue;
                }
                let record_manual = !guard.config.dry_run;
                let CoreState {
                    hash_index,
                    history,
                    ..
                } = &mut *guard;
                let check = check_or_record_restored_file(
                    history,
                    hash_index,
                    &path,
                    hash_opt.as_deref(),
                    modified_ms,
                    record_manual,
                );
                if check != RestoredCheck::Process {
                    let out = if check == RestoredCheck::SkipRecorded {
                        if let Err(err) = guard.persist_runtime() {
                            let _ = app.emit("iligpit://error", err);
                        }
                        guard
                            .snapshot(&app)
                            .ok()
                            .map(|s| (s, guard.mascot_ui_state()))
                    } else {
                        None
                    };
                    drop(guard);
                    if let Some((snap, mui)) = out {
                        broadcast_state(&app, &snap, &mui);
                    }
                    continue;
                }
                let CoreState {
                    config,
                    hash_index,
                    history,
                    ..
                } = &mut *guard;
                match mover::process_watched_prepared_with(
                    &path,
                    config,
                    hash_index,
                    history,
                    hash_opt,
                    || extraction,
                ) {
                    Ok(Some(entry)) => {
                        if let Err(err) = guard.persist_runtime() {
                            let _ = app.emit("iligpit://error", err);
                        }
                        guard
                            .snapshot(&app)
                            .ok()
                            .map(|s| (entry, s, guard.mascot_ui_state()))
                    }
                    Ok(None) => None,
                    Err(AppError::FileLocked(_)) => {
                        if !retries.schedule(path.clone(), attempt, std::time::Instant::now()) {
                            let _ = app.emit("iligpit://error", AppError::file_locked(&path));
                        }
                        None
                    }
                    Err(err) => {
                        let _ = app.emit("iligpit://error", err);
                        None
                    }
                }
            };
            if let Some((entry, snap, mui)) = result {
                let _ = app.emit("iligpit://activity", &entry);
                if entry.status == ActionStatus::NeedsReview {
                    let _ = app.emit("iligpit://needs-review", &entry);
                }
                broadcast_state(&app, &snap, &mui);
            }
        }
    });
}

fn spawn_mascot_supervisor(app: AppHandle) {
    thread::spawn(move || {
        let mut tick: u64 = 0;
        loop {
            let is_fast_loop = {
                let managed = app.state::<ManagedState>();
                managed
                    .0
                    .lock()
                    .map(|g| {
                        g.mascot_rt.dragging
                            || g.mascot_rt.pet_state == PetState::Falling
                            || g.mascot_rt.pet_state == PetState::Landing
                    })
                    .unwrap_or(false)
            };
            thread::sleep(Duration::from_millis(if is_fast_loop { 16 } else { 50 }));
            tick = tick.wrapping_add(1);
            let now = now_unix_ms();

            let areas = logical_work_areas(&app);

            // 1. Handle active drag & exact Win32 mouse release -> dock Side Tab OR fall with gravity!
            let drag_release = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    continue;
                };
                if guard.mascot_rt.dragging {
                    let mouse_down = mascot::is_left_mouse_down();
                    let idle_ms = now.saturating_sub(guard.mascot_rt.last_user_move_ms);
                    if should_release_drag(mouse_down, idle_ms) {
                        guard.mascot_rt.dragging = false;
                        let (vx, vy) = estimate_throw_velocity(&guard.mascot_rt.drag_samples);
                        guard.mascot_rt.drag_samples.clear();

                        let raw_x = guard.mascot_rt.pos_x;
                        let raw_y = guard.mascot_rt.pos_y;
                        let prev_edge = guard.config.mascot.peek_edge;
                        let (cur_w, cur_h) = window_size_for_edge(prev_edge);
                        let (idx, (cx, cy)) =
                            clamp_to_work_areas(raw_x, raw_y, cur_w, cur_h, &areas);

                        let next_edge = if let Some(&wa) = areas.get(idx) {
                            if prev_edge != PeekEdge::None
                                && should_undock_from_drag(cx, prev_edge, wa)
                            {
                                PeekEdge::None
                            } else if prev_edge != PeekEdge::None {
                                prev_edge
                            } else {
                                detect_outer_peek_edge(cx, cy, cur_w, cur_h, idx, &areas)
                            }
                        } else {
                            PeekEdge::None
                        };

                        guard.config.mascot.peek_edge = next_edge;
                        if next_edge != PeekEdge::None {
                            if let Some(&wa) = areas.get(idx) {
                                let (tx, ty) = side_tab_position(wa, next_edge, cy);
                                guard.config.mascot.position =
                                    Some(MascotPosition { x: tx, y: ty });
                            }
                            guard.mascot_rt.is_walking = false;
                            guard.mascot_rt.roam_target_x = None;
                            guard.mascot_rt.pet_state = PetState::Idle;
                            let _ = guard.persist_config();
                            Some(true)
                        } else {
                            let (ux, uy) = if prev_edge != PeekEdge::None {
                                areas
                                    .get(idx)
                                    .map(|&wa| undock_position(wa, prev_edge, cy))
                                    .unwrap_or((cx, cy))
                            } else {
                                (cx, cy)
                            };
                            let floor_y = areas
                                .get(idx)
                                .map(|&wa| floor_y_for(wa, MASCOT_HEIGHT))
                                .unwrap_or(uy);
                            guard.config.mascot.position = Some(MascotPosition { x: ux, y: uy });
                            guard.mascot_rt.pos_x = ux;
                            guard.mascot_rt.pos_y = uy;
                            guard.mascot_rt.is_walking = false;
                            guard.mascot_rt.roam_target_x = None;
                            if uy < floor_y - 2 || vy < -80.0 || vx.abs() > 140.0 {
                                guard.mascot_rt.pet_state = PetState::Falling;
                                guard.mascot_rt.physics = PhysicsBody {
                                    x: ux as f64,
                                    y: uy as f64,
                                    vx,
                                    vy,
                                };
                                guard.mascot_rt.last_physics_ms = now;
                            } else {
                                guard.mascot_rt.pet_state = PetState::Idle;
                                guard.mascot_rt.roam_rest_ticks = 60;
                                let _ = guard.persist_config();
                            }
                            Some(prev_edge != PeekEdge::None)
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(needs_resize) = drag_release {
                #[cfg(windows)]
                if let Some(win) = app.get_webview_window("mascot")
                    && let Ok(hwnd) = win.hwnd()
                {
                    mascot::post_exit_size_move(hwnd);
                }
                if needs_resize {
                    sync_mascot_visibility_and_pos(&app);
                } else {
                    let managed = app.state::<ManagedState>();
                    if let Ok(guard) = managed.0.lock() {
                        let _ = app.emit("iligpit://mascot-state", guard.mascot_ui_state());
                    }
                }
                continue;
            }

            // 2. Airborne gravity / bounce physics step (60 Hz)
            let physics_out = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    continue;
                };
                if guard.mascot_rt.pet_state == PetState::Falling
                    && guard.config.mascot.peek_edge == PeekEdge::None
                    && !guard.mascot_rt.main_window_open
                {
                    let dt = (now.saturating_sub(guard.mascot_rt.last_physics_ms) as f64 / 1000.0)
                        .clamp(0.008, 0.04);
                    guard.mascot_rt.last_physics_ms = now;
                    let (idx, _) = clamp_to_work_areas(
                        guard.mascot_rt.physics.x.round() as i32,
                        guard.mascot_rt.physics.y.round() as i32,
                        MASCOT_WIDTH,
                        MASCOT_HEIGHT,
                        &areas,
                    );
                    if let Some(&wa) = areas.get(idx) {
                        let res = step_air_physics(
                            &mut guard.mascot_rt.physics,
                            dt,
                            MASCOT_WIDTH,
                            MASCOT_HEIGHT,
                            wa,
                        );
                        let nx = guard.mascot_rt.physics.x.round() as i32;
                        let ny = guard.mascot_rt.physics.y.round() as i32;
                        let mut ui_out = None;
                        if res.settled {
                            guard.mascot_rt.pet_state = PetState::Landing;
                            guard.mascot_rt.landing_until_ms = now + 260;
                            guard.mascot_rt.roam_rest_ticks = 70;
                            guard.config.mascot.position = Some(MascotPosition { x: nx, y: ny });
                            let _ = guard.persist_config();
                            ui_out = Some(guard.mascot_ui_state());
                        } else if res.bounced {
                            guard.mascot_rt.landing_until_ms = now + 140;
                            ui_out = Some(guard.mascot_ui_state());
                        }
                        Some((nx, ny, ui_out))
                    } else {
                        guard.mascot_rt.pet_state = PetState::Idle;
                        None
                    }
                } else if guard.mascot_rt.pet_state == PetState::Landing
                    && now >= guard.mascot_rt.landing_until_ms
                {
                    guard.mascot_rt.pet_state = PetState::Idle;
                    let _ = app.emit("iligpit://mascot-state", guard.mascot_ui_state());
                    None
                } else {
                    None
                }
            };
            if let Some((nx, ny, maybe_ui)) = physics_out {
                apply_mascot_position(&app, nx, ny);
                if let Some(ui) = maybe_ui {
                    let _ = app.emit("iligpit://mascot-state", &ui);
                }
                continue;
            }

            // 3. Fullscreen courtesy check (~1.5s)
            if tick.is_multiple_of(30) {
                let check_fs = {
                    let managed = app.state::<ManagedState>();
                    managed
                        .0
                        .lock()
                        .map(|g| g.config.mascot.enabled && g.config.mascot.auto_hide_fullscreen)
                        .unwrap_or(false)
                };
                let fs_active = if check_fs {
                    mascot::is_fullscreen_app_active()
                } else {
                    false
                };
                let fs_changed = {
                    let managed = app.state::<ManagedState>();
                    if let Ok(mut guard) = managed.0.lock() {
                        if guard.mascot_rt.hidden_for_fullscreen != fs_active {
                            guard.mascot_rt.hidden_for_fullscreen = fs_active;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if fs_changed {
                    if fs_active {
                        hide_popover_window(&app);
                    }
                    sync_mascot_visibility_and_pos(&app);
                }
            }

            // 4. Global desktop cursor gaze (~12 Hz)
            if tick.is_multiple_of(2)
                && let Some((cur_px, cur_py)) = mascot::cursor_position_physical()
                && let Some(win) = app.get_webview_window("mascot")
            {
                let scale = win.scale_factor().unwrap_or(1.0).max(0.5);
                let cx = cur_px as f64 / scale;
                let cy = cur_py as f64 / scale;
                let gaze = {
                    let managed = app.state::<ManagedState>();
                    managed.0.lock().ok().and_then(|g| {
                        if !g.config.mascot.enabled
                            || g.config.mascot.peek_edge != PeekEdge::None
                            || g.mascot_rt.hidden_for_fullscreen
                            || g.mascot_rt.main_window_open
                            || g.config.paused
                        {
                            return None;
                        }
                        let mx = g.mascot_rt.pos_x as f64 + MASCOT_WIDTH as f64 / 2.0;
                        let my = g.mascot_rt.pos_y as f64 + MASCOT_HEIGHT as f64 / 2.0;
                        let gx = ((cx - mx) / 360.0).clamp(-1.0, 1.0) as f32;
                        let gy = ((cy - my) / 260.0).clamp(-1.0, 1.0) as f32;
                        Some(MascotGaze { x: gx, y: gy })
                    })
                };
                if let Some(g) = gaze {
                    let _ = app.emit("iligpit://mascot-gaze", g);
                }
            }

            // 5. Organic Walk -> Stand -> Sit -> Walk loop flush on Windows taskbar floor
            let roam_action = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    continue;
                };
                let can_roam = guard.config.mascot.enabled
                    && guard.config.mascot.mode == MascotMode::Patrol
                    && guard.config.mascot.peek_edge == PeekEdge::None
                    && !guard.config.paused
                    && !guard.config.mascot.reduced_motion
                    && !guard.mascot_rt.hidden_for_fullscreen
                    && !guard.mascot_rt.main_window_open
                    && !guard.mascot_rt.popover_open
                    && !guard.mascot_rt.hovering
                    && !guard.mascot_rt.dragging
                    && guard.mascot_rt.pet_state != PetState::Falling
                    && guard.mascot_rt.pet_state != PetState::Landing;
                if !can_roam {
                    if guard.mascot_rt.is_walking {
                        guard.mascot_rt.is_walking = false;
                        if guard.mascot_rt.pet_state == PetState::Walking {
                            guard.mascot_rt.pet_state = PetState::Idle;
                        }
                        Some((None, Some(guard.mascot_ui_state())))
                    } else {
                        None
                    }
                } else if guard.mascot_rt.roam_rest_ticks > 0 {
                    guard.mascot_rt.roam_rest_ticks -= 1;
                    if guard.mascot_rt.is_walking {
                        guard.mascot_rt.is_walking = false;
                        guard.mascot_rt.pet_state = PetState::Idle;
                        Some((None, Some(guard.mascot_ui_state())))
                    } else {
                        None
                    }
                } else {
                    let (idx, (cx, _)) = clamp_to_work_areas(
                        guard.mascot_rt.pos_x,
                        guard.mascot_rt.pos_y,
                        MASCOT_WIDTH,
                        MASCOT_HEIGHT,
                        &areas,
                    );
                    if let Some(&wa) = areas.get(idx) {
                        let floor_y = floor_y_for(wa, MASCOT_HEIGHT);
                        let target = match guard.mascot_rt.roam_target_x {
                            Some(t) => t,
                            None => {
                                guard.mascot_rt.roam_seed = guard
                                    .mascot_rt
                                    .roam_seed
                                    .wrapping_add(tick ^ now);
                                let wp = pick_next_roam_waypoint(
                                    cx,
                                    guard.mascot_rt.roam_seed,
                                    MASCOT_WIDTH,
                                    wa,
                                );
                                guard.mascot_rt.roam_target_x = Some(wp);
                                wp
                            }
                        };
                        let (next_x, dir, arrived) =
                            step_towards_x(cx, target, PATROL_STEP_PX);
                        let prev_state = guard.mascot_rt.pet_state;
                        let prev_dir = guard.mascot_rt.patrol_dir;
                        guard.mascot_rt.patrol_dir = dir;
                        if arrived {
                            guard.mascot_rt.roam_target_x = None;
                            guard.mascot_rt.is_walking = false;
                            guard.mascot_rt.roam_seed = guard
                                .mascot_rt
                                .roam_seed
                                .wrapping_add(0x517c_c1b7_2722_0a95);
                            guard.mascot_rt.roam_rest_ticks =
                                next_rest_ticks(guard.mascot_rt.roam_seed);
                            guard.mascot_rt.pet_state =
                                if guard.mascot_rt.roam_seed.is_multiple_of(3) {
                                    PetState::Sitting
                                } else {
                                    PetState::Idle
                                };
                        } else {
                            guard.mascot_rt.is_walking = true;
                            guard.mascot_rt.pet_state = PetState::Walking;
                        }
                        guard.config.mascot.position = Some(MascotPosition {
                            x: next_x,
                            y: floor_y,
                        });
                        let ui_update = if prev_state != guard.mascot_rt.pet_state
                            || prev_dir != guard.mascot_rt.patrol_dir
                        {
                            Some(guard.mascot_ui_state())
                        } else {
                            None
                        };
                        Some((Some((next_x, floor_y)), ui_update))
                    } else {
                        None
                    }
                }
            };
            if let Some((maybe_pos, maybe_ui)) = roam_action {
                if let Some((nx, ny)) = maybe_pos {
                    apply_mascot_position(&app, nx, ny);
                }
                if let Some(ui) = maybe_ui {
                    let _ = app.emit("iligpit://mascot-state", &ui);
                }
            }
        }
    });
}

fn create_companion_windows(app: &AppHandle) -> tauri::Result<()> {
    let _mascot = WebviewWindowBuilder::new(app, "mascot", WebviewUrl::App("mascot.html".into()))
        .title("Iggy")
        .inner_size(MASCOT_WIDTH as f64, MASCOT_HEIGHT as f64)
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build()?;

    let _popover =
        WebviewWindowBuilder::new(app, "popover", WebviewUrl::App("popover.html".into()))
            .title("Iggy Helper")
            .inner_size(POPOVER_WIDTH as f64, POPOVER_HEIGHT as f64)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .visible(false)
            .build()?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
fn launched_from_autostart(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--autostart")
}

fn any_dir_returned(missing: &[PathBuf]) -> bool {
    missing.iter().any(|dir| dir.is_dir())
}

fn spawn_watched_dir_monitor(app: AppHandle) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(5));
        let shots_now = discover_screenshots_dirs(&app);
        let out = {
            let managed = app.state::<ManagedState>();
            let Ok(mut guard) = managed.0.lock() else {
                continue;
            };
            let mut changed = false;
            if guard.config.auto_watch_screenshots && !shots_now.is_empty() {
                for shot_dir in shots_now {
                    if guard.config.add_watched_dir(&shot_dir).is_ok() {
                        changed = true;
                    }
                }
                guard.config.auto_watch_screenshots = false;
                if changed && let Err(err) = guard.persist_config() {
                    let _ = app.emit("iligpit://error", err);
                }
            }
            let returned = any_dir_returned(&guard.missing_watched_dirs);
            if changed || returned {
                if let Some(err) = guard.reload_watcher() {
                    let _ = app.emit("iligpit://error", err);
                }
                guard.snapshot(&app).ok().map(|s| (s, guard.mascot_ui_state()))
            } else {
                None
            }
        };
        if let Some((snap, mui)) = out {
            broadcast_state(&app, &snap, &mui);
        }
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app, None);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_popover_internal(app);
                    }
                })
                .build(),
        )
        .on_window_event(|window, event| {
            let label = window.label();
            let app = window.app_handle();
            match (label, event) {
                ("main", WindowEvent::CloseRequested { api, .. }) => {
                    let _ = window.hide();
                    api.prevent_close();
                    set_main_window_open(app, false);
                }
                ("main", WindowEvent::Resized(_)) => {
                    let is_open = window.is_visible().unwrap_or(false)
                        && !window.is_minimized().unwrap_or(false);
                    set_main_window_open(app, is_open);
                }
                ("popover", WindowEvent::Focused(false)) => {
                    hide_popover_window(app);
                }
                ("mascot", WindowEvent::DragDrop(drop_event)) => match drop_event {
                    DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
                        let _ = app.emit("iligpit://mascot-drop-hover", true);
                    }
                    DragDropEvent::Leave => {
                        let _ = app.emit("iligpit://mascot-drop-hover", false);
                    }
                    DragDropEvent::Drop { paths, .. } => {
                        let _ = app.emit("iligpit://mascot-drop-hover", false);
                        run_drop_batch(app.clone(), paths.clone());
                    }
                    _ => {}
                },
                ("mascot", WindowEvent::Moved(pos)) => {
                    let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
                    let lx = (pos.x as f64 / scale).round() as i32;
                    let ly = (pos.y as f64 / scale).round() as i32;
                    let now = now_unix_ms();
                    let mouse_down = mascot::is_left_mouse_down();
                    let emit_drag = {
                        let managed = app.state::<ManagedState>();
                        if let Ok(mut guard) = managed.0.lock() {
                            let is_echo = is_programmatic_move_echo(
                                lx,
                                ly,
                                guard.mascot_rt.expected_pos,
                                now,
                                guard.mascot_rt.ignore_move_until_ms,
                            );
                            if is_echo {
                                None
                            } else {
                                if now
                                    > guard
                                        .mascot_rt
                                        .ignore_move_until_ms
                                        .saturating_add(mascot::ECHO_POS_GRACE_MS)
                                {
                                    guard.mascot_rt.expected_pos = None;
                                }
                                guard.mascot_rt.pos_x = lx;
                                guard.mascot_rt.pos_y = ly;
                                if mascot::should_track_user_drag_move(
                                    false,
                                    guard.mascot_rt.dragging,
                                    mouse_down,
                                ) {
                                    let was_dragging = guard.mascot_rt.dragging;
                                    guard.mascot_rt.last_user_move_ms = now;
                                    guard.mascot_rt.dragging = true;
                                    guard.mascot_rt.is_walking = false;
                                    guard.mascot_rt.pet_state = PetState::Dragged;
                                    guard.mascot_rt.drag_samples.push((now, lx, ly));
                                    if guard.mascot_rt.drag_samples.len() > 6 {
                                        guard.mascot_rt.drag_samples.remove(0);
                                    }
                                    if !was_dragging {
                                        Some(guard.mascot_ui_state())
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(ui) = emit_drag {
                        let _ = app.emit("iligpit://mascot-state", &ui);
                    }
                }
                _ => {}
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let (default_watched, default_dest, data_dir) = default_paths(&handle);
            install_panic_logger(data_dir.clone());
            let _ = migrate_legacy_snapshelf_data(&data_dir);
            cleanup_stale_temp_files(&data_dir);
            let config_path = data_dir.join("config.json");
            let hash_index_path = data_dir.join("hashes.json");
            let history_path = data_dir.join("history.json");

            let config_existed = config_path.exists();
            let mut startup_warnings: Vec<String> = Vec::new();
            let (mut config, config_warn) = read_json_or_recover(&config_path, || {
                let mut cfg = AppConfig::with_defaults(default_watched, default_dest);
                if discover_screenshots_dirs(&handle).is_empty() {
                    cfg.auto_watch_screenshots = true;
                }
                cfg
            })?;
            if let Some(w) = config_warn {
                startup_warnings.push(w);
            }
            let migrated = migrate_legacy_mascot_config(&mut config);
            let (hash_index, hash_warn) = HashIndex::load_or_recover(&hash_index_path)?;
            if let Some(w) = hash_warn {
                startup_warnings.push(w);
            }
            let (history, hist_warn) = HistoryStore::load_or_recover(&history_path)?;
            if let Some(w) = hist_warn {
                startup_warnings.push(w);
            }
            let startup_warning = if startup_warnings.is_empty() {
                None
            } else {
                let joined = startup_warnings.join(" ");
                append_error_log(&data_dir, "startup", &joined);
                Some(joined)
            };
            let args: Vec<String> = std::env::args().collect();
            let show_main_on_boot = !launched_from_autostart(&args)
                || !config.first_run_completed
                || !config.tutorial_completed
                || startup_warning.is_some();
            if !config.first_run_completed {
                config.first_run_completed = true;
                write_json_atomic(&config_path, &config)?;
            } else if migrated || !config_existed {
                write_json_atomic(&config_path, &config)?;
            }

            let tray = build_tray(
                &handle,
                config.paused,
                config.dry_run,
                config.mascot.enabled,
            )
            .ok();
            let (tx, rx) = mpsc::channel();
            let (active_watcher, missing_watched_dirs) =
                match watcher::start_watcher(&config.watched_dirs, tx.clone()) {
                    Ok((w, missing)) => (Some(w), missing),
                    Err(err) => {
                        let missing = config
                            .watched_dirs
                            .iter()
                            .filter(|d| !d.is_dir())
                            .cloned()
                            .collect();
                        let _ = handle.emit("iligpit://error", err);
                        (None, missing)
                    }
                };

            let shortcut_status = if config.shortcut_enabled {
                match handle.global_shortcut().register(default_global_shortcut()) {
                    Ok(()) => None,
                    Err(err) => Some(format!(
                        "Could not register {GLOBAL_SHORTCUT_LABEL} (may be used by another app): {err}"
                    )),
                }
            } else {
                None
            };

            let initial_not_sure = list_files_in_dir(&config.not_sure_dir());
            let initial_dups = list_files_in_dir(&config.duplicates_dir());
            let (_, initial_pending_review) =
                reconcile_disk_entries(&history.entries, &initial_not_sure, &initial_dups);

            app.manage(ManagedState(Mutex::new(CoreState {
                config_path,
                hash_index_path,
                history_path,
                config,
                hash_index,
                history,
                _watcher: active_watcher,
                watcher_tx: tx,
                missing_watched_dirs,
                tray,
                shortcut_status,
                mascot_rt: MascotRuntime {
                    main_window_open: show_main_on_boot,
                    ..MascotRuntime::default()
                },
                drop_in_flight: Arc::new(AtomicBool::new(false)),
                scan_in_flight: Arc::new(AtomicBool::new(false)),
                scan_cancel: Arc::new(AtomicBool::new(false)),
                scan_paused: Arc::new(AtomicBool::new(false)),
                scan_auto_continue: Arc::new(AtomicBool::new(false)),
                in_flight_paths: watcher::InFlightSet::default(),
                dry_run_seen: HashSet::new(),
                not_sure_seen: HashSet::new(),
                cached_pending_review: initial_pending_review,
                startup_warning,
            })));

            if let Err(err) = create_companion_windows(&handle) {
                let _ = handle.emit("iligpit://error", AppError::Io(err.to_string()));
            }
            sync_mascot_visibility_and_pos(&handle);

            if show_main_on_boot {
                show_main_window(&handle, None);
            }

            spawn_file_processor(handle.clone(), rx);
            spawn_watched_dir_monitor(handle.clone());
            spawn_mascot_supervisor(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_mascot_state,
            set_dry_run,
            set_paused,
            set_mascot_settings,
            start_mascot_drag,
            set_mascot_hover,
            undock_mascot,
            toggle_popover,
            hide_popover,
            open_main_window,
            open_data_folder,
            open_destination_root,
            open_mascot_menu,
            add_rule,
            update_rule,
            delete_rule,
            create_subject_folder,
            inspect_subject_folder,
            delete_subject_folder,
            restore_and_delete_subject_folder,
            inspect_reverse_all,
            reverse_all_moves_to_downloads,
            clear_dry_run_history,
            clear_activity_history,
            reset_hash_index,
            undo_move,
            assign_not_sure_file,
            assign_not_sure_batch,
        undo_moves_batch,
            assign_duplicate_file,
            delete_duplicate_file,
            set_destination_root,
            add_watched_dir,
            replace_watched_dir,
            reset_watched_dirs_to_default,
            remove_watched_dir,
            preview_rule_match,
            suggest_keyword,
            set_shortcut_enabled,
            set_autostart,
            complete_tutorial,
        set_panel_layout,
            scan_now,
            rescan_not_sure,
            set_scan_paused,
            set_scan_auto_continue,
            cancel_scan
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_disk_entries_deduplicates_tracked_and_counts_untracked_files() {
        let tracked = HistoryEntry {
            id: "evt-1".into(),
            timestamp_ms: 1000,
            file_name: "known.png".into(),
            source_path: PathBuf::from(r"C:\Downloads\known.png"),
            destination_path: PathBuf::from(r"C:\Lib\Not sure\known.png"),
            sha256: "abc".into(),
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
        };
        let disk_ns = vec![
            DiskFileItem {
                file_name: "known.png".into(),
                path: PathBuf::from(r"C:\lib\Not sure\KNOWN.PNG"),
                modified_ms: 900,
            },
            DiskFileItem {
                file_name: "orphan.pdf".into(),
                path: PathBuf::from(r"C:\Lib\Not sure\orphan.pdf"),
                modified_ms: 800,
            },
        ];
        let disk_dup = vec![DiskFileItem {
            file_name: "copy.pdf".into(),
            path: PathBuf::from(r"C:\Lib\_Duplicates\copy.pdf"),
            modified_ms: 700,
        }];

        let (combined, pending) = reconcile_disk_entries(&[tracked], &disk_ns, &disk_dup);
        assert_eq!(pending, 2);
        assert_eq!(combined.len(), 3);
        assert_eq!(combined[0].id, "evt-1");
        assert!(!combined[0].from_disk);
        assert_eq!(combined[1].id, "disk-review-orphan.pdf");
        assert!(combined[1].from_disk);
        assert_eq!(combined[2].id, "disk-dup-copy.pdf");
        assert!(combined[2].from_disk);
    }

    #[test]
    fn migrates_legacy_snapshelf_app_data_once_without_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy = tmp.path().join("com.snapshelf.app");
        let next = tmp.path().join("com.iligpit.app");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("config.json"), b"{\"dry_run\":false}").unwrap();
        std::fs::write(legacy.join("history.json"), b"{\"entries\":[]}").unwrap();

        assert!(migrate_legacy_snapshelf_data(&next));
        assert_eq!(
            std::fs::read_to_string(next.join("config.json")).unwrap(),
            "{\"dry_run\":false}"
        );
        assert!(next.join("history.json").is_file());

        std::fs::write(next.join("config.json"), b"{\"dry_run\":true}").unwrap();
        assert!(!migrate_legacy_snapshelf_data(&next));
        assert_eq!(
            std::fs::read_to_string(next.join("config.json")).unwrap(),
            "{\"dry_run\":true}"
        );
    }

    #[test]
    fn should_show_mascot_hides_while_main_open_and_restores_without_losing_state() {
        let mut cfg = config::MascotConfig {
            enabled: true,
            peek_edge: PeekEdge::Right,
            position: Some(MascotPosition { x: 1856, y: 500 }),
            ..config::MascotConfig::default()
        };

        assert!(should_show_mascot(cfg.enabled, false, false));
        assert!(!should_show_mascot(cfg.enabled, false, true));
        assert!(!should_show_mascot(cfg.enabled, true, false));
        assert!(!should_show_mascot(false, false, false));

        assert_eq!(cfg.peek_edge, PeekEdge::Right);
        assert_eq!(cfg.position, Some(MascotPosition { x: 1856, y: 500 }));
        cfg.peek_edge = PeekEdge::None;
        assert!(should_show_mascot(cfg.enabled, false, false));
        assert!(!should_show_mascot(cfg.enabled, false, true));
    }

    #[test]
    fn begin_drag_clears_echo_suppression_and_release_allows_holding_still() {
        let mut rt = MascotRuntime {
            expected_pos: Some((100, 900)),
            ignore_move_until_ms: 9_999,
            is_walking: true,
            roam_target_x: Some(400),
            pet_state: PetState::Walking,
            ..MascotRuntime::default()
        };

        begin_drag_state(&mut rt, 1_000);
        assert!(rt.dragging);
        assert!(rt.expected_pos.is_none());
        assert_eq!(rt.ignore_move_until_ms, 0);
        assert!(!rt.is_walking);
        assert!(rt.roam_target_x.is_none());
        assert_eq!(rt.pet_state, PetState::Dragged);
        assert_eq!(rt.last_user_move_ms, 1_000);

        assert!(!should_release_drag(true, 1_000));
        assert!(should_release_drag(false, 0));
        assert!(should_release_drag(true, 15_000));
    }

    #[test]
    fn assign_not_sure_batch_rejects_empty_and_blank_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let dest = tmp.path().join("Library");
        std::fs::create_dir_all(&watched).unwrap();
        let mut cfg = AppConfig::with_defaults(vec![watched], dest);
        let mut hashes = HashIndex::default();
        let mut history = HistoryStore::default();

        assert!(apply_assign_not_sure_batch(&[], "Math", None, &mut cfg, &mut hashes, &mut history).is_err());

        let items = vec![BatchAssignItem {
            entry_id: "missing-id".to_string(),
            file_name: Some("notes.pdf".to_string()),
        }];
        assert!(apply_assign_not_sure_batch(&items, "   ", None, &mut cfg, &mut hashes, &mut history).is_err());
        assert!(apply_assign_not_sure_batch(&items, "Not sure", None, &mut cfg, &mut hashes, &mut history).is_err());
        assert!(apply_assign_not_sure_batch(&items, "_Duplicates", None, &mut cfg, &mut hashes, &mut history).is_err());
        assert!(apply_assign_not_sure_batch(&items, "bad/name", None, &mut cfg, &mut hashes, &mut history).is_err());

        let (moved, moved_ids, errors, changed) =
            apply_assign_not_sure_batch(&items, "Math", Some("notes"), &mut cfg, &mut hashes, &mut history)
                .unwrap();
        assert_eq!(moved, 0);
        assert!(moved_ids.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(!changed);
    }

    #[test]
    fn assign_and_undo_moves_batch_track_ids_and_name_failures() {
        let tmp = tempfile::tempdir().unwrap();
        let watched = tmp.path().join("Downloads");
        let dest = tmp.path().join("Library");
        let not_sure = dest.join("Not sure");
        std::fs::create_dir_all(&watched).unwrap();
        std::fs::create_dir_all(&not_sure).unwrap();
        let mut cfg = AppConfig::with_defaults(vec![watched.clone()], dest.clone());
        let mut hashes = HashIndex::default();
        let mut history = HistoryStore::default();

        let src_ok = watched.join("ok.pdf");
        let ns_ok = not_sure.join("ok.pdf");
        std::fs::write(&ns_ok, b"ok").unwrap();
        history.push(HistoryEntry {
            id: "evt-ok".into(),
            timestamp_ms: 1000,
            file_name: "ok.pdf".into(),
            source_path: src_ok.clone(),
            destination_path: ns_ok,
            sha256: String::new(),
            status: ActionStatus::NeedsReview,
            reason: "no rule".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        let ns_conflict = not_sure.join("blocked.pdf");
        let src_conflict = watched.join("blocked.pdf");
        std::fs::write(&ns_conflict, b"moved").unwrap();
        std::fs::write(&src_conflict, b"existing").unwrap();
        history.push(HistoryEntry {
            id: "evt-blocked".into(),
            timestamp_ms: 1000,
            file_name: "blocked.pdf".into(),
            source_path: src_conflict,
            destination_path: ns_conflict,
            sha256: String::new(),
            status: ActionStatus::NeedsReview,
            reason: "no rule".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        let (moved, moved_ids, assign_errors, _) = apply_assign_not_sure_batch(
            &[
                BatchAssignItem {
                    entry_id: "evt-ok".into(),
                    file_name: Some("ok.pdf".into()),
                },
                BatchAssignItem {
                    entry_id: "evt-blocked".into(),
                    file_name: Some("blocked.pdf".into()),
                },
            ],
            "Math",
            None,
            &mut cfg,
            &mut hashes,
            &mut history,
        )
        .unwrap();
        assert_eq!(moved, 2);
        assert_eq!(moved_ids, vec!["evt-ok".to_string(), "evt-blocked".to_string()]);
        assert!(assign_errors.is_empty());

        assert!(apply_undo_moves_batch(&[], &mut cfg, &mut hashes, &mut history).is_err());

        let (undone, undo_errors) =
            apply_undo_moves_batch(&moved_ids, &mut cfg, &mut hashes, &mut history).unwrap();
        assert_eq!(undone, 1);
        assert!(src_ok.is_file());
        assert_eq!(undo_errors.len(), 1);
        assert!(undo_errors[0].contains("blocked.pdf"));
    }

    #[test]
    fn filter_unseen_not_sure_advances_across_batches_without_repeating() {
        let a = PathBuf::from(r"C:\Lib\Not sure\Alpha.pdf");
        let b = PathBuf::from(r"C:\lib\Not sure\ALPHA.PDF");
        let c = PathBuf::from(r"C:\Lib\Not sure\Beta.pdf");
        let mut seen = HashSet::new();
        seen.insert(normalized_path_key(&a));

        let remaining = filter_unseen_not_sure(vec![a, b, c.clone()], &seen);
        assert_eq!(remaining, vec![c]);
    }

    #[test]
    fn resolve_scan_target_dirs_defaults_all_and_rejects_unwatched_path() {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let desktop = tmp.path().join("Desktop");
        let outside = tmp.path().join("Outside");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let watched = vec![downloads.clone(), desktop.clone()];

        let (all, all_label) = resolve_scan_target_dirs(&watched, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all_label, "All watched folders");

        let (one, one_label) =
            resolve_scan_target_dirs(&watched, Some(&downloads.to_string_lossy())).unwrap();
        assert_eq!(one, vec![downloads]);
        assert_eq!(one_label, "Downloads");

        assert!(matches!(
            resolve_scan_target_dirs(&watched, Some(&outside.to_string_lossy())),
            Err(AppError::PathEscape(_))
        ));
    }

    #[test]
    fn reconcile_disk_entries_sorts_chronologically_and_prunes_missing_ghosts() {
        let missing_review = HistoryEntry {
            id: "evt-ghost-ns".into(),
            timestamp_ms: 1500,
            file_name: "deleted_externally.pdf".into(),
            source_path: PathBuf::from(r"C:\Downloads\deleted_externally.pdf"),
            destination_path: PathBuf::from(r"C:\Lib\Not sure\deleted_externally.pdf"),
            sha256: "ghost".into(),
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
        };
        let older_tracked = HistoryEntry {
            id: "evt-older".into(),
            timestamp_ms: 1000,
            file_name: "older.png".into(),
            source_path: PathBuf::from(r"C:\Downloads\older.png"),
            destination_path: PathBuf::from(r"C:\Lib\Not sure\older.png"),
            sha256: "ok".into(),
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
        };
        let disk_ns = vec![
            DiskFileItem {
                file_name: "older.png".into(),
                path: PathBuf::from(r"C:\Lib\Not sure\older.png"),
                modified_ms: 1000,
            },
            DiskFileItem {
                file_name: "newest.pdf".into(),
                path: PathBuf::from(r"C:\Lib\Not sure\newest.pdf"),
                modified_ms: 2000,
            },
        ];

        let (combined, pending) =
            reconcile_disk_entries(&[missing_review, older_tracked], &disk_ns, &[]);
        assert_eq!(pending, 2);
        assert_eq!(combined.len(), 2);
        assert_eq!(combined[0].id, "disk-review-newest.pdf");
        assert_eq!(combined[1].id, "evt-older");
    }

    #[test]
    fn retry_queue_schedules_exponential_backoff_and_caps_at_three_retries() {
        let mut q = RetryQueue::new();
        let t0 = std::time::Instant::now();
        let p = PathBuf::from(r"C:\Downloads\locked.pdf");

        assert!(q.schedule(p.clone(), 0, t0));
        assert!(q.pop_due(t0 + Duration::from_secs(1)).is_none());
        let (p1, next1) = q.pop_due(t0 + Duration::from_secs(2)).unwrap();
        assert_eq!((p1, next1), (p.clone(), 1));

        assert!(q.schedule(p.clone(), next1, t0));
        let (_, next2) = q.pop_due(t0 + Duration::from_secs(10)).unwrap();
        assert_eq!(next2, 2);

        assert!(q.schedule(p.clone(), next2, t0));
        let (_, next3) = q.pop_due(t0 + Duration::from_secs(30)).unwrap();
        assert_eq!(next3, 3);

        assert!(!q.schedule(p, next3, t0));
    }

    #[test]
    fn require_main_label_rejects_companion_windows() {
        assert!(require_main_label("main").is_ok());
        assert!(matches!(
            require_main_label("mascot"),
            Err(AppError::PathEscape(_))
        ));
        assert!(matches!(
            require_main_label("popover"),
            Err(AppError::PathEscape(_))
        ));
    }

    #[test]
    fn dir_is_still_watched_rejects_removed_directories() {
        let watched = vec![PathBuf::from(r"C:\Users\demo\Downloads")];
        assert!(dir_is_still_watched(
            std::path::Path::new(r"C:\Users\demo\Downloads\notes.pdf"),
            &watched
        ));
        assert!(!dir_is_still_watched(
            std::path::Path::new(r"C:\Users\demo\Desktop\notes.pdf"),
            &watched
        ));
    }

    #[test]
    fn watcher_skips_undone_file_and_processes_changed_or_newer_replacement() {
        let mut store = HistoryStore::default();
        store.push(HistoryEntry {
            id: "evt-undone-hashed".into(),
            timestamp_ms: 5_000,
            file_name: "notes.pdf".into(),
            source_path: PathBuf::from(r"C:\Users\demo\Downloads\notes.pdf"),
            destination_path: PathBuf::from(r"C:\Users\demo\Library\School\notes.pdf"),
            sha256: "deadbeef".into(),
            status: ActionStatus::Undone,
            reason: "matched".into(),
            rule_id: None,
            duplicate_of: None,
            undone: true,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });
        store.push(HistoryEntry {
            id: "evt-undone-large".into(),
            timestamp_ms: 10_000,
            file_name: "video.mp4".into(),
            source_path: PathBuf::from(r"C:\Users\demo\Downloads\video.mp4"),
            destination_path: PathBuf::from(r"C:\Users\demo\Library\Not sure\video.mp4"),
            sha256: String::new(),
            status: ActionStatus::Undone,
            reason: "no rule".into(),
            rule_id: None,
            duplicate_of: None,
            undone: true,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        let mut index = HashIndex::default();
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"c:\users\demo\downloads\notes.pdf"),
                Some("deadbeef"),
                None,
                true,
            ),
            RestoredCheck::Skip
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\notes.pdf"),
                Some("cafebabe"),
                None,
                true,
            ),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\notes.pdf"),
                None,
                Some(4_000),
                true,
            ),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\video.mp4"),
                None,
                Some(10_000),
                true,
            ),
            RestoredCheck::Skip
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\video.mp4"),
                None,
                Some(10_001),
                true,
            ),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\video.mp4"),
                Some("abc"),
                Some(9_000),
                true,
            ),
            RestoredCheck::Process
        );
    }

    #[test]
    fn watcher_does_not_skip_files_from_recycled_folder() {
        let mut store = HistoryStore::default();
        let mut index = HashIndex::default();
        store.push(HistoryEntry {
            id: "evt-recycled".into(),
            timestamp_ms: 1000,
            file_name: "notes.pdf".into(),
            source_path: PathBuf::from(r"C:\Users\demo\Downloads\notes.pdf"),
            destination_path: PathBuf::from(r"C:\Users\demo\Library\Math\notes.pdf"),
            sha256: "samehash".into(),
            status: ActionStatus::Undone,
            reason: "folder 'Math' moved to Recycle Bin".into(),
            rule_id: None,
            duplicate_of: None,
            undone: true,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\notes.pdf"),
                Some("samehash"),
                Some(1500),
                true,
            ),
            RestoredCheck::Process
        );
    }

    #[test]
    fn restored_check_skips_returned_to_numbered_copy() {
        let mut store = HistoryStore::default();
        let mut index = HashIndex::default();
        store.push(HistoryEntry {
            id: "evt-rev".into(),
            timestamp_ms: 5_000,
            file_name: "notes.pdf".into(),
            source_path: PathBuf::from(r"C:\Users\demo\Downloads\notes.pdf"),
            destination_path: PathBuf::from(r"C:\Users\demo\Library\School\notes.pdf"),
            sha256: "hash1".into(),
            status: ActionStatus::Undone,
            reason: "restored to Downloads".into(),
            rule_id: None,
            duplicate_of: None,
            undone: true,
            user_dropped: false,
            from_disk: false,
            returned_to: Some(PathBuf::from(r"C:\Users\demo\Downloads\notes (1).pdf")),
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\notes (1).pdf"),
                Some("hash1"),
                Some(6_000),
                true,
            ),
            RestoredCheck::Skip
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                Path::new(r"C:\Users\demo\Downloads\notes (1).pdf"),
                Some("different"),
                Some(4_000),
                true,
            ),
            RestoredCheck::Process
        );
    }

    #[test]
    fn manual_restore_marks_undone_leaves_copy_and_sorts_fresh_download() {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let school = tmp.path().join("Library").join("School");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&school).unwrap();
        let src = downloads.join("lecture.pdf");
        let dest = school.join("lecture.pdf");
        std::fs::write(&dest, b"lecture-bytes").unwrap();

        let mut store = HistoryStore::default();
        store.push(HistoryEntry {
            id: "evt-dry".into(),
            timestamp_ms: 8_000,
            file_name: "lecture.pdf".into(),
            source_path: src.clone(),
            destination_path: tmp.path().join("Library").join("Missing").join("lecture.pdf"),
            sha256: "h1".into(),
            status: ActionStatus::DryRun,
            reason: "preview".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });
        store.push(HistoryEntry {
            id: "evt-moved".into(),
            timestamp_ms: 5_000,
            file_name: "lecture.pdf".into(),
            source_path: src.clone(),
            destination_path: dest.clone(),
            sha256: "h1".into(),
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
        });
        let mut index = HashIndex::default();
        index.record("h1".into(), dest.clone());

        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, Some("h1"), Some(5_001), true),
            RestoredCheck::Process
        );

        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, Some("h1"), Some(4_000), true),
            RestoredCheck::Skip
        );
        let entry = store.entries.iter().find(|e| e.id == "evt-moved").unwrap();
        assert!(!entry.undone);
        let dest_key = normalized_path_key(&dest);
        assert!(index.matching_keys(|p| p == dest).contains(&dest_key));

        std::fs::rename(&dest, &src).unwrap();
        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, Some("h1"), Some(4_000), false),
            RestoredCheck::Skip
        );
        assert!(!store.entries.iter().find(|e| e.id == "evt-moved").unwrap().undone);
        assert!(index.matching_keys(|p| p == dest).contains(&dest_key));

        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, Some("h1"), Some(4_000), true),
            RestoredCheck::SkipRecorded
        );
        let entry = store.entries.iter().find(|e| e.id == "evt-moved").unwrap();
        assert!(entry.undone);
        assert_eq!(entry.status, ActionStatus::Undone);
        assert_eq!(entry.reason, "you moved it back");
        assert_eq!(entry.returned_to.as_ref(), Some(&src));
        assert!(entry.undone_at_ms.is_some());
        assert!(index.matching_keys(|p| p == dest).is_empty());
    }

    #[test]
    fn manual_restore_matches_large_unhashed_file_by_name_and_mtime() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("Downloads").join("clip (1).mp4");
        let missing_dest = tmp.path().join("Library").join("Not sure").join("clip (1).mp4");
        let mut store = HistoryStore::default();
        let mut index = HashIndex::default();
        store.push(HistoryEntry {
            id: "evt-big".into(),
            timestamp_ms: 9_000,
            file_name: "clip.mp4".into(),
            source_path: tmp.path().join("Downloads").join("clip.mp4"),
            destination_path: missing_dest,
            sha256: String::new(),
            status: ActionStatus::NeedsReview,
            reason: "too large".into(),
            rule_id: None,
            duplicate_of: None,
            undone: false,
            user_dropped: false,
            from_disk: false,
            returned_to: None,
            suggested_folders: Vec::new(),
            undone_at_ms: None,
        });

        let other = tmp.path().join("Downloads").join("other.mp4");
        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &other, None, Some(8_000), true),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, None, Some(9_001), true),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(&mut store, &mut index, &src, None, Some(9_000), true),
            RestoredCheck::SkipRecorded
        );
        let entry = store.find_mut("evt-big").unwrap();
        assert!(entry.undone);
        assert_eq!(entry.reason, "you moved it back");
        assert_eq!(entry.returned_to.as_ref(), Some(&src));
    }

    #[test]
    fn duplicate_with_existing_library_original_is_not_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let school = tmp.path().join("Library").join("School");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&school).unwrap();
        let orig_src = downloads.join("dup_lecture_A.pdf");
        let dup_other_name = downloads.join("dup_lecture_B.pdf");
        let dup_same_name_subdir = downloads.join("Sub").join("dup_lecture_A.pdf");
        let dest = school.join("dup_lecture_A.pdf");
        std::fs::write(&dest, b"same-bytes").unwrap();

        let mut store = HistoryStore::default();
        let mut index = HashIndex::default();
        store.push(HistoryEntry {
            id: "evt-orig".into(),
            timestamp_ms: 5_000,
            file_name: "dup_lecture_A.pdf".into(),
            source_path: orig_src,
            destination_path: dest,
            sha256: "samehash".into(),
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
        });

        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                &dup_other_name,
                Some("samehash"),
                Some(4_000),
                true,
            ),
            RestoredCheck::Process
        );
        assert_eq!(
            check_or_record_restored_file(
                &mut store,
                &mut index,
                &dup_same_name_subdir,
                Some("samehash"),
                Some(4_000),
                true,
            ),
            RestoredCheck::Process
        );
    }

    #[test]
    fn launched_from_autostart_only_matches_flag() {
        assert!(!launched_from_autostart(&["i-ligpit.exe".to_string()]));
        assert!(launched_from_autostart(&[
            "i-ligpit.exe".to_string(),
            "--autostart".to_string(),
        ]));
    }

    #[test]
    fn any_dir_returned_detects_recreated_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("Gone");
        assert!(!any_dir_returned(std::slice::from_ref(&gone)));
        std::fs::create_dir_all(&gone).unwrap();
        assert!(any_dir_returned(std::slice::from_ref(&gone)));
    }

    #[test]
    fn append_error_log_writes_single_line_and_rotates() {
        let tmp = tempfile::tempdir().unwrap();
        append_error_log(tmp.path(), "startup", "line1\nline2");
        let log_path = tmp.path().join("error.log");
        let contents = std::fs::read_to_string(&log_path).unwrap();
        assert!(contents.contains("[startup] line1 line2"));

        std::fs::write(&log_path, vec![b'x'; MAX_ERROR_LOG_BYTES as usize]).unwrap();
        append_error_log(tmp.path(), "panic", "rotated");
        assert!(tmp.path().join("error.log.old").exists());
        let after = std::fs::read_to_string(&log_path).unwrap();
        assert!(after.contains("[panic] rotated"));
    }
}
