export type ActionStatus =
  | "dry_run"
  | "moved"
  | "duplicate"
  | "needs_review"
  | "undone";

export type MascotMode = "stand" | "patrol";

export type PeekEdge = "none" | "top" | "left" | "right";

export type PetState =
  | "idle"
  | "walking"
  | "sitting"
  | "dragged"
  | "falling"
  | "landing";

export interface MascotPosition {
  x: number;
  y: number;
}

export interface MascotConfig {
  schema_version?: number;
  enabled: boolean;
  mode: MascotMode;
  peek_edge: PeekEdge;
  position: MascotPosition | null;
  auto_hide_fullscreen: boolean;
  sound_enabled: boolean;
  reduced_motion: boolean;
}

export interface MascotUiState {
  enabled: boolean;
  mode: MascotMode;
  peek_edge: PeekEdge;
  peek_expanded: boolean;
  hidden_for_fullscreen: boolean;
  hidden_for_main_window?: boolean;
  sound_enabled: boolean;
  reduced_motion: boolean;
  paused: boolean;
  dry_run: boolean;
  pending_review_count: number;
  patrol_dir: number;
  is_walking: boolean;
  pet_state: PetState;
}

export interface DropBatchSummary {
  processed: number;
  moved: number;
  needs_review: number;
  duplicate: number;
  dry_run: number;
  skipped_folders: number;
  skipped_over_limit: number;
  skipped_invalid: number;
  errors: string[];
}

export interface SubjectRule {
  id: string;
  name: string;
  folder: string;
  keywords: string[];
  extensions: string[];
  enabled: boolean;
}

export interface RulePreviewResult {
  matched: boolean;
  folder: string | null;
  rule_name: string | null;
  reason: string;
}

export interface AppConfig {
  watched_dirs: string[];
  destination_root: string;
  dry_run: boolean;
  paused: boolean;
  rules: SubjectRule[];
  mascot: MascotConfig;
  first_run_completed: boolean;
  tutorial_completed: boolean;
  shortcut_enabled: boolean;
  sidebar_collapsed?: boolean;
  rail_collapsed?: boolean;
  previous_destination_roots?: string[];
}

export interface ScanProgress {
  active: boolean;
  kind: string;
  current: number;
  total: number;
  remaining: number;
  batch_number: number;
  paused: boolean;
  auto_continue: boolean;
  current_file: string | null;
  source_label?: string | null;
  moved: number;
  needs_review: number;
  duplicate: number;
  dry_run: number;
  cancelled: boolean;
  done: boolean;
}

export interface HistoryEntry {
  id: string;
  timestamp_ms: number;
  file_name: string;
  source_path: string;
  returned_to?: string;
  destination_path: string;
  sha256: string;
  status: ActionStatus;
  reason: string;
  rule_id: string | null;
  duplicate_of: string | null;
  undone: boolean;
  undone_at_ms?: number | null;
  user_dropped?: boolean;
  from_disk?: boolean;
  suggested_folders?: string[];
}

export interface AppSnapshot {
  snapshot_seq?: number;
  config: AppConfig;
  subject_folders: string[];
  history: HistoryEntry[];
  pending_review_count: number;
  shortcut_label: string;
  shortcut_status: string | null;
  autostart_enabled: boolean;
  default_download_dir?: string | null;
  startup_warning?: string | null;
  missing_watched_dirs?: string[];
  lost_undone_ids?: string[];
}

export interface SubjectFolderInfo {
  name: string;
  file_count: number;
  folder_count: number;
}

export interface ReverseAllInfo {
  file_count: number;
  folder_count: number;
  downloads_dir: string;
}

export interface RestoreCommandResult {
  snapshot: AppSnapshot;
  moved: number;
  errors: string[];
  removed_folder: boolean;
}

export interface BatchAssignItem {
  entry_id: string;
  file_name: string | null;
}

export interface BatchAssignResult {
  snapshot: AppSnapshot;
  moved: number;
  moved_ids: string[];
  errors: string[];
}

export interface BatchUndoResult {
  snapshot: AppSnapshot;
  undone: number;
  errors: string[];
}

export interface AppErrorPayload {
  kind: string;
  message: string;
}

export function formatIpcError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object" && "message" in err && typeof err.message === "string") {
    return err.message;
  }
  return "Something went wrong. Check folder permissions and try again.";
}

export function ipcErrorKind(err: unknown): string | null {
  if (err && typeof err === "object" && "kind" in err && typeof err.kind === "string") {
    return err.kind;
  }
  return null;
}
