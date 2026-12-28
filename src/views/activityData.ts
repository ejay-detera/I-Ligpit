import { AppSnapshot, HistoryEntry, ScanProgress } from "../types";
import { extractFolderLabel } from "./viewUtils";

export type HeroState =
  | { kind: "loading"; title: string; sub: string | null }
  | { kind: "paused"; title: string; sub: string }
  | { kind: "missing"; title: string; sub: string }
  | { kind: "no-folder"; title: string; sub: string }
  | { kind: "scanning"; title: string; sub: string | null }
  | { kind: "dry-run"; title: string; sub: string }
  | { kind: "watching"; title: string; sub: string };

export function heroState(
  snapshot: AppSnapshot | null,
  scanProgress: ScanProgress | null,
): HeroState {
  if (!snapshot) {
    return { kind: "loading", title: "Loading I-Ligpit", sub: null };
  }
  if (snapshot.config.paused) {
    return {
      kind: "paused",
      title: "Sorting is paused",
      sub: "New files stay where they are. Default folder: Downloads.",
    };
  }
  const missing = snapshot.missing_watched_dirs ?? [];
  if (missing.length > 0) {
    return {
      kind: "missing",
      title:
        missing.length === 1 ? "A watched folder is missing" : `${missing.length} watched folders are missing`,
      sub: missing.join(", "),
    };
  }
  const watchedCount = snapshot.config.watched_dirs.length;
  if (watchedCount === 0) {
    return {
      kind: "no-folder",
      title: "No folder is being watched",
      sub: "Add a folder so Iggy can sort new files.",
    };
  }
  if (scanProgress?.active) {
    const title = scanProgress.paused
      ? "Scan paused"
      : scanProgress.total > 0
        ? `Scanning ${scanProgress.current} of ${scanProgress.total}`
        : "Scanning files...";
    return {
      kind: "scanning",
      title,
      sub: scanProgress.source_label ? `Source: ${scanProgress.source_label}` : null,
    };
  }
  if (snapshot.config.dry_run) {
    return {
      kind: "dry-run",
      title: "Preview mode is on",
      sub: "Iggy shows proposed moves. No files are moved.",
    };
  }
  return {
    kind: "watching",
    title: `Iggy is watching ${watchedCount} ${watchedCount === 1 ? "folder" : "folders"}`,
    sub: "Files stay on this PC.",
  };
}

export function pickFolders(
  history: HistoryEntry[],
  subjectFolders: string[],
  destRoot: string,
): string[] {
  const canonicalByLower = new Map<string, string>();
  for (const folder of subjectFolders) {
    const lower = folder.trim().toLowerCase();
    if (!lower || lower === "not sure" || lower === "_duplicates") continue;
    if (!canonicalByLower.has(lower)) {
      canonicalByLower.set(lower, folder);
    }
  }

  const picked: string[] = [];
  const seen = new Set<string>();

  for (const entry of history) {
    if (entry.status !== "moved" || entry.undone) continue;
    const label = extractFolderLabel(entry.destination_path, destRoot);
    const firstSeg = label.split(/[\\/]/)[0]?.trim() ?? "";
    const lower = firstSeg.toLowerCase();
    if (!lower || lower === "not sure" || lower === "_duplicates") continue;
    const canonical = canonicalByLower.get(lower);
    if (!canonical || seen.has(lower)) continue;
    seen.add(lower);
    picked.push(canonical);
    if (picked.length === 4) return picked;
  }

  for (const folder of subjectFolders) {
    const lower = folder.trim().toLowerCase();
    if (!lower || lower === "not sure" || lower === "_duplicates" || seen.has(lower)) {
      continue;
    }
    seen.add(lower);
    picked.push(folder);
    if (picked.length === 4) break;
  }

  return picked;
}

export interface ActivityRowItem {
  key: string;
  kind: "entry" | "undo";
  timestampMs: number;
  entry: HistoryEntry;
}

export function buildActivityRows(
  entries: HistoryEntry[],
  includeUndoEvents: boolean,
): ActivityRowItem[] {
  const rows: ActivityRowItem[] = [];
  for (const entry of entries) {
    rows.push({
      key: entry.id,
      kind: "entry",
      timestampMs: entry.timestamp_ms,
      entry,
    });
    if (
      includeUndoEvents &&
      (entry.undone || entry.status === "undone") &&
      entry.undone_at_ms != null
    ) {
      rows.push({
        key: `${entry.id}:undo`,
        kind: "undo",
        timestampMs: entry.undone_at_ms,
        entry,
      });
    }
  }
  rows.sort((a, b) => {
    if (b.timestampMs !== a.timestampMs) return b.timestampMs - a.timestampMs;
    if (a.kind !== b.kind) return a.kind === "undo" ? -1 : 1;
    return 0;
  });
  return rows;
}
