pub mod classifier;
pub mod config;
pub mod duplicates;
pub mod error;
pub mod extractor;
pub mod history;
pub mod mover;
pub mod watcher;

use config::{read_json_or_default, write_json_atomic, AppConfig, SubjectRule};
use duplicates::HashIndex;
use error::{AppError, AppResult};
use history::{ActionStatus, HistoryEntry, HistoryStore};
use notify::RecommendedWatcher;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, Wry};

#[derive(Debug, Clone, Serialize)]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub subject_folders: Vec<String>,
    pub history: Vec<HistoryEntry>,
    pub pending_review_count: usize,
}

struct TrayControls {
    pause_item: CheckMenuItem<Wry>,
    dry_run_item: CheckMenuItem<Wry>,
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
    let _ = app.emit("snapshelf://state-changed", &snap);
    Ok(snap)
}

#[tauri::command]
fn get_state(state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    lock_state(&state)?.snapshot()
}

#[tauri::command]
fn set_dry_run(enabled: bool, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    guard.config.dry_run = enabled;
    guard.persist_config()?;
    guard.sync_tray();
    guard.snapshot()
}

#[tauri::command]
fn set_paused(paused: bool, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    guard.config.paused = paused;
    guard.persist_config()?;
    guard.sync_tray();
    guard.snapshot()
}

#[tauri::command]
fn add_rule(rule: SubjectRule, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    let added = guard.config.add_rule(rule)?;
    guard.config.create_subject_folder(&added.folder)?;
    guard.persist_config()?;
    guard.snapshot()
}

#[tauri::command]
fn update_rule(rule: SubjectRule, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    let updated = guard.config.update_rule(rule)?;
    guard.config.create_subject_folder(&updated.folder)?;
    guard.persist_config()?;
    guard.snapshot()
}

#[tauri::command]
fn delete_rule(rule_id: String, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    guard.config.delete_rule(&rule_id)?;
    guard.persist_config()?;
    guard.snapshot()
}

#[tauri::command]
fn create_subject_folder(name: String, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let guard = lock_state(&state)?;
    guard.config.create_subject_folder(&name)?;
    guard.snapshot()
}

#[tauri::command]
fn undo_move(entry_id: String, state: State<'_, ManagedState>) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    let CoreState {
        config,
        hash_index,
        history,
        ..
    } = &mut *guard;
    mover::undo_entry(&entry_id, config, hash_index, history)?;
    guard.persist_runtime()?;
    guard.snapshot()
}

#[tauri::command]
fn assign_not_sure_file(
    entry_id: String,
    folder_name: String,
    state: State<'_, ManagedState>,
) -> AppResult<AppSnapshot> {
    let mut guard = lock_state(&state)?;
    let CoreState {
        config,
        hash_index,
        history,
        ..
    } = &mut *guard;
    mover::assign_not_sure_file(&entry_id, &folder_name, config, hash_index, history)?;
    guard.persist_runtime()?;
    guard.snapshot()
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

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &AppHandle, paused: bool, dry_run: bool) -> tauri::Result<TrayControls> {
    let open_item = MenuItem::with_id(app, "open", "Open SnapShelf", true, None::<&str>)?;
    let scan_item = MenuItem::with_id(app, "scan", "Scan now", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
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
                show_main_window(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main_window(app),
            "scan" => {
                let handle = app.clone();
                thread::spawn(move || {
                    if let Err(err) = run_scan(&handle) {
                        let _ = handle.emit("snapshelf://error", err);
                    }
                });
            }
            "pause" => {
                let managed = app.state::<ManagedState>();
                if let Ok(mut guard) = managed.0.lock() {
                    guard.config.paused = !guard.config.paused;
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.sync_tray();
                    if let Ok(snap) = guard.snapshot() {
                        let _ = app.emit("snapshelf://state-changed", &snap);
                    }
                }
            }
            "dry_run" => {
                let managed = app.state::<ManagedState>();
                if let Ok(mut guard) = managed.0.lock() {
                    guard.config.dry_run = !guard.config.dry_run;
                    if let Err(err) = guard.persist_config() {
                        let _ = app.emit("snapshelf://error", err);
                    }
                    guard.sync_tray();
                    if let Ok(snap) = guard.snapshot() {
                        let _ = app.emit("snapshelf://state-changed", &snap);
                    }
                }
            }
            "quit" => app.exit(0),
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let _ = builder.build(app)?;
    Ok(TrayControls {
        pause_item,
        dry_run_item,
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
                    let _ = app.emit("snapshelf://activity", &entry);
                    if entry.status == ActionStatus::NeedsReview {
                        let _ = app.emit("snapshelf://needs-review", &entry);
                    }
                    if let Ok(snap) = guard.snapshot() {
                        let _ = app.emit("snapshelf://state-changed", &snap);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = app.emit("snapshelf://error", err);
                }
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let (default_watched, default_dest, data_dir) = default_paths(&handle);
            let config_path = data_dir.join("config.json");
            let hash_index_path = data_dir.join("hashes.json");
            let history_path = data_dir.join("history.json");

            let config = read_json_or_default(&config_path, || {
                AppConfig::with_defaults(default_watched, default_dest)
            })?;
            let hash_index = HashIndex::load(&hash_index_path)?;
            let history = HistoryStore::load(&history_path)?;
            if !config_path.exists() {
                write_json_atomic(&config_path, &config)?;
            }

            let tray = build_tray(&handle, config.paused, config.dry_run).ok();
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
            })));
            spawn_file_processor(handle, rx);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_dry_run,
            set_paused,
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
