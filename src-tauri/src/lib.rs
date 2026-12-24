pub mod classifier;
pub mod config;
pub mod duplicates;
pub mod error;
pub mod extractor;
pub mod history;
pub mod mascot;
pub mod mover;
pub mod watcher;

use config::{
    now_unix_ms, read_json_or_default, write_json_atomic, AppConfig, MascotMode, MascotPosition,
    PeekEdge, SubjectRule,
};
use duplicates::HashIndex;
use error::{AppError, AppResult};
use history::{ActionStatus, HistoryEntry, HistoryStore};
use mascot::{
    anchor_popover, clamp_to_work_areas, default_corner_position, detect_outer_peek_edge,
    patrol_next_x, peek_position, WorkRect, MASCOT_HEIGHT, MASCOT_WIDTH, POPOVER_HEIGHT,
    POPOVER_WIDTH,
};
use mover::{filter_dropped_paths, prepare_drop_batch};
use notify::RecommendedWatcher;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, DragDropEvent, Emitter, LogicalPosition, Manager, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_opener::OpenerExt;

#[derive(Debug, Clone, Serialize)]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub subject_folders: Vec<String>,
    pub history: Vec<HistoryEntry>,
    pub pending_review_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MascotUiState {
    pub enabled: bool,
    pub mode: MascotMode,
    pub peek_edge: PeekEdge,
    pub peek_expanded: bool,
    pub hidden_for_fullscreen: bool,
    pub sound_enabled: bool,
    pub reduced_motion: bool,
    pub paused: bool,
    pub dry_run: bool,
    pub pending_review_count: usize,
    pub patrol_dir: i32,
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
    patrol_pause_ticks: u8,
    hovering: bool,
    popover_open: bool,
    hidden_for_fullscreen: bool,
    programmatic_move: bool,
    last_user_move_ms: u64,
    settle_pending: bool,
}

