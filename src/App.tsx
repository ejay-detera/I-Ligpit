import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  BrandMark,
  IconAlert,
  IconCheck,
  IconClose,
  IconCopy,
  IconFolder,
  IconMinus,
  IconPause,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconUndo,
} from "./components/Icons";
import { playSnappySound } from "./mascot/snappySound";
import {
  AppErrorPayload,
  AppSnapshot,
  BatchAssignResult,
  formatIpcError,
  HistoryEntry,
  RestoreCommandResult,
  ReverseAllInfo,
  RulePreviewResult,
  ScanProgress,
  SubjectFolderInfo,
  SubjectRule,
} from "./types";
import "./App.css";

type View = "activity" | "review" | "duplicates" | "rules" | "settings";
type ActivityFilter = "all" | "needs_review" | "sorted";

interface RuleDraft {
  id: string | null;
  name: string;
  folder: string;
  keywords: string;
  extensions: string;
  enabled: boolean;
}

const EMPTY_DRAFT: RuleDraft = {
  id: null,
  name: "",
  folder: "",
  keywords: "",
  extensions: "",
  enabled: true,
};

const KEYWORD_STOPWORDS = new Set([
  "screenshot",
  "screen",
  "shot",
  "snip",
  "capture",
  "img",
  "image",
  "photo",
  "picture",
  "pic",
  "document",
  "doc",
  "file",
  "download",
  "copy",
  "final",
  "new",
  "draft",
  "untitled",
  "scan",
  "page",
  "part",
  "version",
  "ver",
  "rev",
  "the",
  "and",
  "for",
  "with",
]);

const RESERVED_WIN_NAMES = new Set([
  "CON", "PRN", "AUX", "NUL",
  "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
  "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
]);

function isCourseCodePair(alpha: string, digits: string): boolean {
  if (!/^[a-z]{2,5}$/.test(alpha) || KEYWORD_STOPWORDS.has(alpha)) return false;
  return /^\d{2,4}[a-z]?$/.test(digits);
}

function suggestKeywordClient(fileName: string): string | null {
  const dot = fileName.lastIndexOf(".");
  const stem = (dot > 0 ? fileName.slice(0, dot) : fileName).toLowerCase();
  const rawTokens = stem.split(/[^a-z0-9]+/).filter(Boolean);
  for (let i = 0; i < rawTokens.length; i++) {
    const tok = rawTokens[i];
    if (tok.length >= 3 && /[a-z]/.test(tok) && /\d/.test(tok) && !KEYWORD_STOPWORDS.has(tok)) {
      return tok;
    }
    if (i + 1 < rawTokens.length && isCourseCodePair(tok, rawTokens[i + 1])) {
      return `${tok}-${rawTokens[i + 1]}`;
    }
  }
  return (
    rawTokens.find(
      (t) => t.length >= 3 && !/^\d+$/.test(t) && !KEYWORD_STOPWORDS.has(t),
    ) ?? null
  );
}

function normalizeFolderKey(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]+/g, "");
}

function isValidFolderSuggestion(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.endsWith(".") || trimmed.includes("..")) return false;
  if (/[\\/:*?"<>|\u0000-\u001f]/.test(trimmed)) return false;
  const lower = trimmed.toLowerCase();
  if (lower === "not sure" || lower === "_duplicates") return false;
  const stem = trimmed.split(".")[0].toUpperCase();
  return !RESERVED_WIN_NAMES.has(stem);
}

function formatFolderSuggestionName(raw: string): string {
  const trimmed = raw.trim();
  if (/^[a-z]{2,5}[-_ ]?\d{2,4}[a-z]?$/i.test(trimmed)) {
    return trimmed.toUpperCase().replace(/[_ ]+/g, "-");
  }
  return trimmed
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1).toLowerCase())
    .join(" ");
}

function inferTopicSuggestion(entries: HistoryEntry[]): string | null {
  const counts = new Map<string, number>();
  const bump = (topic: string) => counts.set(topic, (counts.get(topic) ?? 0) + 1);
  for (const entry of entries) {
    const lower = entry.file_name.toLowerCase();
    const dot = lower.lastIndexOf(".");
    const ext = dot > 0 ? lower.slice(dot + 1) : "";
    if (/(receipt|invoice|bill|soa|gcash|maya)/.test(lower)) bump("Receipts");
    else if (/(certificate|diploma|\bcert\b)/.test(lower)) bump("Certificates");
    else if (/(resume|\bcv\b)/.test(lower)) bump("Resumes");
    else if (ext === "ppt" || ext === "pptx") bump("Slides");
    else if (ext === "xls" || ext === "xlsx" || ext === "csv") bump("Spreadsheets");
  }
  let best: string | null = null;
  let bestCount = 0;
  for (const [topic, count] of counts.entries()) {
    if (count > bestCount) {
      best = topic;
      bestCount = count;
    }
  }
  return best;
}

interface FolderSuggestion {
  name: string;
  isNew: boolean;
  learnKeyword: string | null;
}

interface CreateFolderModalState {
  mode: "review" | "duplicate";
  targetName: string;
  entries: HistoryEntry[];
  learnKeyword: string | null;
  saveRule: boolean;
  sourceKey: string;
}

function buildFolderSuggestions(
  group: ReviewGroup,
  subjectFolders: string[],
  rules: SubjectRule[],
): FolderSuggestion[] {
  const existingByLower = new Map(subjectFolders.map((f) => [f.toLowerCase(), f]));
  const existingByNorm = new Map(subjectFolders.map((f) => [normalizeFolderKey(f), f]));
  const out: FolderSuggestion[] = [];
  const seen = new Set<string>();

  const push = (rawName: string, learnKw: string | null, forceExisting?: string) => {
    if (out.length >= 3) return;
    const candidate = (forceExisting ?? rawName).trim();
    if (!isValidFolderSuggestion(candidate)) return;
    const key = candidate.toLowerCase();
    if (seen.has(key)) return;
    seen.add(key);
    const exactExisting = existingByLower.get(key);
    out.push({
      name: exactExisting ?? candidate,
      isNew: !exactExisting,
      learnKeyword: learnKw,
    });
  };

  const backendCounts = new Map<string, { name: string; count: number }>();
  for (const entry of group.entries) {
    for (const folder of entry.suggested_folders ?? []) {
      const k = folder.toLowerCase();
      const prev = backendCounts.get(k);
      if (prev) prev.count += 1;
      else backendCounts.set(k, { name: folder, count: 1 });
    }
  }
  for (const item of Array.from(backendCounts.values()).sort((a, b) => b.count - a.count)) {
    push(item.name, group.keyword);
  }

  if (group.keyword) {
    const kwNorm = normalizeFolderKey(group.keyword);
    const matchedFolder = existingByNorm.get(kwNorm);
    if (matchedFolder) {
      push(matchedFolder, group.keyword, matchedFolder);
    }
    for (const rule of rules) {
      if (!rule.enabled) continue;
      const matchesRule =
        normalizeFolderKey(rule.folder) === kwNorm ||
        normalizeFolderKey(rule.name) === kwNorm ||
        rule.keywords.some((k) => normalizeFolderKey(k) === kwNorm);
      if (matchesRule) {
        push(rule.folder, group.keyword);
      }
    }
    const formatted = formatFolderSuggestionName(group.keyword);
    if (!existingByLower.has(formatted.toLowerCase()) && !existingByNorm.has(kwNorm)) {
      push(formatted, group.keyword);
    }
  }

  const topic = inferTopicSuggestion(group.entries);
  if (topic) {
    push(topic, group.keyword);
  }

  return out;
}

