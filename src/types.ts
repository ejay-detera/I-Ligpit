export type ActionStatus =
  | "dry_run"
  | "moved"
  | "duplicate"
  | "needs_review"
  | "undone";

export interface SubjectRule {
  id: string;
  name: string;
  folder: string;
  keywords: string[];
  extensions: string[];
  enabled: boolean;
}

export interface AppConfig {
  watched_dirs: string[];
  destination_root: string;
  dry_run: boolean;
  paused: boolean;
  rules: SubjectRule[];
}

export interface HistoryEntry {
  id: string;
  timestamp_ms: number;
  file_name: string;
  source_path: string;
  destination_path: string;
  sha256: string;
  status: ActionStatus;
  reason: string;
  rule_id: string | null;
  duplicate_of: string | null;
  undone: boolean;
}

export interface AppSnapshot {
  config: AppConfig;
  subject_folders: string[];
  history: HistoryEntry[];
  pending_review_count: number;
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