impl Default for MascotRuntime {
    fn default() -> Self {
        Self {
            pos_x: 0,
            pos_y: 0,
            patrol_dir: -1,
            patrol_pause_ticks: 0,
            hovering: false,
            popover_open: false,
            hidden_for_fullscreen: false,
            programmatic_move: false,
            last_user_move_ms: 0,
            settle_pending: false,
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
    tray: Option<TrayControls>,
    mascot_rt: MascotRuntime,
    drop_in_flight: Arc<AtomicBool>,
}

pub struct ManagedState(Mutex<CoreState>);

impl CoreState {
    fn snapshot(&self) -> AppResult<AppSnapshot> {
        Ok(AppSnapshot {
            config: self.config.clone(),
            subject_folders: self.config.list_subject_folders()?,
            history: self.history.entries.clone(),
            pending_review_count: self.history.pending_review_count(),
        })
    }

    fn mascot_ui_state(&self) -> MascotUiState {
        MascotUiState {
            enabled: self.config.mascot.enabled,
            mode: self.config.mascot.mode,
            peek_edge: self.config.mascot.peek_edge,
            peek_expanded: self.mascot_rt.hovering || self.mascot_rt.popover_open,
            hidden_for_fullscreen: self.mascot_rt.hidden_for_fullscreen,
            sound_enabled: self.config.mascot.sound_enabled,
            reduced_motion: self.config.mascot.reduced_motion,
            paused: self.config.paused,
            dry_run: self.config.dry_run,
            pending_review_count: self.history.pending_review_count(),
            patrol_dir: self.mascot_rt.patrol_dir,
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
    let _ = app.emit("snapshelf://state-changed", snap);
    let _ = app.emit("snapshelf://mascot-state", mascot_ui);
}

fn apply_mascot_position(app: &AppHandle, x: i32, y: i32) {
    if let Some(window) = app.get_webview_window("mascot") {
        let managed = app.state::<ManagedState>();
        if let Ok(mut guard) = managed.0.lock() {
            guard.mascot_rt.programmatic_move = true;
            guard.mascot_rt.pos_x = x;
            guard.mascot_rt.pos_y = y;
        }
        let _ = window.set_position(LogicalPosition::new(x as f64, y as f64));
        if let Ok(mut guard) = managed.0.lock() {
            guard.mascot_rt.programmatic_move = false;
        }
    }
}

fn sync_mascot_visibility_and_pos(app: &AppHandle) {
    let areas = logical_work_areas(app);
    let (should_show, target_x, target_y, ui_state) = {
        let managed = app.state::<ManagedState>();
        let Ok(mut guard) = managed.0.lock() else {
            return;
        };
        let show = guard.config.mascot.enabled && !guard.mascot_rt.hidden_for_fullscreen;
        let expanded = guard.mascot_rt.hovering || guard.mascot_rt.popover_open;
        let base = guard.config.mascot.position.map(|p| (p.x, p.y));
        let (idx, (cx, cy)) = if let Some((bx, by)) = base {
            clamp_to_work_areas(bx, by, MASCOT_WIDTH, MASCOT_HEIGHT, &areas)
        } else if let Some(&first) = areas.first() {
            (0, default_corner_position(first, MASCOT_WIDTH, MASCOT_HEIGHT))
        } else {
            (0, (16, 16))
        };
        let (tx, ty) = if let Some(&rect) = areas.get(idx) {
            peek_position(
                rect,
                guard.config.mascot.peek_edge,
                cx,
                cy,
                MASCOT_WIDTH,
                MASCOT_HEIGHT,
                expanded,
            )
        } else {
            (cx, cy)
        };
        guard.mascot_rt.pos_x = tx;
        guard.mascot_rt.pos_y = ty;
        (show, tx, ty, guard.mascot_ui_state())
    };

    if let Some(window) = app.get_webview_window("mascot") {
        if should_show {
            apply_mascot_position(app, target_x, target_y);
            let _ = window.show();
        } else {
            let _ = window.hide();
        }
    }
    let _ = app.emit("snapshelf://mascot-state", &ui_state);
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

fn show_main_window(app: &AppHandle, view: Option<&str>) {
    hide_popover_window(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if let Some(target_view) = view {
        let _ = app.emit("snapshelf://navigate-view", target_view);
    }
}

fn toggle_popover_internal(app: &AppHandle) {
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
            let (i, (cx, cy)) = clamp_to_work_areas(
                guard.mascot_rt.pos_x,
                guard.mascot_rt.pos_y,
                MASCOT_WIDTH,
                MASCOT_HEIGHT,
                &areas,
            );
            (false, cx, cy, guard.config.mascot.peek_edge, i)
        }
    };

    if was_open {
        let _ = pop.hide();
        sync_mascot_visibility_and_pos(app);
        return;
    }

    sync_mascot_visibility_and_pos(app);
    let (px, py) = if let Some(&wa) = areas.get(idx) {
        anchor_popover(
            WorkRect {
                x: mascot_x,
                y: mascot_y,
                width: MASCOT_WIDTH,
                height: MASCOT_HEIGHT,
            },
            POPOVER_WIDTH,
            POPOVER_HEIGHT,
            wa,
            edge,
        )
    } else {
        (16, 16)
    };
    let _ = pop.set_position(LogicalPosition::new(px as f64, py as f64));
    let _ = pop.show();
    let _ = pop.set_focus();
}

fn run_scan(app: &AppHandle) -> AppResult<AppSnapshot> {
    let managed = app.state::<ManagedState>();
    let mut guard = managed
        .0
        .lock()
        .map_err(|_| AppError::StateLock("Internal state lock poisoned".to_string()))?;
    if guard.config.paused {
        return guard.snapshot();
    }
    let watched = guard.config.watched_dirs.clone();
    let mut new_entries = Vec::new();
    for dir in watched {
        for file in watcher::list_candidate_files(&dir)? {
            let CoreState {
                config,
                hash_index,
                history,
                ..
            } = &mut *guard;
            match mover::process_file_with(&file, config, hash_index, history, || {
                extractor::extract_text_for_file(&file)
            }) {
                Ok(Some(entry)) => new_entries.push(entry),
                Ok(None) => {}
                Err(err) => {
                    let _ = app.emit("snapshelf://error", err);
                }
            }
        }
    }
    if !new_entries.is_empty() {
        guard.persist_runtime()?;
        for entry in &new_entries {
            let _ = app.emit("snapshelf://activity", entry);
            if entry.status == ActionStatus::NeedsReview {
                let _ = app.emit("snapshelf://needs-review", entry);
            }
        }
    }
    let snap = guard.snapshot()?;
    let mascot_ui = guard.mascot_ui_state();
    drop(guard);
    broadcast_state(app, &snap, &mascot_ui);
    Ok(snap)
}

fn run_drop_batch(app: AppHandle, raw_paths: Vec<PathBuf>) {
    let in_flight = {
        let managed = app.state::<ManagedState>();
        let Ok(guard) = managed.0.lock() else {
            return;
        };
        guard.drop_in_flight.clone()
    };

    if in_flight.swap(true, Ordering::SeqCst) {
        let _ = app.emit(
            "snapshelf://error",
            AppError::StateLock("Snappy is still sorting the previous drop. Try again in a moment.".to_string()),
        );
        return;
    }

    thread::spawn(move || {
        let _ = app.emit("snapshelf://mascot-scanning", true);

        let (accepted, mut summary, rules_snapshot) = {
            let managed = app.state::<ManagedState>();
            let Ok(guard) = managed.0.lock() else {
                in_flight.store(false, Ordering::SeqCst);
                let _ = app.emit("snapshelf://mascot-scanning", false);
                return;
            };
            let (acc, sum) = filter_dropped_paths(&raw_paths, &guard.config);
            (acc, sum, guard.config.rules.clone())
        };

        let prepared = prepare_drop_batch(&accepted, &rules_snapshot, extractor::extract_text_for_file);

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
                    let extracted = item.extracted_text;
                    let CoreState {
                        config,
                        hash_index,
                        history,
                        ..
                    } = &mut *guard;
                    match mover::process_dropped_file_with(
                        &item.src,
                        config,
                        hash_index,
                        history,
                        item.sha256,
                        || extracted,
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
                snap_out = guard.snapshot().ok();
                mascot_ui_out = Some(guard.mascot_ui_state());
            }
        }

        if let Some(err) = persist_err {
            let _ = app.emit("snapshelf://error", err);
        }
        if let Some(entry) = new_entries.last() {
            let _ = app.emit("snapshelf://activity", entry);
            if new_entries.iter().any(|e| e.status == ActionStatus::NeedsReview) {
                let _ = app.emit("snapshelf://needs-review", entry);
            }
        }
        if let (Some(snap), Some(mui)) = (snap_out, mascot_ui_out) {
            broadcast_state(&app, &snap, &mui);
        }
        let _ = app.emit("snapshelf://drop-batch-result", &summary);
        let _ = app.emit("snapshelf://mascot-scanning", false);
        in_flight.store(false, Ordering::SeqCst);
    });
}

fn build_mascot_context_menu(app: &AppHandle, state: &CoreState) -> tauri::Result<Menu<Wry>> {
    let open_item = MenuItem::with_id(app, "m_open", "Open full SnapShelf", true, None::<&str>)?;
    let scan_item = MenuItem::with_id(app, "m_scan", "Scan now", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let patrol_item = CheckMenuItem::with_id(
        app,
        "m_patrol",
        "Patrol taskbar edge",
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
    let hide_item = MenuItem::with_id(app, "m_hide", "Hide Snappy", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &open_item,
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
            let handle = app.clone();
            thread::spawn(move || {
                if let Err(err) = run_scan(&handle) {
                    let _ = handle.emit("snapshelf://error", err);
                }
            });
        }
        "pause" | "m_pause" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.paused = !guard.config.paused;
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot().ok().map(|s| (s, guard.mascot_ui_state()))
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
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot().ok().map(|s| (s, guard.mascot_ui_state()))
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
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.sync_tray();
                    guard.snapshot().ok().map(|s| (s, guard.mascot_ui_state()))
                })
            };
            hide_popover_window(app);
            sync_mascot_visibility_and_pos(app);
            if let Some((snap, mui)) = result {
                broadcast_state(app, &snap, &mui);
            }
        }
        "m_patrol" => {
            let result = {
                let managed = app.state::<ManagedState>();
                managed.0.lock().ok().and_then(|mut guard| {
                    guard.config.mascot.mode = if guard.config.mascot.mode == MascotMode::Patrol {
                        MascotMode::Stand
                    } else {
                        guard.config.mascot.peek_edge = PeekEdge::None;
                        MascotMode::Patrol
                    };
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.snapshot().ok().map(|s| (s, guard.mascot_ui_state()))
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
fn get_state(state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    lock_state(&state)?.snapshot()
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
        guard.persist_config()?;
        guard.sync_tray();
        (guard.snapshot()?, guard.mascot_ui_state())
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
        (guard.snapshot()?, guard.mascot_ui_state())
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
            if m == MascotMode::Patrol {
                guard.config.mascot.peek_edge = PeekEdge::None;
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
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    if !mui.enabled {
        hide_popover_window(&app);
    }
    sync_mascot_visibility_and_pos(&app);
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn set_mascot_hover(hovering: bool, app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let changed = {
        let mut guard = lock_state(&state)?;
        let prev = guard.mascot_rt.hovering;
        guard.mascot_rt.hovering = hovering;
        prev != hovering && guard.config.mascot.peek_edge != PeekEdge::None
    };
    if changed {
        sync_mascot_visibility_and_pos(&app);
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

#[tauri::command]
fn open_destination_root(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let root = {
        let guard = lock_state(&state)?;
        guard.config.ensure_system_dirs()?;
        guard.config.destination_root.clone()
    };
    app.opener()
        .open_path(root.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| AppError::Io(format!("Unable to open SnapShelf folder: {e}")))
}

#[tauri::command]
fn open_mascot_menu(app: AppHandle, state: State<'_, ManagedState>) -> AppResult<()> {
    let menu = {
        let guard = lock_state(&state)?;
        build_mascot_context_menu(&app, &guard)
            .map_err(|e| AppError::Io(format!("Build Snappy menu: {e}")))?
    };
    if let Some(window) = app.get_webview_window("mascot") {
        let _ = window.popup_menu(&menu);
    }
    Ok(())
}

#[tauri::command]
fn add_rule(
    rule: SubjectRule,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let added = guard.config.add_rule(rule)?;
        guard.config.create_subject_folder(&added.folder)?;
        guard.persist_config()?;
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn update_rule(
    rule: SubjectRule,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        let updated = guard.config.update_rule(rule)?;
        guard.config.create_subject_folder(&updated.folder)?;
        guard.persist_config()?;
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn delete_rule(
    rule_id: String,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let mut guard = lock_state(&state)?;
        guard.config.delete_rule(&rule_id)?;
        guard.persist_config()?;
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn create_subject_folder(
    name: String,
    app: AppHandle,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let (snap, mui) = {
        let guard = lock_state(&state)?;
        guard.config.create_subject_folder(&name)?;
        (guard.snapshot()?, guard.mascot_ui_state())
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
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn assign_not_sure_file(
    entry_id: String,
    folder_name: String,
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
        mover::assign_not_sure_file(&entry_id, &folder_name, config, hash_index, history)?;
        guard.persist_runtime()?;
        (guard.snapshot()?, guard.mascot_ui_state())
    };
    broadcast_state(&app, &snap, &mui);
    Ok(snap)
}

#[tauri::command]
fn scan_now(app: AppHandle) -> AppResult<AppSnapshot> {
    run_scan(&app)
}

fn default_paths(app: &AppHandle) -> (Vec<PathBuf>, PathBuf, PathBuf) {
    let mut watched = Vec::new();
    if let Ok(dl) = app.path().download_dir() {
        watched.push(dl);
    }
    if let Ok(pic) = app.path().picture_dir() {
        let shots = pic.join("Screenshots");
        if shots.is_dir() {
            watched.push(shots);
        }
    }
    let dest = app
        .path()
        .document_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("SnapShelf");
    let data_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| dest.join(".snapshelf"));
    (watched, dest, data_dir)
}

fn build_tray(
    app: &AppHandle,
    paused: bool,
    dry_run: bool,
    mascot_enabled: bool,
) -> tauri::Result<TrayControls> {
    let open_item = MenuItem::with_id(app, "open", "Open SnapShelf", true, None::<&str>)?;
    let scan_item = MenuItem::with_id(app, "scan", "Scan now", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let mascot_item =
        CheckMenuItem::with_id(app, "mascot_toggle", "Show Snappy", true, mascot_enabled, None::<&str>)?;
    let pause_item = CheckMenuItem::with_id(app, "pause", "Pause sorting", true, paused, None::<&str>)?;
    let dry_run_item =
        CheckMenuItem::with_id(app, "dry_run", "Dry-run preview", true, dry_run, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit SnapShelf", true, None::<&str>)?;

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
        .tooltip("SnapShelf — On-device file sorter")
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

fn spawn_file_processor(app: AppHandle, rx: mpsc::Receiver<PathBuf>) {
    thread::spawn(move || {
        while let Ok(path) = rx.recv() {
            match watcher::wait_until_stable(&path, 8, Duration::from_millis(250)) {
                Ok(()) => {}
                Err(AppError::FileNotFound(_)) => continue,
                Err(err) => {
                    let _ = app.emit("snapshelf://error", err);
                    continue;
                }
            }
            let result = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    let _ = app.emit(
                        "snapshelf://error",
                        AppError::StateLock("Internal state lock poisoned".to_string()),
                    );
                    continue;
                };
                if guard.config.paused {
                    continue;
                }
                let CoreState {
                    config,
                    hash_index,
                    history,
                    ..
                } = &mut *guard;
                match mover::process_file_with(&path, config, hash_index, history, || {
                    extractor::extract_text_for_file(&path)
                }) {
                    Ok(Some(entry)) => {
                        if let Err(err) = guard.persist_runtime() {
                            let _ = app.emit("snapshelf://error", err);
                        }
                        guard
                            .snapshot()
                            .ok()
                            .map(|s| (entry, s, guard.mascot_ui_state()))
                    }
                    Ok(None) => None,
                    Err(err) => {
                        let _ = app.emit("snapshelf://error", err);
                        None
                    }
                }
            };
            if let Some((entry, snap, mui)) = result {
                let _ = app.emit("snapshelf://activity", &entry);
                if entry.status == ActionStatus::NeedsReview {
                    let _ = app.emit("snapshelf://needs-review", &entry);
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
            thread::sleep(Duration::from_millis(50));
            tick = tick.wrapping_add(1);

            let areas = logical_work_areas(&app);

            // 1. Settle user drags into work-area clamp or outer Edge-Peek
            let settled_move = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    continue;
                };
                if guard.mascot_rt.settle_pending
                    && now_unix_ms().saturating_sub(guard.mascot_rt.last_user_move_ms) >= 240
                {
                    guard.mascot_rt.settle_pending = false;
                    let raw_x = guard.mascot_rt.pos_x;
                    let raw_y = guard.mascot_rt.pos_y;
                    let (idx, (cx, cy)) =
                        clamp_to_work_areas(raw_x, raw_y, MASCOT_WIDTH, MASCOT_HEIGHT, &areas);
                    let edge = if guard.config.mascot.mode == MascotMode::Patrol {
                        PeekEdge::None
                    } else {
                        detect_outer_peek_edge(cx, cy, MASCOT_WIDTH, MASCOT_HEIGHT, idx, &areas)
                    };
                    guard.config.mascot.peek_edge = edge;
                    guard.config.mascot.position = Some(MascotPosition { x: cx, y: cy });
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("snapshelf://error", err);
                    }
                    true
                } else {
                    false
                }
            };
            if settled_move {
                sync_mascot_visibility_and_pos(&app);
                continue;
            }

            // 2. Fullscreen courtesy check (~1.5s)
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

            // 3. Taskbar-floor Patrol step (only when actively patrolling and unobstructed)
            let patrol_step = {
                let managed = app.state::<ManagedState>();
                let Ok(mut guard) = managed.0.lock() else {
                    continue;
                };
                let can_patrol = guard.config.mascot.enabled
                    && guard.config.mascot.mode == MascotMode::Patrol
                    && guard.config.mascot.peek_edge == PeekEdge::None
                    && !guard.config.paused
                    && !guard.config.mascot.reduced_motion
                    && !guard.mascot_rt.hidden_for_fullscreen
                    && !guard.mascot_rt.hovering
                    && !guard.mascot_rt.popover_open
                    && !guard.mascot_rt.settle_pending;
                if !can_patrol {
                    None
                } else if guard.mascot_rt.patrol_pause_ticks > 0 {
                    guard.mascot_rt.patrol_pause_ticks -= 1;
                    None
                } else {
                    let (idx, (cx, _)) = clamp_to_work_areas(
                        guard.mascot_rt.pos_x,
                        guard.mascot_rt.pos_y,
                        MASCOT_WIDTH,
                        MASCOT_HEIGHT,
                        &areas,
                    );
                    if let Some(&wa) = areas.get(idx) {
                        let (_, floor_y) = default_corner_position(wa, MASCOT_WIDTH, MASCOT_HEIGHT);
                        let (next_x, next_dir) =
                            patrol_next_x(cx, guard.mascot_rt.patrol_dir, MASCOT_WIDTH, wa);
                        let dir_changed = next_dir != guard.mascot_rt.patrol_dir;
                        if dir_changed {
                            guard.mascot_rt.patrol_pause_ticks = 48;
                        }
                        guard.mascot_rt.patrol_dir = next_dir;
                        guard.config.mascot.position = Some(MascotPosition {
                            x: next_x,
                            y: floor_y,
                        });
                        Some((
                            next_x,
                            floor_y,
                            if dir_changed {
                                Some(guard.mascot_ui_state())
                            } else {
                                None
                            },
                        ))
                    } else {
                        None
                    }
                }
            };
            if let Some((nx, ny, maybe_ui)) = patrol_step {
                apply_mascot_position(&app, nx, ny);
                if let Some(ui) = maybe_ui {
                    let _ = app.emit("snapshelf://mascot-state", &ui);
                }
            }
        }
    });
}

fn create_companion_windows(app: &AppHandle) -> tauri::Result<()> {
    let _mascot = WebviewWindowBuilder::new(app, "mascot", WebviewUrl::App("mascot.html".into()))
        .title("Snappy")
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
            .title("Snappy Helper")
            .inner_size(POPOVER_WIDTH as f64, POPOVER_HEIGHT as f64)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .visible(false)
            .build()?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            let label = window.label();
            let app = window.app_handle();
            match (label, event) {
                ("main", WindowEvent::CloseRequested { api, .. }) => {
                    let _ = window.hide();
                    api.prevent_close();
                }
                ("popover", WindowEvent::Focused(false)) => {
                    hide_popover_window(app);
                }
                ("mascot", WindowEvent::DragDrop(drop_event)) => match drop_event {
                    DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
                        let _ = app.emit("snapshelf://mascot-drop-hover", true);
                    }
                    DragDropEvent::Leave => {
                        let _ = app.emit("snapshelf://mascot-drop-hover", false);
                    }
                    DragDropEvent::Drop { paths, .. } => {
                        let _ = app.emit("snapshelf://mascot-drop-hover", false);
                        run_drop_batch(app.clone(), paths.clone());
                    }
                    _ => {}
                },
                ("mascot", WindowEvent::Moved(pos)) => {
                    let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
                    let lx = (pos.x as f64 / scale).round() as i32;
                    let ly = (pos.y as f64 / scale).round() as i32;
                    let managed = app.state::<ManagedState>();
                    if let Ok(mut guard) = managed.0.lock()
                        && !guard.mascot_rt.programmatic_move
                    {
                        guard.mascot_rt.pos_x = lx;
                        guard.mascot_rt.pos_y = ly;
                        guard.mascot_rt.last_user_move_ms = now_unix_ms();
                        guard.mascot_rt.settle_pending = true;
                        guard.config.mascot.peek_edge = PeekEdge::None;
                    }
                }
                _ => {}
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let (default_watched, default_dest, data_dir) = default_paths(&handle);
            let config_path = data_dir.join("config.json");
            let hash_index_path = data_dir.join("hashes.json");
            let history_path = data_dir.join("history.json");

            let mut config = read_json_or_default(&config_path, || {
                AppConfig::with_defaults(default_watched, default_dest)
            })?;
            let show_main_on_boot = !config.first_run_completed;
            if config.mascot.mode == MascotMode::Patrol {
                config.mascot.peek_edge = PeekEdge::None;
            }
            if show_main_on_boot {
                config.first_run_completed = true;
                write_json_atomic(&config_path, &config)?;
            } else if !config_path.exists() {
                write_json_atomic(&config_path, &config)?;
            }

            let hash_index = HashIndex::load(&hash_index_path)?;
            let history = HistoryStore::load(&history_path)?;

            let tray = build_tray(
                &handle,
                config.paused,
                config.dry_run,
                config.mascot.enabled,
            )
            .ok();
            let (tx, rx) = mpsc::channel();
            let active_watcher = match watcher::start_watcher(&config.watched_dirs, tx) {
                Ok(w) => Some(w),
                Err(err) => {
                    let _ = handle.emit("snapshelf://error", err);
                    None
                }
            };

            app.manage(ManagedState(Mutex::new(CoreState {
                config_path,
                hash_index_path,
                history_path,
                config,
                hash_index,
                history,
                _watcher: active_watcher,
                tray,
                mascot_rt: MascotRuntime::default(),
                drop_in_flight: Arc::new(AtomicBool::new(false)),
            })));

            if let Err(err) = create_companion_windows(&handle) {
                let _ = handle.emit("snapshelf://error", AppError::Io(err.to_string()));
            }
            sync_mascot_visibility_and_pos(&handle);

            if show_main_on_boot {
                show_main_window(&handle, None);
            }

            spawn_file_processor(handle.clone(), rx);
            spawn_mascot_supervisor(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_mascot_state,
            set_dry_run,
            set_paused,
            set_mascot_settings,
            set_mascot_hover,
            toggle_popover,
            hide_popover,
            open_main_window,
            open_destination_root,
            open_mascot_menu,
            add_rule,
            update_rule,
            delete_rule,
            create_subject_folder,
            undo_move,
            assign_not_sure_file,
            scan_now
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