function getFileBadge(fileName: string): { label: string; cls: string } {
  const dot = fileName.lastIndexOf(".");
  const ext = dot > 0 ? fileName.slice(dot + 1).toLowerCase() : "";
  if (ext === "pdf") return { label: "PDF", cls: "badge-pdf" };
  if (ext === "xls" || ext === "xlsx" || ext === "csv") return { label: "XLS", cls: "badge-xls" };
  if (["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "heic"].includes(ext)) {
    return { label: "IMG", cls: "badge-img" };
  }
  if (["doc", "docx", "ppt", "pptx", "odt", "rtf", "txt", "md"].includes(ext)) {
    return { label: ext.slice(0, 3).toUpperCase(), cls: "badge-doc" };
  }
  return { label: ext ? ext.slice(0, 3).toUpperCase() : "FILE", cls: "badge-misc" };
}

function extractFolderLabel(fullPath: string, root: string): string {
  const normFull = fullPath.replace(/\//g, "\\");
  const normRoot = root.replace(/\//g, "\\").replace(/\\+$/, "");
  let rel = normFull;
  if (normRoot && normFull.toLowerCase().startsWith(`${normRoot.toLowerCase()}\\`)) {
    rel = normFull.slice(normRoot.length + 1);
  }
  const slash = rel.lastIndexOf("\\");
  if (slash > 0) {
    return rel.slice(0, slash);
  }
  return rel;
}

function baseName(fullPath: string): string {
  const norm = fullPath.replace(/\//g, "\\");
  const slash = norm.lastIndexOf("\\");
  return slash >= 0 ? norm.slice(slash + 1) : norm;
}

function dayBucketLabel(tsMs: number): string {
  if (!tsMs) return "Earlier";
  const now = new Date();
  const date = new Date(tsMs);
  const startToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startEntry = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const diffDays = Math.round((startToday - startEntry) / 86_400_000);
  if (diffDays <= 0) return "Today";
  if (diffDays === 1) return "Yesterday";
  return date.toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" });
}

function formatTime(tsMs: number): string {
  if (!tsMs) return "";
  return new Date(tsMs).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function parseCsv(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

const ACTIVITY_PAGE_SIZE = 7;
const REVIEW_GROUP_PAGE_SIZE = 4;
const DUP_PAGE_SIZE = 4;
const GROUP_COLLAPSE_LIMIT = 2;
const ALL_WATCHED_SENTINEL = "__all_watched__";
const ADD_WATCHED_SENTINEL = "__add_watched__";
const RESET_WATCHED_SENTINEL = "__reset_watched__";

function sameWinPath(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  return (
    a.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase() ===
    b.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase()
  );
}

interface PageSlice<T> {
  items: T[];
  page: number;
  totalPages: number;
  start: number;
  end: number;
  total: number;
}

function paginate<T>(items: T[], rawPage: number, pageSize: number): PageSlice<T> {
  const total = items.length;
  const totalPages = Math.max(1, Math.ceil(total / pageSize));
  const page = Math.min(Math.max(1, rawPage), totalPages);
  const offset = (page - 1) * pageSize;
  return {
    items: items.slice(offset, offset + pageSize),
    page,
    totalPages,
    start: total === 0 ? 0 : offset + 1,
    end: Math.min(total, offset + pageSize),
    total,
  };
}

function buildPageNumbers(current: number, totalPages: number): (number | "ellipsis")[] {
  if (totalPages <= 7) {
    return Array.from({ length: totalPages }, (_, i) => i + 1);
  }
  const pages: (number | "ellipsis")[] = [1];
  const left = Math.max(2, current - 1);
  const right = Math.min(totalPages - 1, current + 1);
  if (left > 2) pages.push("ellipsis");
  for (let p = left; p <= right; p++) pages.push(p);
  if (right < totalPages - 1) pages.push("ellipsis");
  pages.push(totalPages);
  return pages;
}

function PaginationBar({
  page,
  totalPages,
  start,
  end,
  total,
  unit,
  standalone = false,
  onPageChange,
}: {
  page: number;
  totalPages: number;
  start: number;
  end: number;
  total: number;
  unit?: string;
  standalone?: boolean;
  onPageChange: (next: number) => void;
}) {
  const [jumpInput, setJumpInput] = useState("");
  if (totalPages <= 1) return null;
  const nums = buildPageNumbers(page, totalPages);

  function handleJump(e: React.FormEvent) {
    e.preventDefault();
    const parsed = Number.parseInt(jumpInput.trim(), 10);
    if (Number.isNaN(parsed)) return;
    const target = Math.min(Math.max(1, parsed), totalPages);
    setJumpInput("");
    onPageChange(target);
  }

  return (
    <nav
      className={`pagination-bar ${standalone ? "pagination-standalone" : ""}`}
      aria-label="Pagination"
    >
      <span className="pagination-summary">
        Showing {start}–{end} of {total}
        {unit ? ` ${unit}` : ""}
      </span>
      <div className="pagination-right">
        <div className="pagination-controls">
          <button
            type="button"
            className="btn btn-sm"
            disabled={page <= 1}
            onClick={() => onPageChange(page - 1)}
          >
            Previous
          </button>
          {nums.map((item, idx) =>
            item === "ellipsis" ? (
              <span key={`e-${idx}`} className="pagination-ellipsis" aria-hidden="true">
                …
              </span>
            ) : (
              <button
                key={item}
                type="button"
                className={`btn btn-sm pagination-num ${item === page ? "btn-primary" : "btn-quiet"}`}
                aria-current={item === page ? "page" : undefined}
                onClick={() => onPageChange(item)}
              >
                {item}
              </button>
            ),
          )}
          <button
            type="button"
            className="btn btn-sm"
            disabled={page >= totalPages}
            onClick={() => onPageChange(page + 1)}
          >
            Next
          </button>
        </div>
        <form className="pagination-jump" noValidate onSubmit={handleJump}>
          <label className="pagination-summary" htmlFor={`page-jump-${unit ?? "items"}-${total}-${page}`}>
            Go to
          </label>
          <input
            id={`page-jump-${unit ?? "items"}-${total}-${page}`}
            type="number"
            min={1}
            max={totalPages}
            inputMode="numeric"
            className="input pagination-jump-input"
            placeholder={String(page)}
            aria-label={`Jump to page (1 to ${totalPages})`}
            value={jumpInput}
            onChange={(e) => setJumpInput(e.target.value)}
          />
          <button type="submit" className="btn btn-sm" disabled={!jumpInput.trim()}>
            Go
          </button>
        </form>
      </div>
    </nav>
  );
}

function formatScanSummary(p: ScanProgress): string {
  const parts: string[] = [];
  if (p.moved > 0) parts.push(`${p.moved} sorted`);
  if (p.dry_run > 0) parts.push(`${p.dry_run} previewed`);
  if (p.needs_review > 0) parts.push(`${p.needs_review} Not sure`);
  if (p.duplicate > 0) parts.push(`${p.duplicate} duplicate`);
  const prefix = p.cancelled
    ? "Scan cancelled"
    : p.kind === "not_sure"
      ? "Re-scan finished"
      : "Scan finished";
  if (parts.length === 0) {
    return p.kind === "not_sure"
      ? `${prefix} — no files matched current rules.`
      : `${prefix} — no new files to sort.`;
  }
  return `${prefix}: ${parts.join(" · ")}`;
}

interface ReviewGroup {
  key: string;
  keyword: string | null;
  label: string;
  entries: HistoryEntry[];
}

function buildReviewGroups(entries: HistoryEntry[]): ReviewGroup[] {
  const map = new Map<string, ReviewGroup>();
  for (const entry of entries) {
    const kw = suggestKeywordClient(entry.file_name);
    const key = kw ?? "__other__";
    const existing = map.get(key);
    if (existing) {
      existing.entries.push(entry);
    } else {
      map.set(key, {
        key,
        keyword: kw,
        label: kw ? `"${kw}"` : "Other files",
        entries: [entry],
      });
    }
  }
  return Array.from(map.values()).sort((a, b) => {
    if (a.keyword && !b.keyword) return -1;
    if (!a.keyword && b.keyword) return 1;
    if (b.entries.length !== a.entries.length) return b.entries.length - a.entries.length;
    return a.label.localeCompare(b.label);
  });
}

function pickTopKeyword(entries: HistoryEntry[]): string {
  const counts = new Map<string, number>();
  for (const entry of entries) {
    const kw = suggestKeywordClient(entry.file_name);
    if (!kw) continue;
    counts.set(kw, (counts.get(kw) ?? 0) + 1);
  }
  let best = "";
  let bestCount = 0;
  for (const [kw, count] of counts.entries()) {
    if (count > bestCount) {
      best = kw;
      bestCount = count;
    }
  }
  return best;
}

export default function App() {
  const [view, setView] = useState<View>("activity");
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [bannerError, setBannerError] = useState<string | null>(null);
  const [infoNotice, setInfoNotice] = useState<string | null>(null);
  const [reviewNotice, setReviewNotice] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [scanUntilDone, setScanUntilDone] = useState(false);
  const [scanModalHidden, setScanModalHidden] = useState(false);
  const [selectedScanSource, setSelectedScanSource] = useState<string | null>(null);
  const [lastScanTarget, setLastScanTarget] = useState<string | null>(null);
  const [postRuleRescanPrompt, setPostRuleRescanPrompt] = useState(false);

  const [activitySearch, setActivitySearch] = useState("");
  const [activityFilter, setActivityFilter] = useState<ActivityFilter>("all");
  const [activityPage, setActivityPage] = useState(1);
  const [selectedActivityIds, setSelectedActivityIds] = useState<Record<string, boolean>>({});
  const [bulkMoveOpen, setBulkMoveOpen] = useState(false);
  const [bulkTarget, setBulkTarget] = useState("");
  const [bulkError, setBulkError] = useState<string | null>(null);

  const [reviewPage, setReviewPage] = useState(1);
  const [groupChoice, setGroupChoice] = useState<Record<string, string>>({});
  const [groupSelected, setGroupSelected] = useState<Record<string, boolean>>({});
  const [groupExpanded, setGroupExpanded] = useState<Record<string, boolean>>({});
  const [groupError, setGroupError] = useState<Record<string, string>>({});
  const [rememberGroupKeyword, setRememberGroupKeyword] = useState(false);
  const [createFolderModal, setCreateFolderModal] = useState<CreateFolderModalState | null>(null);
  const [createFolderError, setCreateFolderError] = useState<string | null>(null);

  const [dupPage, setDupPage] = useState(1);
  const [dupMoveOpenId, setDupMoveOpenId] = useState<string | null>(null);
  const [dupChoice, setDupChoice] = useState<Record<string, string>>({});
  const [dupError, setDupError] = useState<Record<string, string>>({});
  const [dupConfirmDeleteId, setDupConfirmDeleteId] = useState<string | null>(null);

  const [newFolderName, setNewFolderName] = useState("");
  const [folderError, setFolderError] = useState<string | null>(null);
  const [folderDeleteTarget, setFolderDeleteTarget] = useState<SubjectFolderInfo | null>(null);
  const [folderDeleteError, setFolderDeleteError] = useState<string | null>(null);
  const [reverseAllTarget, setReverseAllTarget] = useState<ReverseAllInfo | null>(null);
  const [reverseAllError, setReverseAllError] = useState<string | null>(null);
  const [sandboxName, setSandboxName] = useState("");
  const [sandboxResult, setSandboxResult] = useState<RulePreviewResult | null>(null);
  const [draft, setDraft] = useState<RuleDraft>(EMPTY_DRAFT);
  const [ruleFormOpen, setRuleFormOpen] = useState(false);
  const [ruleError, setRuleError] = useState<string | null>(null);

  const [watchedError, setWatchedError] = useState<string | null>(null);
  const [destError, setDestError] = useState<string | null>(null);

  const mainRef = useRef<HTMLElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const groupInputRefs = useRef<Record<string, HTMLInputElement | null>>({});
  const bulkInputRef = useRef<HTMLInputElement | null>(null);
  const createFolderInputRef = useRef<HTMLInputElement | null>(null);
  const snapshotRef = useRef<AppSnapshot | null>(null);
  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  useEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
    if (listRef.current) listRef.current.scrollTop = 0;
  }, [view]);

  const loadState = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const snap = await invoke<AppSnapshot>("get_state");
      setSnapshot(snap);
    } catch (err) {
      setLoadError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadState();

    const unlisteners: Promise<() => void>[] = [
      listen<AppSnapshot>("iligpit://state-changed", (event) => {
        setSnapshot(event.payload);
      }),
      listen<HistoryEntry>("iligpit://needs-review", (event) => {
        setReviewNotice(`Moved "${event.payload.file_name}" to Not sure.`);
      }),
      listen<AppErrorPayload>("iligpit://error", (event) => {
        setBannerError(event.payload.message);
      }),
      listen<ScanProgress>("iligpit://scan-progress", (event) => {
        setScanProgress(event.payload);
      }),
      listen<string>("iligpit://navigate-view", (event) => {
        const target = event.payload;
        if (
          target === "activity" ||
          target === "review" ||
          target === "duplicates" ||
          target === "rules" ||
          target === "settings"
        ) {
          setView(target);
          if (target === "review") setReviewNotice(null);
        }
      }),
    ];

    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z" && !e.shiftKey) {
        const tag = (document.activeElement?.tagName ?? "").toLowerCase();
        if (tag === "input" || tag === "textarea" || tag === "select") return;
        const latest = snapshotRef.current?.history.find(
          (item) => !item.undone && !item.from_disk && item.status !== "dry_run",
        );
        if (!latest) return;
        e.preventDefault();
        void (async () => {
          setBusyId(latest.id);
          setBannerError(null);
          try {
            const snap = await invoke<AppSnapshot>("undo_move", { entryId: latest.id });
            setSnapshot(snap);
            setInfoNotice(`Restored "${latest.file_name}"`);
          } catch (err) {
            setBannerError(formatIpcError(err));
          } finally {
            setBusyId(null);
          }
        })();
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      for (const p of unlisteners) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [loadState]);

  useEffect(() => {
    if (!sandboxName.trim()) {
      setSandboxResult(null);
      return;
    }
    const timer = window.setTimeout(() => {
      void invoke<RulePreviewResult>("preview_rule_match", {
        sampleFilename: sandboxName,
      })
        .then((res) => setSandboxResult(res))
        .catch(() => setSandboxResult(null));
    }, 100);
    return () => window.clearTimeout(timer);
  }, [sandboxName, snapshot?.config.rules]);

  async function runCommand(id: string, fn: () => Promise<AppSnapshot>) {
    setBusyId(id);
    setBannerError(null);
    try {
      const snap = await fn();
      setSnapshot(snap);
    } catch (err) {
      setBannerError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  const isScanning = Boolean(scanProgress?.active);
  const scanPaused = Boolean(scanProgress?.paused);

  useEffect(() => {
    if (!scanProgress || scanModalHidden) return;
    const onEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (scanProgress.active) {
        setScanModalHidden(true);
      } else {
        setScanProgress(null);
      }
    };
    window.addEventListener("keydown", onEsc);
    return () => window.removeEventListener("keydown", onEsc);
  }, [scanProgress, scanModalHidden]);

  const watchedDirsList = snapshot?.config.watched_dirs ?? [];
  const defaultDownloadDir = snapshot?.default_download_dir ?? null;
  const defaultWatchedPath =
    watchedDirsList.find((dir) => sameWinPath(dir, defaultDownloadDir)) ??
    watchedDirsList[0] ??
    ALL_WATCHED_SENTINEL;
  const activeScanSource =
    selectedScanSource === ALL_WATCHED_SENTINEL
      ? ALL_WATCHED_SENTINEL
      : selectedScanSource && watchedDirsList.some((dir) => sameWinPath(dir, selectedScanSource))
        ? watchedDirsList.find((dir) => sameWinPath(dir, selectedScanSource)) ?? defaultWatchedPath
        : defaultWatchedPath;
  const isDefaultWatchedOnly =
    Boolean(defaultDownloadDir) &&
    watchedDirsList.length === 1 &&
    sameWinPath(watchedDirsList[0], defaultDownloadDir);

  async function handleScanNow(continuePass = false, overrideTarget?: string | null) {
    setBannerError(null);
    const chosenTarget =
      overrideTarget !== undefined
        ? overrideTarget
        : activeScanSource === ALL_WATCHED_SENTINEL
          ? null
          : activeScanSource;
    setLastScanTarget(chosenTarget);
    setScanModalHidden(false);
    try {
      const progress = await invoke<ScanProgress>("scan_now", {
        autoContinue: scanUntilDone,
        continuePass,
        targetDir: chosenTarget,
      });
      setScanProgress(progress);
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  async function handleRescanNotSure(continuePass = false) {
    setBannerError(null);
    setPostRuleRescanPrompt(false);
    setScanModalHidden(false);
    try {
      const progress = await invoke<ScanProgress>("rescan_not_sure", {
        autoContinue: scanUntilDone,
        continuePass,
      });
      setScanProgress(progress);
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  async function handleToggleScanPause() {
    if (!scanProgress?.active) return;
    const nextPaused = !scanProgress.paused;
    setScanProgress((prev) => (prev ? { ...prev, paused: nextPaused } : prev));
    try {
      await invoke("set_scan_paused", { paused: nextPaused });
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  async function handleToggleScanUntilDone(checked: boolean) {
    setScanUntilDone(checked);
    if (scanProgress?.active) {
      try {
        await invoke("set_scan_auto_continue", { enabled: checked });
        setScanProgress((prev) => (prev ? { ...prev, auto_continue: checked } : prev));
      } catch (err) {
        setBannerError(formatIpcError(err));
      }
    }
  }

  async function handleCancelScan() {
    try {
      await invoke("cancel_scan");
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  async function handleReveal(path: string) {
    setBannerError(null);
    try {
      await revealItemInDir(path);
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  useEffect(() => {
    if (!folderDeleteTarget && !reverseAllTarget && !createFolderModal) return;
    const onEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (createFolderModal && !busyId) {
        setCreateFolderModal(null);
        setCreateFolderError(null);
      }
      if (folderDeleteTarget && !busyId) {
        setFolderDeleteTarget(null);
        setFolderDeleteError(null);
      }
      if (reverseAllTarget && !busyId) {
        setReverseAllTarget(null);
        setReverseAllError(null);
      }
    };
    window.addEventListener("keydown", onEsc);
    return () => window.removeEventListener("keydown", onEsc);
  }, [folderDeleteTarget, reverseAllTarget, createFolderModal, busyId]);

  useEffect(() => {
    if (createFolderModal) {
      createFolderInputRef.current?.focus();
      createFolderInputRef.current?.select();
    }
  }, [createFolderModal?.sourceKey, createFolderModal?.mode]);

  async function handleOpenDeleteFolder(name: string) {
    setFolderError(null);
    setFolderDeleteError(null);
    setBusyId(`inspect-${name}`);
    try {
      const info = await invoke<SubjectFolderInfo>("inspect_subject_folder", { name });
      setFolderDeleteTarget(info);
    } catch (err) {
      setFolderError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmDeleteFolderRecycle() {
    if (!folderDeleteTarget) return;
    const targetName = folderDeleteTarget.name;
    setFolderDeleteError(null);
    setBusyId("delete-folder-recycle");
    try {
      const snap = await invoke<AppSnapshot>("delete_subject_folder", { name: targetName });
      setSnapshot(snap);
      setFolderDeleteTarget(null);
      setInfoNotice(`Moved "${targetName}" to Windows Recycle Bin.`);
    } catch (err) {
      setFolderDeleteError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmRestoreAndDeleteFolder() {
    if (!folderDeleteTarget) return;
    const targetName = folderDeleteTarget.name;
    setFolderDeleteError(null);
    setBusyId("delete-folder-restore");
    try {
      const res = await invoke<RestoreCommandResult>("restore_and_delete_subject_folder", {
        name: targetName,
      });
      setSnapshot(res.snapshot);
      if (res.errors.length > 0) {
        setFolderDeleteError(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`,
        );
      } else {
        setFolderDeleteTarget(null);
        setInfoNotice(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"} from "${targetName}" back to Downloads${res.removed_folder ? " and removed the folder" : ""}. Sorting is paused so they stay in Downloads.`,
        );
      }
    } catch (err) {
      setFolderDeleteError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleOpenReverseAll() {
    setBannerError(null);
    setReverseAllError(null);
    setBusyId("inspect-reverse-all");
    try {
      const info = await invoke<ReverseAllInfo>("inspect_reverse_all");
      setReverseAllTarget(info);
    } catch (err) {
      setBannerError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmReverseAll() {
    if (!reverseAllTarget) return;
    setReverseAllError(null);
    setBusyId("reverse-all");
    try {
      const res = await invoke<RestoreCommandResult>("reverse_all_moves_to_downloads");
      setSnapshot(res.snapshot);
      if (res.errors.length > 0) {
        setReverseAllError(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`,
        );
      } else {
        setReverseAllTarget(null);
        setInfoNotice(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"} back to Downloads. Sorting is paused until you resume.`,
        );
      }
    } catch (err) {
      setReverseAllError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleCreateFolder(e: React.FormEvent) {
    e.preventDefault();
    setFolderError(null);
    const trimmed = newFolderName.trim();
    if (!trimmed) {
      setFolderError("Enter a folder name first.");
      return;
    }
    setBusyId("create-folder");
    try {
      const snap = await invoke<AppSnapshot>("create_subject_folder", { name: trimmed });
      setSnapshot(snap);
      setNewFolderName("");
    } catch (err) {
      setFolderError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  function findExistingFolder(raw: string): string | undefined {
    const trimmed = raw.trim().toLowerCase();
    return subjectFolders.find((folder) => folder.toLowerCase() === trimmed);
  }

  function openCreateFolderModal(next: CreateFolderModalState) {
    setCreateFolderError(null);
    setCreateFolderModal(next);
  }

  async function executeBulkMove(selected: HistoryEntry[], targetFolder: string) {
    setBulkError(null);
    setBusyId("bulk-move");
    setBannerError(null);
    try {
      const res = await invoke<BatchAssignResult>("assign_not_sure_batch", {
        items: selected.map((e) => ({ entry_id: e.id, file_name: e.file_name })),
        folderName: targetFolder,
        learnKeyword: null,
      });
      setSnapshot(res.snapshot);
      if (res.moved > 0) {
        setInfoNotice(`Moved ${res.moved} file${res.moved === 1 ? "" : "s"} to ${targetFolder}/`);
      }
      if (res.errors.length > 0) {
        const msg =
          res.moved > 0
            ? `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`
            : res.errors[0];
        setBulkError(msg);
        setBannerError(msg);
      } else {
        setSelectedActivityIds({});
        setBulkMoveOpen(false);
        setBulkTarget("");
      }
    } catch (err) {
      const msg = formatIpcError(err);
      setBulkError(msg);
      setBannerError(msg);
    } finally {
      setBusyId(null);
    }
  }

  async function handleBulkMove() {
    const selected = reviewEntries.filter((e) => selectedActivityIds[e.id]);
    if (selected.length === 0) {
      setBulkError("Select at least one Not sure file first.");
      return;
    }
    const rawTarget = bulkTarget.trim();
    if (!rawTarget) {
      const msg = "Type or pick a destination folder first.";
      setBulkError(msg);
      setBannerError(msg);
      bulkInputRef.current?.focus();
      return;
    }
    const existing = findExistingFolder(rawTarget);
    if (!existing) {
      openCreateFolderModal({
        mode: "review",
        targetName: rawTarget,
        entries: selected,
        learnKeyword: pickTopKeyword(selected) || null,
        saveRule: false,
        sourceKey: "bulk",
      });
      return;
    }
    await executeBulkMove(selected, existing);
  }

  function handleSaveRuleFromSelection() {
    const selected = reviewEntries.filter((e) => selectedActivityIds[e.id]);
    const kw = pickTopKeyword(selected);
    setRuleError(null);
    setDraft({
      id: null,
      name: kw ? kw.toUpperCase() : "",
      folder: kw ? kw.toUpperCase() : "",
      keywords: kw,
      extensions: "",
      enabled: true,
    });
    setRuleFormOpen(true);
    setSelectedActivityIds({});
    setBulkMoveOpen(false);
    setView("rules");
  }

  async function executeGroupMove(
    groupKey: string,
    targets: HistoryEntry[],
    targetFolder: string,
    learnKw: string | null,
  ) {
    setGroupError((prev) => {
      const next = { ...prev };
      delete next[groupKey];
      return next;
    });
    setBannerError(null);
    setBusyId(`group-${groupKey}`);
    try {
      const res = await invoke<BatchAssignResult>("assign_not_sure_batch", {
        items: targets.map((e) => ({ entry_id: e.id, file_name: e.file_name })),
        folderName: targetFolder,
        learnKeyword: learnKw,
      });
      setSnapshot(res.snapshot);
      if (res.moved > 0) {
        setGroupSelected((prev) => {
          const next = { ...prev };
          for (const item of targets) delete next[item.id];
          return next;
        });
        setGroupChoice((prev) => {
          const next = { ...prev };
          delete next[groupKey];
          return next;
        });
        setInfoNotice(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"} to ${targetFolder}/${learnKw ? ` and learned "${learnKw}"` : ""}`,
        );
      }
      if (res.errors.length > 0) {
        const msg =
          res.moved > 0
            ? `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`
            : res.errors[0];
        setGroupError((prev) => ({ ...prev, [groupKey]: msg }));
        setBannerError(msg);
      }
    } catch (err) {
      const msg = formatIpcError(err);
      setGroupError((prev) => ({ ...prev, [groupKey]: msg }));
      setBannerError(msg);
    } finally {
      setBusyId(null);
    }
  }

  async function handleMoveGroup(group: ReviewGroup, overrideFolder?: string) {
    const checkedInGroup = group.entries.filter((e) => groupSelected[e.id]);
    const targets = checkedInGroup.length > 0 ? checkedInGroup : group.entries;
    const rawTarget = (overrideFolder ?? groupChoice[group.key] ?? "").trim();
    if (!rawTarget) {
      const msg = "Type or pick a destination folder first.";
      setGroupError((prev) => ({ ...prev, [group.key]: msg }));
      setBannerError(msg);
      groupInputRefs.current[group.key]?.focus();
      return;
    }
    const existing = findExistingFolder(rawTarget);
    if (!existing) {
      openCreateFolderModal({
        mode: "review",
        targetName: rawTarget,
        entries: targets,
        learnKeyword: group.keyword,
        saveRule: Boolean(rememberGroupKeyword && group.keyword),
        sourceKey: group.key,
      });
      return;
    }
    const learnKw = rememberGroupKeyword && group.keyword ? group.keyword : null;
    await executeGroupMove(group.key, targets, existing, learnKw);
  }

  async function executeAssignDuplicate(entry: HistoryEntry, targetFolder: string) {
    setDupError((prev) => {
      const next = { ...prev };
      delete next[entry.id];
      return next;
    });
    setBusyId(entry.id);
    try {
      const snap = await invoke<AppSnapshot>("assign_duplicate_file", {
        entryId: entry.from_disk ? null : entry.id,
        fileName: entry.file_name,
        folderName: targetFolder,
      });
      setSnapshot(snap);
      setDupMoveOpenId(null);
      setDupChoice((prev) => {
        const next = { ...prev };
        delete next[entry.id];
        return next;
      });
      setInfoNotice(`Moved "${entry.file_name}" to ${targetFolder}/`);
    } catch (err) {
      setDupError((prev) => ({ ...prev, [entry.id]: formatIpcError(err) }));
    } finally {
      setBusyId(null);
    }
  }

  async function handleAssignDuplicate(entry: HistoryEntry) {
    const rawTarget = (dupChoice[entry.id] ?? subjectFolders[0] ?? "").trim();
    if (!rawTarget) {
      setDupError((prev) => ({
        ...prev,
        [entry.id]: "Type or pick a folder name first.",
      }));
      return;
    }
    const existing = findExistingFolder(rawTarget);
    if (!existing) {
      openCreateFolderModal({
        mode: "duplicate",
        targetName: rawTarget,
        entries: [entry],
        learnKeyword: null,
        saveRule: false,
        sourceKey: entry.id,
      });
      return;
    }
    await executeAssignDuplicate(entry, existing);
  }

  async function handleConfirmCreateFolderModal(e: React.FormEvent) {
    e.preventDefault();
    if (!createFolderModal) return;
    const cleanName = createFolderModal.targetName.trim();
    if (!cleanName) {
      setCreateFolderError("Enter a folder name first.");
      createFolderInputRef.current?.focus();
      return;
    }
    if (!isValidFolderSuggestion(cleanName)) {
      setCreateFolderError(
        `Invalid folder name '${cleanName}'. Avoid \\ / : * ? " < > |, reserved names, or trailing dots.`,
      );
      createFolderInputRef.current?.focus();
      return;
    }
    setCreateFolderError(null);
    setBusyId("create-folder-modal");
    try {
      if (createFolderModal.mode === "duplicate") {
        const entry = createFolderModal.entries[0];
        const snap = await invoke<AppSnapshot>("assign_duplicate_file", {
          entryId: entry.from_disk ? null : entry.id,
          fileName: entry.file_name,
          folderName: cleanName,
        });
        setSnapshot(snap);
        setDupMoveOpenId(null);
        setDupChoice((prev) => {
          const next = { ...prev };
          delete next[entry.id];
          return next;
        });
        setCreateFolderModal(null);
        setInfoNotice(`Created ${cleanName}/ and moved "${entry.file_name}".`);
        return;
      }

      const learnKw =
        createFolderModal.saveRule && createFolderModal.learnKeyword
          ? createFolderModal.learnKeyword
          : null;
      const res = await invoke<BatchAssignResult>("assign_not_sure_batch", {
        items: createFolderModal.entries.map((item) => ({
          entry_id: item.id,
          file_name: item.file_name,
        })),
        folderName: cleanName,
        learnKeyword: learnKw,
      });
      setSnapshot(res.snapshot);
      if (res.errors.length > 0) {
        setCreateFolderError(
          res.moved > 0
            ? `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`
            : res.errors[0],
        );
        return;
      }
      if (createFolderModal.sourceKey === "bulk") {
        setSelectedActivityIds({});
        setBulkMoveOpen(false);
        setBulkTarget("");
      } else {
        setGroupSelected((prev) => {
          const next = { ...prev };
          for (const item of createFolderModal.entries) delete next[item.id];
          return next;
        });
        setGroupChoice((prev) => {
          const next = { ...prev };
          delete next[createFolderModal.sourceKey];
          return next;
        });
      }
      setCreateFolderModal(null);
      setInfoNotice(
        `Created ${cleanName}/ and moved ${res.moved} file${res.moved === 1 ? "" : "s"}${learnKw ? ` (rule saved for "${learnKw}")` : ""}.`,
      );
    } catch (err) {
      setCreateFolderError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleDeleteDuplicate(entry: HistoryEntry) {
    setDupError((prev) => {
      const next = { ...prev };
      delete next[entry.id];
      return next;
    });
    setBusyId(entry.id);
    try {
      const snap = await invoke<AppSnapshot>("delete_duplicate_file", {
        entryId: entry.from_disk ? null : entry.id,
        fileName: entry.file_name,
      });
      setSnapshot(snap);
      setDupConfirmDeleteId(null);
      setInfoNotice(`Moved "${entry.file_name}" to Windows Recycle Bin.`);
    } catch (err) {
      setDupError((prev) => ({ ...prev, [entry.id]: formatIpcError(err) }));
    } finally {
      setBusyId(null);
    }
  }

  async function handleChangeDestinationRoot() {
    setDestError(null);
    try {
      const picked = await openDialog({
        directory: true,
        multiple: false,
        title: "Choose where I-Ligpit saves sorted files",
      });
      if (!picked || typeof picked !== "string") return;
      setBusyId("change-dest");
      const snap = await invoke<AppSnapshot>("set_destination_root", { path: picked });
      setSnapshot(snap);
      setInfoNotice(`Sorted library updated to ${snap.config.destination_root}`);
    } catch (err) {
      setDestError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleAddWatchedFolder(selectAfter = false) {
    setWatchedError(null);
    setBannerError(null);
    try {
      const picked = await openDialog({
        directory: true,
        multiple: false,
        title: "Choose a folder for I-Ligpit to scan and watch",
      });
      if (!picked || typeof picked !== "string") return;
      setBusyId("add-watched");
      const snap = await invoke<AppSnapshot>("add_watched_dir", { path: picked });
      setSnapshot(snap);
      if (selectAfter) {
        const added = snap.config.watched_dirs.find((dir) => sameWinPath(dir, picked));
        setSelectedScanSource(added ?? picked);
        setInfoNotice(`Scan source added: ${baseName(picked)}`);
      }
    } catch (err) {
      const msg = formatIpcError(err);
      setWatchedError(msg);
      if (selectAfter) setBannerError(msg);
    } finally {
      setBusyId(null);
    }
  }

  async function handleReplaceWatchedFolder(oldPath: string) {
    setWatchedError(null);
    try {
      const picked = await openDialog({
        directory: true,
        multiple: false,
        title: "Choose a replacement folder to watch",
      });
      if (!picked || typeof picked !== "string") return;
      setBusyId(`chg-${oldPath}`);
      const snap = await invoke<AppSnapshot>("replace_watched_dir", {
        oldPath,
        newPath: picked,
      });
      setSnapshot(snap);
      if (sameWinPath(selectedScanSource, oldPath)) {
        const next = snap.config.watched_dirs.find((dir) => sameWinPath(dir, picked));
        setSelectedScanSource(next ?? picked);
      }
      setInfoNotice(`Changed watched folder to ${baseName(picked)}`);
    } catch (err) {
      setWatchedError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleResetWatchedDirs() {
    setWatchedError(null);
    setBannerError(null);
    setBusyId("reset-watched");
    try {
      const snap = await invoke<AppSnapshot>("reset_watched_dirs_to_default");
      setSnapshot(snap);
      setSelectedScanSource(null);
      setInfoNotice("Watched folder reset to Downloads (default).");
    } catch (err) {
      const msg = formatIpcError(err);
      setWatchedError(msg);
      setBannerError(msg);
    } finally {
      setBusyId(null);
    }
  }

  async function handleRemoveWatchedFolder(path: string) {
    setWatchedError(null);
    setBusyId(`rm-${path}`);
    try {
      const snap = await invoke<AppSnapshot>("remove_watched_dir", { path });
      setSnapshot(snap);
      if (sameWinPath(selectedScanSource, path)) {
        setSelectedScanSource(null);
      }
    } catch (err) {
      setWatchedError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleSaveRule(e: React.FormEvent) {
    e.preventDefault();
    setRuleError(null);
    const rule: SubjectRule = {
      id: draft.id ?? `rule-${Date.now()}`,
      name: draft.name.trim(),
      folder: draft.folder.trim() || draft.name.trim(),
      keywords: parseCsv(draft.keywords),
      extensions: parseCsv(draft.extensions),
      enabled: draft.enabled,
    };
    setBusyId("save-rule");
    try {
      const command = draft.id ? "update_rule" : "add_rule";
      const snap = await invoke<AppSnapshot>(command, { rule });
      setSnapshot(snap);
      setDraft(EMPTY_DRAFT);
      setRuleFormOpen(false);
      if (snap.pending_review_count > 0) {
        setPostRuleRescanPrompt(true);
      }
    } catch (err) {
      setRuleError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  function startEditRule(rule: SubjectRule) {
    setRuleError(null);
    setDraft({
      id: rule.id,
      name: rule.name,
      folder: rule.folder,
      keywords: rule.keywords.join(", "),
      extensions: rule.extensions.join(", "),
      enabled: rule.enabled,
    });
    setRuleFormOpen(true);
  }

  const history = useMemo(() => snapshot?.history ?? [], [snapshot?.history]);
  const reviewEntries = useMemo(
    () => history.filter((e) => e.status === "needs_review" && !e.undone),
    [history],
  );
  const duplicateEntries = useMemo(
    () => history.filter((e) => e.status === "duplicate" && !e.undone),
    [history],
  );
  const reviewGroups = useMemo(() => buildReviewGroups(reviewEntries), [reviewEntries]);

  const filteredActivity = useMemo(() => {
    const q = activitySearch.trim().toLowerCase();
    return history.filter((entry) => {
      if (activityFilter === "needs_review" && !(entry.status === "needs_review" && !entry.undone)) {
        return false;
      }
      if (activityFilter === "sorted" && entry.status !== "moved") {
        return false;
      }
      if (!q) return true;
      return (
        entry.file_name.toLowerCase().includes(q) ||
        entry.destination_path.toLowerCase().includes(q) ||
        entry.reason.toLowerCase().includes(q)
      );
    });
  }, [history, activityFilter, activitySearch]);

  const selectedReviewCount = useMemo(
    () => reviewEntries.filter((e) => selectedActivityIds[e.id]).length,
    [reviewEntries, selectedActivityIds],
  );

  const activitySlice = paginate(filteredActivity, activityPage, ACTIVITY_PAGE_SIZE);
  const reviewGroupSlice = paginate(reviewGroups, reviewPage, REVIEW_GROUP_PAGE_SIZE);
  const dupSlice = paginate(duplicateEntries, dupPage, DUP_PAGE_SIZE);

  const isReviewRescan = view === "review" && reviewEntries.length > 0;
  const isRulesView = view === "rules";
  const isPagedView = view === "activity" || view === "review" || view === "duplicates";

  function goToPage(setter: (p: number) => void, next: number) {
    setter(next);
    if (mainRef.current) mainRef.current.scrollTop = 0;
    if (listRef.current) listRef.current.scrollTop = 0;
  }

  const watchedCount = snapshot?.config.watched_dirs.length ?? 0;
  const statusDotClass = !snapshot
    ? "dot-idle"
    : snapshot.config.paused
      ? "dot-paused"
      : snapshot.config.dry_run
        ? "dot-dry"
        : "dot-live";
  const statusTitle = !snapshot
    ? "Starting..."
    : snapshot.config.paused
      ? "Sorting paused"
      : snapshot.config.dry_run
        ? "Dry-run preview"
        : "Iggy is watching";

  const headings: Record<View, { title: string; sub: string | null }> = {
    activity: { title: "Activity", sub: null },
    review: {
      title: "Needs review",
      sub: `${reviewEntries.length} file${reviewEntries.length === 1 ? "" : "s"} waiting. Grouped by filename keyword.`,
    },
    duplicates: {
      title: "Duplicates",
      sub: `${duplicateEntries.length} ${duplicateEntries.length === 1 ? "copy" : "copies"}. Nothing is deleted until you choose.`,
    },
    rules: {
      title: "Subject rules",
      sub: "Teach I-Ligpit where your files go.",
    },
    settings: {
      title: "Settings",
      sub: "Folders and Iggy preferences.",
    },
  };

  const destRoot = snapshot?.config.destination_root ?? "";
  const subjectFolders = snapshot?.subject_folders ?? [];

  return (
    <div className="app-shell">
      <aside className="sidebar" aria-label="Main navigation">
        <div className="brand">
          <BrandMark className="brand-mark" />
          <span>I-Ligpit</span>
        </div>

        <nav className="nav">
          <button
            type="button"
            className={`nav-item ${view === "activity" ? "active" : ""}`}
            onClick={() => setView("activity")}
          >
            <span className="nav-item-label">
              <span>Activity</span>
            </span>
          </button>

          <button
            type="button"
            className={`nav-item ${view === "review" ? "active" : ""}`}
            onClick={() => {
              setView("review");
              setReviewNotice(null);
            }}
          >
            <span className="nav-item-label">
              <span>Needs review</span>
            </span>
            {reviewEntries.length > 0 && (
              <span className="nav-count nav-count-review">{reviewEntries.length}</span>
            )}
          </button>

          <button
            type="button"
            className={`nav-item ${view === "duplicates" ? "active" : ""}`}
            onClick={() => setView("duplicates")}
          >
            <span className="nav-item-label">
              <span>Duplicates</span>
            </span>
            {duplicateEntries.length > 0 && (
              <span className="nav-count nav-count-dup">{duplicateEntries.length}</span>
            )}
          </button>

          <button
            type="button"
            className={`nav-item ${view === "rules" ? "active" : ""}`}
            onClick={() => setView("rules")}
          >
            <span className="nav-item-label">
              <span>Subject rules</span>
            </span>
          </button>

          <button
            type="button"
            className={`nav-item ${view === "settings" ? "active" : ""}`}
            onClick={() => setView("settings")}
          >
            <span className="nav-item-label">
              <span>Settings</span>
            </span>
          </button>
        </nav>

        <div className="sidebar-status-card">
          <div className="sidebar-status-copy">
            <span className="sidebar-status-title">
              <span className={`status-dot ${statusDotClass}`} aria-hidden="true" />
              <span>{statusTitle}</span>
            </span>
            <span className="sidebar-status-sub">
              {watchedCount} folder{watchedCount === 1 ? "" : "s"} · on-device only
            </span>
          </div>
          <button
            type="button"
            className={`sidebar-pause-btn ${snapshot?.config.paused ? "is-active" : ""}`}
            disabled={!snapshot || busyId === "pause"}
            onClick={() =>
              snapshot &&
              void runCommand("pause", () =>
                invoke<AppSnapshot>("set_paused", { paused: !snapshot.config.paused }),
              )
            }
          >
            {snapshot?.config.paused ? <IconPlay /> : <IconPause />}
            <span>{snapshot?.config.paused ? "Resume sorting" : "Pause sorting"}</span>
          </button>
        </div>
      </aside>

      <main ref={mainRef} className={`main ${isPagedView ? "main-paged" : ""}`}>
        <header className="header">
          <div>
            <h1>{headings[view].title}</h1>
            {headings[view].sub && <p className="header-sub">{headings[view].sub}</p>}
          </div>
          <div className="header-actions">
            {scanProgress && scanModalHidden && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setScanModalHidden(false)}
              >
                {scanProgress.active
                  ? scanProgress.paused
                    ? "Paused — View"
                    : "Scanning — View"
                  : "Scan summary"}
              </button>
            )}
            {isRulesView ? (
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  setDraft(EMPTY_DRAFT);
                  setRuleError(null);
                  setRuleFormOpen((open) => !open);
                }}
              >
                <IconPlus />
                <span>{ruleFormOpen && !draft.id ? "Close form" : "Add rule"}</span>
              </button>
            ) : (
              <>
                {!isReviewRescan && snapshot && (
                  <>
                    <label className="sr-only" htmlFor="header-scan-source">
                      Folder to scan
                    </label>
                    <select
                      id="header-scan-source"
                      className="select scan-source-select"
                      disabled={isScanning}
                      title={
                        activeScanSource === ALL_WATCHED_SENTINEL
                          ? watchedDirsList.join("\n")
                          : activeScanSource
                      }
                      value={activeScanSource}
                      onChange={(e) => {
                        const val = e.target.value;
                        if (val === ADD_WATCHED_SENTINEL) {
                          void handleAddWatchedFolder(true);
                          return;
                        }
                        if (val === RESET_WATCHED_SENTINEL) {
                          void handleResetWatchedDirs();
                          return;
                        }
                        setSelectedScanSource(val);
                      }}
                    >
                      {watchedDirsList.map((dir) => {
                        const isDef = sameWinPath(dir, defaultDownloadDir);
                        return (
                          <option key={dir} value={dir}>
                            {baseName(dir)}
                            {isDef ? " (default)" : ""}
                          </option>
                        );
                      })}
                      {watchedDirsList.length > 1 && (
                        <option value={ALL_WATCHED_SENTINEL}>
                          All watched ({watchedDirsList.length})
                        </option>
                      )}
                      {watchedDirsList.length === 0 && (
                        <option value={ALL_WATCHED_SENTINEL}>No folder set</option>
                      )}
                      <option value={ADD_WATCHED_SENTINEL}>Add / choose folder…</option>
                      {defaultDownloadDir && !isDefaultWatchedOnly && (
                        <option value={RESET_WATCHED_SENTINEL}>Reset to Downloads</option>
                      )}
                    </select>
                  </>
                )}
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={
                    !snapshot ||
                    snapshot.config.paused ||
                    isScanning ||
                    (!isReviewRescan && watchedDirsList.length === 0)
                  }
                  onClick={() =>
                    void (isReviewRescan ? handleRescanNotSure(false) : handleScanNow(false))
                  }
                >
                  <IconRefresh />
                  <span>
                    {isScanning
                      ? scanPaused
                        ? "Paused"
                        : isReviewRescan || scanProgress?.kind === "not_sure"
                          ? "Re-scanning..."
                          : "Scanning..."
                      : isReviewRescan
                        ? "Re-scan"
                        : "Scan now"}
                  </span>
                </button>
              </>
            )}
          </div>
        </header>

        {postRuleRescanPrompt && reviewEntries.length > 0 && !isScanning && (
          <div className="banner banner-review" role="status">
            <span className="banner-text">
              <IconAlert />
              <span>
                Rule saved. {reviewEntries.length} file{reviewEntries.length === 1 ? "" : "s"}{" "}
                waiting in Not sure — re-scan with your updated rules?
              </span>
            </span>
            <div className="row-actions">
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={!snapshot || snapshot.config.paused}
                onClick={() => void handleRescanNotSure()}
              >
                <IconRefresh />
                <span>Re-scan</span>
              </button>
              <button
                type="button"
                className="btn btn-quiet"
                aria-label="Dismiss re-scan prompt"
                onClick={() => setPostRuleRescanPrompt(false)}
              >
                <IconClose />
              </button>
            </div>
          </div>
        )}

        {snapshot?.config.dry_run && (
          <div className="banner banner-dry" role="status">
            <span className="banner-text">
              <IconAlert />
              <span>Dry-run preview is on. Proposed moves are logged without moving files.</span>
            </span>
            <button
              type="button"
              className="btn btn-sm"
              disabled={busyId === "dry-run"}
              onClick={() =>
                void runCommand("dry-run", () =>
                  invoke<AppSnapshot>("set_dry_run", { enabled: false }),
                )
              }
            >
              Enable auto-move
            </button>
          </div>
        )}

        {reviewNotice && view !== "review" && (
          <div className="banner banner-review" role="status">
            <span className="banner-text">
              <IconAlert />
              <span>{reviewNotice}</span>
            </span>
            <div className="row-actions">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setView("review");
                  setReviewNotice(null);
                }}
              >
                Review
              </button>
              <button
                type="button"
                className="btn btn-quiet"
                aria-label="Dismiss review notice"
                onClick={() => setReviewNotice(null)}
              >
                <IconClose />
              </button>
            </div>
          </div>
        )}

        {infoNotice && (
          <div className="banner banner-info" role="status">
            <span className="banner-text">
              <IconCheck />
              <span>{infoNotice}</span>
            </span>
            <button
              type="button"
              className="btn btn-quiet"
              aria-label="Dismiss notice"
              onClick={() => setInfoNotice(null)}
            >
              <IconClose />
            </button>
          </div>
        )}

        {bannerError && (
          <div className="banner banner-error" role="alert">
            <span className="banner-text">
              <IconAlert />
              <span>{bannerError}</span>
            </span>
            <button
              type="button"
              className="btn btn-quiet"
              aria-label="Dismiss error"
              onClick={() => setBannerError(null)}
            >
              <IconClose />
            </button>
          </div>
        )}

        {loading && (
          <section className="panel" aria-busy="true" aria-label="Loading state">
            <div className="row">
              <div className="row-main">
                <div className="skeleton" />
                <div className="skeleton skeleton-short" />
              </div>
            </div>
            <div className="row">
              <div className="row-main">
                <div className="skeleton" />
                <div className="skeleton skeleton-short" />
              </div>
            </div>
          </section>
        )}

        {!loading && loadError && (
          <section className="panel empty-state" role="alert">
            <IconAlert />
            <h2>Could not load I-Ligpit state</h2>
            <p>{loadError}</p>
            <button type="button" className="btn btn-primary" onClick={() => void loadState()}>
              Retry
            </button>
          </section>
        )}

        {!loading && !loadError && snapshot && view === "activity" && (
          <>
            <section className="stats-row" aria-label="Summary counts">
              <button
                type="button"
                className="stat-card"
                onClick={() => {
                  setActivityFilter("all");
                  setActivityPage(1);
                }}
              >
                <span className="stat-value">{history.length}</span>
                <span className="stat-label">Files tracked</span>
              </button>
              <button
                type="button"
                className="stat-card"
                onClick={() => {
                  setView("review");
                  setReviewNotice(null);
                }}
              >
                <span className="stat-value stat-review">{reviewEntries.length}</span>
                <span className="stat-label">Waiting for review</span>
              </button>
              <button
                type="button"
                className="stat-card"
                onClick={() => setView("duplicates")}
              >
                <span className="stat-value stat-dup">{duplicateEntries.length}</span>
                <span className="stat-label">Duplicates</span>
              </button>
            </section>

            <div className="toolbar-row">
              <div className="search-wrap">
                <span className="search-icon" aria-hidden="true">
                  <IconSearch />
                </span>
                <label className="sr-only" htmlFor="activity-search">
                  Search files or subjects
                </label>
                <input
                  id="activity-search"
                  type="search"
                  className="search-input"
                  placeholder="Search files or subjects"
                  value={activitySearch}
                  onChange={(e) => {
                    setActivitySearch(e.target.value);
                    setActivityPage(1);
                  }}
                />
              </div>
              <div className="filter-group" role="group" aria-label="Filter activity">
                {(
                  [
                    { id: "all", label: "All" },
                    { id: "needs_review", label: "Not sure" },
                    { id: "sorted", label: "Sorted" },
                  ] as const
                ).map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    className={`filter-btn ${activityFilter === item.id ? "is-active" : ""}`}
                    aria-pressed={activityFilter === item.id}
                    onClick={() => {
                      setActivityFilter(item.id);
                      setActivityPage(1);
                    }}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
            </div>

            <section className="panel panel-paged" aria-label="Activity history">
              {filteredActivity.length === 0 ? (
                <div className="empty-state">
                  <IconFolder />
                  <h2>
                    {history.length === 0
                      ? "No files processed yet"
                      : "No files match this filter"}
                  </h2>
                  <p>
                    {history.length === 0
                      ? "Save a file to your watched folders, or press Scan now to preview where existing files would go."
                      : "Try clearing the search query or switching to All."}
                  </p>
                </div>
              ) : (
                <>
                  <div ref={listRef} className="row-list">
                    {activitySlice.items.map((entry, idx) => {
                      const bucket = dayBucketLabel(entry.timestamp_ms);
                      const prevBucket =
                        idx > 0 ? dayBucketLabel(activitySlice.items[idx - 1].timestamp_ms) : null;
                      const badge = getFileBadge(entry.file_name);
                      const isReview = entry.status === "needs_review" && !entry.undone;
                      const isSelected = Boolean(selectedActivityIds[entry.id]);
                      const suggested = isReview ? suggestKeywordClient(entry.file_name) : null;
                      const folderLabel = extractFolderLabel(entry.destination_path, destRoot);
                      const canUndo = !entry.undone && !entry.from_disk && entry.status !== "dry_run";
                      return (
                        <Fragment key={entry.id}>
                          {bucket !== prevBucket && <div className="day-header">{bucket}</div>}
                          <div className={`activity-row ${isSelected ? "is-selected" : ""}`}>
                            <div className="activity-left">
                              <input
                                type="checkbox"
                                checked={isSelected}
                                disabled={!isReview}
                                aria-label={
                                  isReview
                                    ? `Select ${entry.file_name} for bulk action`
                                    : `${entry.file_name} already processed`
                                }
                                onChange={(e) =>
                                  setSelectedActivityIds((prev) => ({
                                    ...prev,
                                    [entry.id]: e.target.checked,
                                  }))
                                }
                              />
                              <span className={`file-badge ${badge.cls}`}>{badge.label}</span>
                              <span className="activity-name" title={entry.file_name}>
                                {entry.file_name}
                              </span>
                            </div>

                            <div className="activity-right">
                              {entry.status === "moved" && (
                                <span className="activity-dest is-sorted" title={entry.reason}>
                                  {folderLabel}
                                </span>
                              )}
                              {entry.status === "needs_review" && !entry.undone && (
                                <span className="activity-dest is-review" title={entry.reason}>
                                  ?{" "}
                                  {entry.suggested_folders?.[0]
                                    ? `Suggest: ${entry.suggested_folders[0]}`
                                    : suggested
                                      ? `Suggest: ${formatFolderSuggestionName(suggested)}`
                                      : "Not sure"}
                                </span>
                              )}
                              {entry.status === "duplicate" && !entry.undone && (
                                <span className="activity-dest is-duplicate" title={entry.reason}>
                                  Duplicate
                                </span>
                              )}
                              {entry.status === "dry_run" && (
                                <span className="activity-dest is-dry" title={entry.reason}>
                                  Preview: {folderLabel}
                                </span>
                              )}
                              {(entry.undone || entry.status === "undone") && (
                                <span className="activity-dest is-undone" title={entry.reason}>
                                  Undone
                                </span>
                              )}
                              <span className="activity-time">{formatTime(entry.timestamp_ms)}</span>
                              <div className="activity-actions">
                                {entry.status !== "dry_run" && (
                                  <button
                                    type="button"
                                    className="btn btn-quiet btn-sm"
                                    title="Show in Explorer"
                                    aria-label={`Show ${entry.file_name} in Explorer`}
                                    onClick={() =>
                                      void handleReveal(
                                        entry.undone ? entry.source_path : entry.destination_path,
                                      )
                                    }
                                  >
                                    <IconFolder />
                                  </button>
                                )}
                                {canUndo && (
                                  <button
                                    type="button"
                                    className="btn btn-sm"
                                    disabled={busyId === entry.id}
                                    onClick={() =>
                                      void runCommand(entry.id, () =>
                                        invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                                      )
                                    }
                                  >
                                    <IconUndo />
                                    <span>{busyId === entry.id ? "..." : "Undo"}</span>
                                  </button>
                                )}
                              </div>
                            </div>
                          </div>
                        </Fragment>
                      );
                    })}
                  </div>
                  <PaginationBar
                    page={activitySlice.page}
                    totalPages={activitySlice.totalPages}
                    start={activitySlice.start}
                    end={activitySlice.end}
                    total={activitySlice.total}
                    unit="files"
                    onPageChange={(next) => goToPage(setActivityPage, next)}
                  />
                </>
              )}
            </section>

            {selectedReviewCount > 0 && (
              <div className="bulk-bar" role="region" aria-label="Bulk selection actions">
                <div className="bulk-bar-left">
                  <span>
                    {selectedReviewCount} file{selectedReviewCount === 1 ? "" : "s"} selected
                  </span>
                  <button
                    type="button"
                    className="bulk-clear-btn"
                    onClick={() => {
                      setSelectedActivityIds({});
                      setBulkMoveOpen(false);
                      setBulkError(null);
                    }}
                  >
                    Clear
                  </button>
                </div>
                <div className="bulk-bar-actions">
                  {bulkMoveOpen && (
                    <form
                      className="review-inline-form"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void handleBulkMove();
                      }}
                    >
                      <input
                        ref={bulkInputRef}
                        list="subject-folders-list"
                        className={`bulk-input ${bulkError && !bulkTarget.trim() ? "bulk-select-error" : ""}`}
                        placeholder="Folder name..."
                        aria-label="Destination folder for selected files"
                        aria-invalid={Boolean(bulkError && !bulkTarget.trim())}
                        value={bulkTarget}
                        onChange={(e) => {
                          setBulkTarget(e.target.value);
                          setBulkError(null);
                        }}
                      />
                      <button
                        type="submit"
                        className="bulk-btn"
                        disabled={busyId === "bulk-move"}
                      >
                        {busyId === "bulk-move" ? "Moving..." : "Confirm move"}
                      </button>
                    </form>
                  )}
                  <button
                    type="button"
                    className="bulk-btn"
                    onClick={() => {
                      if (!bulkMoveOpen && !bulkTarget && subjectFolders[0]) {
                        setBulkTarget(subjectFolders[0]);
                      }
                      setBulkError(null);
                      setBulkMoveOpen((open) => !open);
                    }}
                  >
                    {bulkMoveOpen ? "Cancel move" : "Move to..."}
                  </button>
                  <button
                    type="button"
                    className="bulk-btn"
                    onClick={handleSaveRuleFromSelection}
                  >
                    Save as rule
                  </button>
                </div>
                {bulkError && (
                  <p className="bulk-error" role="alert">
                    {bulkError}
                  </p>
                )}
              </div>
            )}
          </>
        )}

        {!loading && !loadError && snapshot && view === "review" && (
          <section className="panel panel-paged panel-transparent" aria-label="Items needing review">
            {reviewEntries.length === 0 ? (
              <div className="panel empty-state">
                <IconCheck />
                <h2>Nothing waiting in Not sure</h2>
                <p>
                  When I-Ligpit reads a file it cannot match confidently, it routes it to{" "}
                  {destRoot}\Not sure and notifies you here.
                </p>
              </div>
            ) : (
              <>
                <div ref={listRef} className="group-list">
                  {reviewGroupSlice.items.map((group) => {
                    const expanded = Boolean(groupExpanded[group.key]);
                    const visibleEntries = expanded
                      ? group.entries
                      : group.entries.slice(0, GROUP_COLLAPSE_LIMIT);
                    const hiddenCount = group.entries.length - visibleEntries.length;
                    const chosenFolder = groupChoice[group.key] ?? "";
                    const checkedCount = group.entries.filter((e) => groupSelected[e.id]).length;
                    const allChecked =
                      group.entries.length > 0 && checkedCount === group.entries.length;
                    const partiallyChecked = checkedCount > 0 && !allChecked;
                    const isMoving = busyId === `group-${group.key}`;
                    const suggestions = buildFolderSuggestions(
                      group,
                      subjectFolders,
                      snapshot.config.rules,
                    );
                    const toggleSelectAllGroup = (checked: boolean) => {
                      setGroupSelected((prev) => {
                        const next = { ...prev };
                        for (const entry of group.entries) {
                          if (checked) {
                            next[entry.id] = true;
                          } else {
                            delete next[entry.id];
                          }
                        }
                        return next;
                      });
                    };
                    return (
                      <article key={group.key} className="review-group">
                        <div className="review-group-head">
                          <div className="review-group-head-left">
                            <label
                              className="review-group-select-all"
                              title={`Select all ${group.entries.length} files in ${group.label}`}
                            >
                              <input
                                type="checkbox"
                                checked={allChecked}
                                ref={(el) => {
                                  if (el) el.indeterminate = partiallyChecked;
                                }}
                                aria-label={`Select all ${group.entries.length} files in ${group.label}`}
                                onChange={(e) => toggleSelectAllGroup(e.target.checked)}
                              />
                              <span className="review-group-title">
                                {group.label} · {group.entries.length} file
                                {group.entries.length === 1 ? "" : "s"}
                              </span>
                            </label>
                            {group.entries.length > GROUP_COLLAPSE_LIMIT && (
                              <button
                                type="button"
                                className="review-expand-btn"
                                aria-expanded={expanded}
                                aria-label={
                                  expanded
                                    ? `Collapse ${group.label}`
                                    : `Show all ${group.entries.length} files in ${group.label}`
                                }
                                onClick={() =>
                                  setGroupExpanded((prev) => ({
                                    ...prev,
                                    [group.key]: !expanded,
                                  }))
                                }
                              >
                                {expanded ? <IconMinus /> : <IconPlus />}
                                <span>
                                  {expanded ? "Collapse" : `Show all ${group.entries.length}`}
                                </span>
                              </button>
                            )}
                          </div>
                          <form
                            className="review-group-actions"
                            onSubmit={(e) => {
                              e.preventDefault();
                              void handleMoveGroup(group);
                            }}
                          >
                            <label className="sr-only" htmlFor={`group-input-${group.key}`}>
                              Destination folder for {group.label}
                            </label>
                            <input
                              ref={(el) => {
                                groupInputRefs.current[group.key] = el;
                              }}
                              id={`group-input-${group.key}`}
                              list="subject-folders-list"
                              className={`input input-sm ${groupError[group.key] && !chosenFolder.trim() ? "input-error" : ""}`}
                              placeholder="Folder name..."
                              aria-invalid={Boolean(groupError[group.key] && !chosenFolder.trim())}
                              value={chosenFolder}
                              onChange={(e) => {
                                setGroupChoice((prev) => ({
                                  ...prev,
                                  [group.key]: e.target.value,
                                }));
                                setGroupError((prev) => {
                                  if (!prev[group.key]) return prev;
                                  const next = { ...prev };
                                  delete next[group.key];
                                  return next;
                                });
                              }}
                            />
                            <button
                              type="submit"
                              className="btn btn-primary btn-sm"
                              disabled={isMoving}
                            >
                              {isMoving
                                ? "Moving..."
                                : checkedCount > 0
                                  ? `Move ${checkedCount}`
                                  : "Move all"}
                            </button>
                          </form>
                          {groupError[group.key] && (
                            <p className="review-group-error" role="alert">
                              {groupError[group.key]}
                            </p>
                          )}
                        </div>

                        {suggestions.length > 0 && (
                          <div className="review-suggestions">
                            <span className="review-suggestions-label">Suggested:</span>
                            {suggestions.map((suggestion) => (
                              <button
                                key={suggestion.name}
                                type="button"
                                className={`btn-suggest ${suggestion.isNew ? "btn-suggest-new" : ""}`}
                                disabled={isMoving || busyId === "create-folder-modal"}
                                title={
                                  suggestion.isNew
                                    ? `Create "${suggestion.name}" folder and move ${checkedCount > 0 ? checkedCount : group.entries.length} file(s)`
                                    : `Move ${checkedCount > 0 ? checkedCount : group.entries.length} file(s) to ${suggestion.name}/`
                                }
                                onClick={() => void handleMoveGroup(group, suggestion.name)}
                              >
                                {suggestion.isNew ? <IconPlus /> : <IconFolder />}
                                <span>{suggestion.name}</span>
                              </button>
                            ))}
                          </div>
                        )}

                        <div className="review-group-files">
                          {visibleEntries.map((entry) => (
                            <div key={entry.id} className="review-file-row">
                              <label className="review-file-left">
                                <input
                                  type="checkbox"
                                  checked={Boolean(groupSelected[entry.id])}
                                  onChange={(e) =>
                                    setGroupSelected((prev) => ({
                                      ...prev,
                                      [entry.id]: e.target.checked,
                                    }))
                                  }
                                />
                                <span className="review-file-name" title={entry.destination_path}>
                                  {entry.file_name}
                                </span>
                              </label>
                              <div className="row-actions">
                                <button
                                  type="button"
                                  className="btn btn-quiet btn-sm"
                                  title="Show in Explorer"
                                  aria-label={`Show ${entry.file_name} in Explorer`}
                                  onClick={() => void handleReveal(entry.destination_path)}
                                >
                                  <IconFolder />
                                </button>
                                {!entry.from_disk && (
                                  <button
                                    type="button"
                                    className="btn btn-quiet btn-sm"
                                    disabled={busyId === entry.id}
                                    onClick={() =>
                                      void runCommand(entry.id, () =>
                                        invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                                      )
                                    }
                                  >
                                    Undo
                                  </button>
                                )}
                              </div>
                            </div>
                          ))}
                        </div>

                        {hiddenCount > 0 && (
                          <div className="review-group-footer">
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm"
                              onClick={() =>
                                setGroupExpanded((prev) => ({ ...prev, [group.key]: true }))
                              }
                            >
                              <IconPlus />
                              <span>Show {hiddenCount} more files</span>
                            </button>
                          </div>
                        )}
                      </article>
                    );
                  })}
                </div>

                <div className="review-bottom-bar">
                  <label className="learn-check">
                    <input
                      type="checkbox"
                      checked={rememberGroupKeyword}
                      onChange={(e) => setRememberGroupKeyword(e.target.checked)}
                    />
                    <span>Remember the keyword as a rule when I move a group</span>
                  </label>
                </div>
                <PaginationBar
                  standalone
                  page={reviewGroupSlice.page}
                  totalPages={reviewGroupSlice.totalPages}
                  start={reviewGroupSlice.start}
                  end={reviewGroupSlice.end}
                  total={reviewGroupSlice.total}
                  unit="groups"
                  onPageChange={(next) => goToPage(setReviewPage, next)}
                />
              </>
            )}
          </section>
        )}

        {!loading && !loadError && snapshot && view === "duplicates" && (
          <section className="panel panel-paged panel-transparent" aria-label="Flagged duplicates">
            {duplicateEntries.length === 0 ? (
              <div className="panel empty-state">
                <IconCopy />
                <h2>No duplicates flagged</h2>
                <p>
                  Files with identical SHA-256 content are moved to {destRoot}\_Duplicates and
                  never deleted automatically.
                </p>
              </div>
            ) : (
              <>
                <div ref={listRef} className="dup-list">
                  {dupSlice.items.map((entry) => {
                    const keepName = entry.duplicate_of
                      ? baseName(entry.duplicate_of)
                      : entry.file_name;
                    const keepPath = entry.duplicate_of
                      ? extractFolderLabel(entry.duplicate_of, destRoot)
                      : "Existing library file";
                    const copyPath = extractFolderLabel(entry.destination_path, destRoot);
                    const moveOpen = dupMoveOpenId === entry.id;
                    const rawDupChoice = dupChoice[entry.id] ?? subjectFolders[0] ?? "";
                    return (
                      <article key={entry.id} className="dup-card">
                        <div className="dup-card-main">
                          <div className="dup-boxes">
                            <div className="dup-box">
                              <span className="dup-tag dup-tag-keep">Keep</span>
                              <span className="dup-box-name" title={entry.duplicate_of ?? keepName}>
                                {keepName}
                              </span>
                              <span className="dup-box-path" title={entry.duplicate_of ?? keepPath}>
                                {keepPath}
                              </span>
                            </div>
                            <div className="dup-box dup-box-copy">
                              <span className="dup-tag dup-tag-copy">Copy</span>
                              <span className="dup-box-name" title={entry.destination_path}>
                                {entry.file_name}
                              </span>
                              <span className="dup-box-path" title={entry.destination_path}>
                                {copyPath}
                              </span>
                            </div>
                          </div>

                          <div className="dup-actions">
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() => void handleReveal(entry.destination_path)}
                            >
                              Show
                            </button>
                            <button
                              type="button"
                              className="btn btn-sm btn-quiet"
                              onClick={() => setDupMoveOpenId(moveOpen ? null : entry.id)}
                            >
                              Move
                            </button>
                            {!entry.from_disk && (
                              <button
                                type="button"
                                className="btn btn-sm btn-quiet"
                                disabled={busyId === entry.id}
                                onClick={() =>
                                  void runCommand(entry.id, () =>
                                    invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                                  )
                                }
                              >
                                Undo
                              </button>
                            )}
                            {dupConfirmDeleteId === entry.id ? (
                              <>
                                <button
                                  type="button"
                                  className="btn btn-sm btn-danger-solid"
                                  disabled={busyId === entry.id}
                                  onClick={() => void handleDeleteDuplicate(entry)}
                                >
                                  Confirm
                                </button>
                                <button
                                  type="button"
                                  className="btn btn-sm"
                                  disabled={busyId === entry.id}
                                  onClick={() => setDupConfirmDeleteId(null)}
                                >
                                  Cancel
                                </button>
                              </>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-sm btn-recycle"
                                disabled={busyId === entry.id}
                                onClick={() => setDupConfirmDeleteId(entry.id)}
                              >
                                Recycle copy
                              </button>
                            )}
                          </div>
                        </div>

                        {moveOpen && (
                          <form
                            className="dup-move-drawer"
                            onSubmit={(e) => {
                              e.preventDefault();
                              void handleAssignDuplicate(entry);
                            }}
                          >
                            <label className="sr-only" htmlFor={`dup-input-${entry.id}`}>
                              Move duplicate {entry.file_name} to folder
                            </label>
                            <input
                              id={`dup-input-${entry.id}`}
                              list="subject-folders-list"
                              className={`input input-sm ${dupError[entry.id] && !rawDupChoice.trim() ? "input-error" : ""}`}
                              placeholder="Folder name..."
                              aria-invalid={Boolean(dupError[entry.id] && !rawDupChoice.trim())}
                              value={rawDupChoice}
                              onChange={(e) => {
                                setDupChoice((prev) => ({
                                  ...prev,
                                  [entry.id]: e.target.value,
                                }));
                                setDupError((prev) => {
                                  if (!prev[entry.id]) return prev;
                                  const next = { ...prev };
                                  delete next[entry.id];
                                  return next;
                                });
                              }}
                            />
                            <button
                              type="submit"
                              className="btn btn-primary btn-sm"
                              disabled={busyId === entry.id}
                            >
                              Move here
                            </button>
                          </form>
                        )}

                        {dupError[entry.id] && (
                          <p className="inline-error" role="alert">
                            {dupError[entry.id]}
                          </p>
                        )}
                      </article>
                    );
                  })}
                </div>
                <PaginationBar
                  standalone
                  page={dupSlice.page}
                  totalPages={dupSlice.totalPages}
                  start={dupSlice.start}
                  end={dupSlice.end}
                  total={dupSlice.total}
                  unit="copies"
                  onPageChange={(next) => goToPage(setDupPage, next)}
                />
              </>
            )}
          </section>
        )}

        {!loading && !loadError && snapshot && view === "rules" && (
          <div className="section-stack">
            <section className="sandbox-panel" aria-label="Rule test sandbox">
              <label className="sr-only" htmlFor="rule-sandbox-input">
                Test a sample filename
              </label>
              <input
                id="rule-sandbox-input"
                className="sandbox-input"
                placeholder="Test a filename, e.g. midterm_math_notes.pdf"
                value={sandboxName}
                onChange={(e) => setSandboxName(e.target.value)}
              />
              {sandboxResult && (
                <p
                  className={`sandbox-result ${sandboxResult.matched ? "sandbox-hit" : "sandbox-miss"}`}
                  role="status"
                >
                  {sandboxName.trim()} → {sandboxResult.folder ?? "Not sure"} ({sandboxResult.reason})
                </p>
              )}
            </section>

            {ruleFormOpen && (
              <form className="panel form-grid" onSubmit={(e) => void handleSaveRule(e)}>
                <div className="field">
                  <label htmlFor="rule-name">Rule name</label>
                  <input
                    id="rule-name"
                    className="input"
                    placeholder="e.g. IT-301"
                    value={draft.name}
                    onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
                  />
                </div>
                <div className="field">
                  <label htmlFor="rule-folder">Destination folder (inside I-Ligpit)</label>
                  <input
                    id="rule-folder"
                    className="input"
                    placeholder="Defaults to rule name"
                    value={draft.folder}
                    onChange={(e) => setDraft((d) => ({ ...d, folder: e.target.value }))}
                  />
                </div>
                <div className="field field-full">
                  <label htmlFor="rule-keywords">Keywords (comma-separated)</label>
                  <input
                    id="rule-keywords"
                    className="input"
                    placeholder="e.g. it-301, algorithms, database"
                    value={draft.keywords}
                    onChange={(e) => setDraft((d) => ({ ...d, keywords: e.target.value }))}
                  />
                  <span className="field-hint">
                    Matched case-insensitively against filenames, PDF text, and on-device OCR.
                  </span>
                </div>
                <div className="field field-full">
                  <label htmlFor="rule-ext">Extensions (optional, comma-separated)</label>
                  <input
                    id="rule-ext"
                    className="input"
                    placeholder="e.g. pdf, pptx, docx (leave blank for any file type)"
                    value={draft.extensions}
                    onChange={(e) => setDraft((d) => ({ ...d, extensions: e.target.value }))}
                  />
                </div>
                <div className="form-actions">
                  <div>{ruleError && <p className="inline-error">{ruleError}</p>}</div>
                  <div className="row-actions">
                    <button
                      type="button"
                      className="btn"
                      onClick={() => {
                        setRuleFormOpen(false);
                        setDraft(EMPTY_DRAFT);
                        setRuleError(null);
                      }}
                    >
                      Cancel
                    </button>
                    <button
                      type="submit"
                      className="btn btn-primary"
                      disabled={busyId === "save-rule"}
                    >
                      {draft.id ? "Save changes" : "Create rule"}
                    </button>
                  </div>
                </div>
              </form>
            )}

            <section className="panel" aria-label="Configured rules">
              {snapshot.config.rules.length === 0 ? (
                <div className="empty-state">
                  <h2>No sorting rules active</h2>
                  <p>
                    All incoming non-duplicate files go to {destRoot}\Not sure until you add a
                    subject rule.
                  </p>
                </div>
              ) : (
                <div className="row-list">
                  {snapshot.config.rules.map((rule) => (
                    <div key={rule.id} className={`row ${rule.enabled ? "" : "rule-row-off"}`}>
                      <div className="row-main">
                        <span className="row-filename">
                          {rule.name} — {rule.folder}/
                        </span>
                        <div className="row-meta">
                          <span>
                            {rule.keywords.length > 0 ? rule.keywords.join(", ") : "No keywords"}
                          </span>
                          {rule.extensions.length > 0 && (
                            <span>.{rule.extensions.join(", .")}</span>
                          )}
                        </div>
                      </div>
                      <div className="row-actions">
                        <button
                          type="button"
                          className={`btn btn-sm ${rule.enabled ? "btn-rule-on" : "btn-rule-off"}`}
                          disabled={busyId === rule.id}
                          aria-pressed={rule.enabled}
                          onClick={() =>
                            void runCommand(rule.id, () =>
                              invoke<AppSnapshot>("update_rule", {
                                rule: { ...rule, enabled: !rule.enabled },
                              }),
                            )
                          }
                        >
                          {rule.enabled ? "On" : "Off"}
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => startEditRule(rule)}
                        >
                          Edit
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm btn-danger"
                          disabled={busyId === rule.id}
                          onClick={() =>
                            void runCommand(rule.id, () =>
                              invoke<AppSnapshot>("delete_rule", { ruleId: rule.id }),
                            )
                          }
                        >
                          Delete
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </section>

            <section>
              <div className="section-header">
                <h2>Folders in I-Ligpit</h2>
              </div>
              <div className="panel">
                <div className="folder-list">
                  {subjectFolders.length === 0 ? (
                    <span className="field-hint">No custom subject folders created yet.</span>
                  ) : (
                    subjectFolders.map((folder) => (
                      <span key={folder} className="folder-item">
                        <IconFolder />
                        <span>{folder}</span>
                        <button
                          type="button"
                          className="folder-delete-btn"
                          title={`Delete folder ${folder}`}
                          aria-label={`Delete folder ${folder}`}
                          disabled={busyId === `inspect-${folder}`}
                          onClick={() => void handleOpenDeleteFolder(folder)}
                        >
                          <IconClose />
                        </button>
                      </span>
                    ))
                  )}
                  <form className="assign-bar" onSubmit={(e) => void handleCreateFolder(e)}>
                    <label className="sr-only" htmlFor="standalone-new-folder">
                      New subject folder name
                    </label>
                    <input
                      id="standalone-new-folder"
                      className="input input-sm"
                      placeholder="New folder (e.g. Math)"
                      value={newFolderName}
                      onChange={(e) => setNewFolderName(e.target.value)}
                    />
                    <button type="submit" className="btn btn-sm" disabled={busyId === "create-folder"}>
                      <IconPlus />
                      <span>Create</span>
                    </button>
                  </form>
                </div>
                {folderError && (
                  <div style={{ padding: "0 16px 12px" }}>
                    <p className="inline-error" role="alert">
                      {folderError}
                    </p>
                  </div>
                )}
              </div>
            </section>
          </div>
        )}

        {!loading && !loadError && snapshot && view === "settings" && (
          <div className="settings-grid">
            <div className="settings-col">
              <section className="settings-card">
                <h2>Library folder</h2>
                <span className="mono-path">{destRoot}</span>
                <div className="settings-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyId === "change-dest"}
                    onClick={() => void handleChangeDestinationRoot()}
                  >
                    Change folder
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-quiet"
                    onClick={() =>
                      void invoke("open_destination_root").catch((err) =>
                        setDestError(formatIpcError(err)),
                      )
                    }
                  >
                    Open
                  </button>
                </div>
                {destError && (
                  <p className="inline-error" role="alert">
                    {destError}
                  </p>
                )}
              </section>

              <section className="settings-card">
                <h2>Watched folders</h2>
                <span className="field-hint">
                  Live watching monitors all folders below. Downloads is the default scan source — change it here or in the top bar.
                </span>
                {snapshot.config.watched_dirs.length === 0 ? (
                  <span className="field-hint">
                    No folders set. Add a folder or reset to Downloads (default).
                  </span>
                ) : (
                  <div className="settings-path-list">
                    {snapshot.config.watched_dirs.map((dir) => {
                      const isDef = sameWinPath(dir, defaultDownloadDir);
                      return (
                        <div key={dir} className="settings-path-item">
                          <div className="settings-path-meta">
                            <span className="mono-path">{dir}</span>
                            {isDef && <span className="default-tag">Default</span>}
                          </div>
                          <div className="settings-path-actions">
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={busyId === `chg-${dir}`}
                              onClick={() => void handleReplaceWatchedFolder(dir)}
                            >
                              Change
                            </button>
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm btn-danger"
                              disabled={busyId === `rm-${dir}`}
                              onClick={() => void handleRemoveWatchedFolder(dir)}
                            >
                              Remove
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
                <div className="settings-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyId === "add-watched"}
                    onClick={() => void handleAddWatchedFolder(true)}
                  >
                    Add folder
                  </button>
                  {defaultDownloadDir && !isDefaultWatchedOnly && (
                    <button
                      type="button"
                      className="btn btn-quiet btn-sm"
                      disabled={busyId === "reset-watched"}
                      onClick={() => void handleResetWatchedDirs()}
                    >
                      Reset to Downloads
                    </button>
                  )}
                </div>
                {watchedError && (
                  <p className="inline-error" role="alert">
                    {watchedError}
                  </p>
                )}
              </section>

              <section className="settings-card">
                <h2>Sorting &amp; startup</h2>
                <div className="settings-check-list">
                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Dry-run preview</span>
                      <span className="field-hint">Log proposed moves without moving files.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.dry_run}
                      disabled={busyId === "dry-run"}
                      onChange={(e) =>
                        void runCommand("dry-run", () =>
                          invoke<AppSnapshot>("set_dry_run", { enabled: e.target.checked }),
                        )
                      }
                    />
                  </label>

                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">
                        Global shortcut ({snapshot.shortcut_label})
                      </span>
                      <span className="field-hint">
                        Toggle Iggy&apos;s helper popover from anywhere.
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.shortcut_enabled}
                      disabled={busyId === "shortcut"}
                      onChange={(e) =>
                        void runCommand("shortcut", () =>
                          invoke<AppSnapshot>("set_shortcut_enabled", {
                            enabled: e.target.checked,
                          }),
                        )
                      }
                    />
                  </label>
                  {snapshot.shortcut_status && (
                    <p className="inline-error" role="alert">
                      {snapshot.shortcut_status}
                    </p>
                  )}

                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Start with Windows</span>
                      <span className="field-hint">Launch quietly with Iggy when you sign in.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.autostart_enabled}
                      disabled={busyId === "autostart"}
                      onChange={(e) =>
                        void runCommand("autostart", () =>
                          invoke<AppSnapshot>("set_autostart", { enabled: e.target.checked }),
                        )
                      }
                    />
                  </label>

                  <div className="settings-divider" aria-hidden="true" />

                  <div className="settings-reverse-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Reverse all moves</span>
                      <span className="field-hint">
                        Send every file in I-Ligpit Library back to Downloads.
                      </span>
                    </span>
                    <button
                      type="button"
                      className="btn btn-sm btn-warn"
                      disabled={busyId === "inspect-reverse-all"}
                      onClick={() => void handleOpenReverseAll()}
                    >
                      Move all back to Downloads
                    </button>
                  </div>
                </div>
              </section>
            </div>

            <div className="settings-col">
              <section className="settings-card">
                <h2>Iggy companion</h2>
                <div className="settings-check-list">
                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Show Iggy</span>
                      <span className="field-hint">On the taskbar or as a side tab.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.mascot.enabled}
                      disabled={busyId === "mascot-enabled"}
                      onChange={(e) =>
                        void runCommand("mascot-enabled", () =>
                          invoke<AppSnapshot>("set_mascot_settings", { enabled: e.target.checked }),
                        )
                      }
                    />
                  </label>

                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Auto-walk &amp; rest</span>
                      <span className="field-hint">Walks along the taskbar floor.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.mascot.mode === "patrol"}
                      disabled={busyId === "mascot-mode"}
                      onChange={(e) =>
                        void runCommand("mascot-mode", () =>
                          invoke<AppSnapshot>("set_mascot_settings", {
                            mode: e.target.checked ? "patrol" : "stand",
                          }),
                        )
                      }
                    />
                  </label>

                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Hide in fullscreen</span>
                      <span className="field-hint">For videos, slides and games.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.mascot.auto_hide_fullscreen}
                      disabled={busyId === "mascot-fs"}
                      onChange={(e) =>
                        void runCommand("mascot-fs", () =>
                          invoke<AppSnapshot>("set_mascot_settings", {
                            autoHideFullscreen: e.target.checked,
                          }),
                        )
                      }
                    />
                  </label>

                  <div className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Sound effects</span>
                      <span className="field-hint">Pop and chime on drops and sorted moves.</span>
                    </span>
                    <div className="settings-sound-controls">
                      <button
                        type="button"
                        className="btn btn-sm btn-quiet"
                        onClick={() => playSnappySound("sorted", true)}
                      >
                        Test sound
                      </button>
                      <input
                        type="checkbox"
                        aria-label="Enable sound effects"
                        checked={snapshot.config.mascot.sound_enabled}
                        disabled={busyId === "mascot-sound"}
                        onChange={(e) =>
                          void runCommand("mascot-sound", () =>
                            invoke<AppSnapshot>("set_mascot_settings", {
                              soundEnabled: e.target.checked,
                            }),
                          )
                        }
                      />
                    </div>
                  </div>

                  <label className="settings-check-row">
                    <span className="settings-check-copy">
                      <span className="settings-check-title">Reduced motion</span>
                      <span className="field-hint">Pauses animations.</span>
                    </span>
                    <input
                      type="checkbox"
                      checked={snapshot.config.mascot.reduced_motion}
                      disabled={busyId === "mascot-reduced"}
                      onChange={(e) =>
                        void runCommand("mascot-reduced", () =>
                          invoke<AppSnapshot>("set_mascot_settings", {
                            reducedMotion: e.target.checked,
                          }),
                        )
                      }
                    />
                  </label>
                </div>

                {(snapshot.config.mascot.peek_edge === "left" ||
                  snapshot.config.mascot.peek_edge === "right") && (
                  <div className="settings-actions">
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        void invoke("undock_mascot").catch((err) =>
                          setBannerError(formatIpcError(err)),
                        )
                      }
                    >
                      Bring Iggy out
                    </button>
                  </div>
                )}
              </section>
            </div>
          </div>
        )}
        {scanProgress && !scanModalHidden && (
          <div className="modal-backdrop">
            <div
              className="scan-modal"
              role="dialog"
              aria-modal="true"
              aria-labelledby="scan-modal-title"
            >
              <div className="scan-modal-head">
                <div>
                  <div className="scan-modal-title-row">
                    {scanProgress.active ? (
                      scanProgress.paused ? <IconPause /> : <IconRefresh />
                    ) : scanProgress.cancelled ? (
                      <IconAlert />
                    ) : (
                      <IconCheck />
                    )}
                    <h2 id="scan-modal-title">
                      {scanProgress.active
                        ? scanProgress.paused
                          ? scanProgress.kind === "not_sure"
                            ? "Re-scan paused"
                            : "Scan paused"
                          : scanProgress.kind === "not_sure"
                            ? "Re-scanning Not sure"
                            : "Scanning watched folders"
                        : scanProgress.cancelled
                          ? scanProgress.kind === "not_sure"
                            ? "Re-scan stopped"
                            : "Scan stopped"
                          : scanProgress.kind === "not_sure"
                            ? "Re-scan finished"
                            : "Scan finished"}
                    </h2>
                  </div>
                  <p className="scan-modal-sub">
                    {scanProgress.source_label ? `Source: ${scanProgress.source_label} · ` : ""}
                    {scanProgress.active
                      ? scanProgress.total > 0
                        ? `Batch ${scanProgress.batch_number} · ${scanProgress.current} / ${scanProgress.total}${scanProgress.remaining > 0 ? ` (${scanProgress.remaining} left after this batch)` : ""}`
                        : "Listing files..."
                      : formatScanSummary(scanProgress)}
                  </p>
                </div>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  aria-label={scanProgress.active ? "Hide scan popup" : "Close scan popup"}
                  onClick={() =>
                    scanProgress.active ? setScanModalHidden(true) : setScanProgress(null)
                  }
                >
                  <IconClose />
                </button>
              </div>

              {scanProgress.active && (
                <>
                  <div className="progress-track" aria-hidden="true">
                    <div
                      className="progress-fill"
                      style={{
                        width:
                          scanProgress.total > 0
                            ? `${Math.min(100, Math.round((scanProgress.current / scanProgress.total) * 100))}%`
                            : "12%",
                      }}
                    />
                  </div>
                  {scanProgress.current_file && (
                    <span className="mono-path scan-current-file" title={scanProgress.current_file}>
                      {scanProgress.current_file}
                    </span>
                  )}
                </>
              )}

              <div className="scan-modal-stats">
                <span className="scan-stat-chip scan-stat-sorted">{scanProgress.moved} sorted</span>
                <span className="scan-stat-chip scan-stat-review">
                  {scanProgress.needs_review} Not sure
                </span>
                <span className="scan-stat-chip scan-stat-dup">
                  {scanProgress.duplicate} duplicate
                </span>
                {scanProgress.dry_run > 0 && (
                  <span className="scan-stat-chip">{scanProgress.dry_run} previewed</span>
                )}
                {!scanProgress.active && scanProgress.remaining > 0 && (
                  <span className="scan-stat-chip">{scanProgress.remaining} left</span>
                )}
              </div>

              <label className="scan-modal-option">
                <input
                  type="checkbox"
                  checked={scanUntilDone}
                  onChange={(e) => void handleToggleScanUntilDone(e.target.checked)}
                />
                <span>Scan until done (intervals of 50)</span>
              </label>

              <div className="scan-modal-actions">
                {scanProgress.active ? (
                  <>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setScanModalHidden(true)}
                    >
                      Hide
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => void handleToggleScanPause()}
                    >
                      {scanProgress.paused ? <IconPlay /> : <IconPause />}
                      <span>{scanProgress.paused ? "Resume" : "Pause"}</span>
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-danger"
                      onClick={() => void handleCancelScan()}
                    >
                      Stop
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setScanProgress(null)}
                    >
                      Close
                    </button>
                    {scanProgress.remaining > 0 && (
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        disabled={!snapshot || snapshot.config.paused}
                        onClick={() =>
                          void (scanProgress.kind === "not_sure"
                            ? handleRescanNotSure(true)
                            : handleScanNow(true, lastScanTarget))
                        }
                      >
                        <IconRefresh />
                        <span>
                          {scanUntilDone
                            ? `${scanProgress.kind === "not_sure" ? "Re-scan" : "Scan"} remaining (${scanProgress.remaining})`
                            : `${scanProgress.kind === "not_sure" ? "Re-scan" : "Scan"} next 50 (${scanProgress.remaining} left)`}
                        </span>
                      </button>
                    )}
                  </>
                )}
              </div>
            </div>
          </div>
        )}

        {folderDeleteTarget && (
          <div className="modal-backdrop">
            <div
              className="scan-modal"
              role="dialog"
              aria-modal="true"
              aria-labelledby="delete-folder-title"
            >
              <div className="scan-modal-head">
                <div>
                  <div className="scan-modal-title-row">
                    <IconAlert />
                    <h2 id="delete-folder-title">
                      {folderDeleteTarget.file_count > 0 || folderDeleteTarget.folder_count > 0
                        ? `Delete "${folderDeleteTarget.name}"?`
                        : `Delete empty folder "${folderDeleteTarget.name}"?`}
                    </h2>
                  </div>
                  <p className="scan-modal-sub">
                    {folderDeleteTarget.file_count > 0 || folderDeleteTarget.folder_count > 0
                      ? `This folder has ${folderDeleteTarget.file_count} file${folderDeleteTarget.file_count === 1 ? "" : "s"}${folderDeleteTarget.folder_count > 0 ? ` and ${folderDeleteTarget.folder_count} subfolder${folderDeleteTarget.folder_count === 1 ? "" : "s"}` : ""} inside it. Are you sure you want to delete this folder?`
                      : "This folder is empty and will be moved to the Windows Recycle Bin."}
                  </p>
                </div>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  aria-label="Close delete folder dialog"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setFolderDeleteTarget(null);
                    setFolderDeleteError(null);
                  }}
                >
                  <IconClose />
                </button>
              </div>

              {snapshot?.config.rules.some(
                (r) => r.folder.toLowerCase() === folderDeleteTarget.name.toLowerCase(),
              ) && (
                <div className="modal-warn-box">
                  A subject rule still points to <strong>{folderDeleteTarget.name}/</strong>. Future
                  matching files will recreate it unless you edit or delete that rule.
                </div>
              )}

              {folderDeleteTarget.file_count > 0 && (
                <p className="field-hint">
                  You can move the files safely back to Downloads (sorting pauses automatically so
                  they stay there) or move the whole folder to the Windows Recycle Bin.
                </p>
              )}

              {folderDeleteError && (
                <p className="inline-error" role="alert">
                  {folderDeleteError}
                </p>
              )}

              <div className="scan-modal-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setFolderDeleteTarget(null);
                    setFolderDeleteError(null);
                  }}
                >
                  Cancel
                </button>
                {folderDeleteTarget.file_count > 0 && (
                  <button
                    type="button"
                    className="btn btn-sm btn-warn"
                    disabled={Boolean(busyId)}
                    onClick={() => void handleConfirmRestoreAndDeleteFolder()}
                  >
                    {busyId === "delete-folder-restore"
                      ? "Moving..."
                      : "Move files to Downloads & delete"}
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-sm btn-recycle"
                  disabled={Boolean(busyId)}
                  onClick={() => void handleConfirmDeleteFolderRecycle()}
                >
                  {busyId === "delete-folder-recycle" ? "Deleting..." : "Move to Recycle Bin"}
                </button>
              </div>
            </div>
          </div>
        )}

        {reverseAllTarget && (
          <div className="modal-backdrop">
            <div
              className="scan-modal"
              role="dialog"
              aria-modal="true"
              aria-labelledby="reverse-all-title"
            >
              <div className="scan-modal-head">
                <div>
                  <div className="scan-modal-title-row">
                    <IconAlert />
                    <h2 id="reverse-all-title">Move all files back to Downloads?</h2>
                  </div>
                  <p className="scan-modal-sub">
                    {reverseAllTarget.file_count === 0
                      ? "There are no files inside your I-Ligpit Library to move back."
                      : `This will move ${reverseAllTarget.file_count} file${reverseAllTarget.file_count === 1 ? "" : "s"} from I-Ligpit Library back to Downloads.`}
                  </p>
                </div>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  aria-label="Close reverse all dialog"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setReverseAllTarget(null);
                    setReverseAllError(null);
                  }}
                >
                  <IconClose />
                </button>
              </div>

              {reverseAllTarget.file_count > 0 && (
                <>
                  <span className="mono-path">{reverseAllTarget.downloads_dir}</span>
                  <div className="modal-warn-box">
                    Existing files in Downloads are never overwritten (duplicates get numbered).
                    Sorting will be paused automatically so files stay in Downloads until you
                    resume.
                  </div>
                </>
              )}

              {reverseAllError && (
                <p className="inline-error" role="alert">
                  {reverseAllError}
                </p>
              )}

              <div className="scan-modal-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setReverseAllTarget(null);
                    setReverseAllError(null);
                  }}
                >
                  {reverseAllTarget.file_count === 0 ? "Close" : "Cancel"}
                </button>
                {reverseAllTarget.file_count > 0 && (
                  <button
                    type="button"
                    className="btn btn-sm btn-warn"
                    disabled={Boolean(busyId)}
                    onClick={() => void handleConfirmReverseAll()}
                  >
                    {busyId === "reverse-all" ? "Moving..." : "Move all back to Downloads"}
                  </button>
                )}
              </div>
            </div>
          </div>
        )}
        {createFolderModal && (
          <div className="modal-backdrop">
            <form
              className="scan-modal"
              role="dialog"
              aria-modal="true"
              aria-labelledby="create-folder-modal-title"
              onSubmit={(e) => void handleConfirmCreateFolderModal(e)}
            >
              <div className="scan-modal-head">
                <div>
                  <div className="scan-modal-title-row">
                    <IconFolder />
                    <h2 id="create-folder-modal-title">Create folder &amp; move files</h2>
                  </div>
                  <p className="scan-modal-sub">
                    Create a new folder in I-Ligpit Library and move{" "}
                    {createFolderModal.entries.length} file
                    {createFolderModal.entries.length === 1 ? "" : "s"}.
                  </p>
                </div>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  aria-label="Close create folder dialog"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setCreateFolderModal(null);
                    setCreateFolderError(null);
                  }}
                >
                  <IconClose />
                </button>
              </div>

              <div className="field">
                <label htmlFor="create-folder-modal-input">Folder name</label>
                <input
                  ref={createFolderInputRef}
                  id="create-folder-modal-input"
                  className={`input ${createFolderError ? "input-error" : ""}`}
                  placeholder="e.g. IT-301"
                  aria-invalid={Boolean(createFolderError)}
                  value={createFolderModal.targetName}
                  onChange={(e) => {
                    setCreateFolderModal((prev) =>
                      prev ? { ...prev, targetName: e.target.value } : prev,
                    );
                    setCreateFolderError(null);
                  }}
                />
              </div>

              <div className="create-folder-preview" aria-label="Files to move">
                {createFolderModal.entries.slice(0, 3).map((item) => (
                  <span key={item.id} className="create-folder-preview-item" title={item.file_name}>
                    {item.file_name}
                  </span>
                ))}
                {createFolderModal.entries.length > 3 && (
                  <span className="create-folder-preview-more">
                    +{createFolderModal.entries.length - 3} more file
                    {createFolderModal.entries.length - 3 === 1 ? "" : "s"}
                  </span>
                )}
              </div>

              {createFolderModal.mode === "review" && createFolderModal.learnKeyword && (
                <label className="scan-modal-option">
                  <input
                    type="checkbox"
                    checked={createFolderModal.saveRule}
                    onChange={(e) =>
                      setCreateFolderModal((prev) =>
                        prev ? { ...prev, saveRule: e.target.checked } : prev,
                      )
                    }
                  />
                  <span>
                    Also save rule for &ldquo;{createFolderModal.learnKeyword}&rdquo; so future
                    files sort here
                  </span>
                </label>
              )}

              {createFolderError && (
                <p className="inline-error" role="alert">
                  {createFolderError}
                </p>
              )}

              <div className="scan-modal-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={Boolean(busyId)}
                  onClick={() => {
                    setCreateFolderModal(null);
                    setCreateFolderError(null);
                  }}
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="btn btn-primary btn-sm"
                  disabled={Boolean(busyId)}
                >
                  {busyId === "create-folder-modal" ? "Creating..." : "Create & move"}
                </button>
              </div>
            </form>
          </div>
        )}

        <datalist id="subject-folders-list">
          {subjectFolders.map((folder) => (
            <option key={folder} value={folder} />
          ))}
        </datalist>
      </main>
    </div>
  );
}
