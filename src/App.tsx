import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  BrandMark,
  IconAlert,
  IconCheck,
  IconClock,
  IconClose,
  IconCopy,
  IconEdit,
  IconEye,
  IconFolder,
  IconLock,
  IconPause,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconSettings,
  IconSliders,
  IconTrash,
  IconUndo,
} from "./components/Icons";
import { ToggleSwitch } from "./components/ToggleSwitch";
import {
  ActionStatus,
  AppErrorPayload,
  AppSnapshot,
  formatIpcError,
  HistoryEntry,
  RulePreviewResult,
  ScanProgress,
  SubjectRule,
} from "./types";
import "./App.css";

type View = "activity" | "review" | "duplicates" | "rules" | "settings";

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

function statusLabel(status: ActionStatus): string {
  switch (status) {
    case "moved":
      return "Sorted";
    case "needs_review":
      return "Not sure";
    case "duplicate":
      return "Duplicate";
    case "dry_run":
      return "Dry-run";
    case "undone":
      return "Undone";
  }
}

function StatusIcon({ status }: { status: ActionStatus }) {
  switch (status) {
    case "moved":
      return <IconCheck />;
    case "needs_review":
      return <IconAlert />;
    case "duplicate":
      return <IconCopy />;
    case "dry_run":
      return <IconEye />;
    case "undone":
      return <IconUndo />;
  }
}

function formatTime(tsMs: number): string {
  if (!tsMs) return "";
  return new Date(tsMs).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function parseCsv(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

const ACTIVITY_PAGE_SIZE = 6;
const REVIEW_PAGE_SIZE = 4;
const DUP_PAGE_SIZE = 4;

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
  onPageChange,
}: {
  page: number;
  totalPages: number;
  start: number;
  end: number;
  total: number;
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
    <nav className="pagination-bar" aria-label="Pagination">
      <span className="pagination-summary">
        Showing {start}–{end} of {total}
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
          <label className="pagination-summary" htmlFor={`page-jump-${total}-${page}`}>
            Go to
          </label>
          <input
            id={`page-jump-${total}-${page}`}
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
  const [postRuleRescanPrompt, setPostRuleRescanPrompt] = useState(false);

  const [activityPage, setActivityPage] = useState(1);
  const [reviewPage, setReviewPage] = useState(1);
  const [dupPage, setDupPage] = useState(1);

  const [newFolderName, setNewFolderName] = useState("");
  const [folderError, setFolderError] = useState<string | null>(null);

  const [assignChoice, setAssignChoice] = useState<Record<string, string>>({});
  const [assignNewFolder, setAssignNewFolder] = useState<Record<string, string>>({});
  const [assignLearnChecked, setAssignLearnChecked] = useState<Record<string, boolean>>({});
  const [assignLearnKeyword, setAssignLearnKeyword] = useState<Record<string, string>>({});
  const [assignError, setAssignError] = useState<Record<string, string>>({});

  const [dupChoice, setDupChoice] = useState<Record<string, string>>({});
  const [dupNewFolder, setDupNewFolder] = useState<Record<string, string>>({});
  const [dupError, setDupError] = useState<Record<string, string>>({});
  const [dupConfirmDeleteId, setDupConfirmDeleteId] = useState<string | null>(null);

  const [sandboxName, setSandboxName] = useState("");
  const [sandboxResult, setSandboxResult] = useState<RulePreviewResult | null>(null);

  const [draft, setDraft] = useState<RuleDraft>(EMPTY_DRAFT);
  const [ruleFormOpen, setRuleFormOpen] = useState(false);
  const [ruleError, setRuleError] = useState<string | null>(null);
  const [watchedError, setWatchedError] = useState<string | null>(null);
  const [destError, setDestError] = useState<string | null>(null);

  const mainRef = useRef<HTMLElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const snapshotRef = useRef<AppSnapshot | null>(null);
  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  useEffect(() => {
    if (mainRef.current) {
      mainRef.current.scrollTop = 0;
    }
    if (listRef.current) {
      listRef.current.scrollTop = 0;
    }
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

    const unlisteners: Promise<() => void>[] = [];
    unlisteners.push(
      listen<AppSnapshot>("iligpit://state-changed", (event) => {
        setSnapshot(event.payload);
      }),
    );
    unlisteners.push(
      listen<HistoryEntry>("iligpit://needs-review", (event) => {
        setReviewNotice(`Moved "${event.payload.file_name}" to Not sure.`);
      }),
    );
    unlisteners.push(
      listen<AppErrorPayload>("iligpit://error", (event) => {
        setBannerError(event.payload.message);
      }),
    );
    unlisteners.push(
      listen<ScanProgress>("iligpit://scan-progress", (event) => {
        setScanProgress(event.payload);
      }),
    );
    unlisteners.push(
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
    );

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

  useEffect(() => {
    if (!snapshot || view !== "review") return;
    const allPending = snapshot.history.filter((e) => e.status === "needs_review" && !e.undone);
    const pending = paginate(allPending, reviewPage, REVIEW_PAGE_SIZE).items;
    for (const entry of pending) {
      if (assignLearnKeyword[entry.id] !== undefined) continue;
      void invoke<string | null>("suggest_keyword", { fileName: entry.file_name })
        .then((kw) => {
          setAssignLearnKeyword((prev) =>
            prev[entry.id] !== undefined ? prev : { ...prev, [entry.id]: kw ?? "" },
          );
        })
        .catch(() => {});
    }
  }, [snapshot, view, reviewPage, assignLearnKeyword]);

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

  async function handleScanNow() {
    setBannerError(null);
    try {
      const progress = await invoke<ScanProgress>("scan_now");
      setScanProgress(progress);
    } catch (err) {
      setBannerError(formatIpcError(err));
    }
  }

  async function handleRescanNotSure() {
    setBannerError(null);
    setPostRuleRescanPrompt(false);
    try {
      const progress = await invoke<ScanProgress>("rescan_not_sure");
      setScanProgress(progress);
    } catch (err) {
      setBannerError(formatIpcError(err));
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

  async function handleAssign(entry: HistoryEntry) {
    const custom = (assignNewFolder[entry.id] ?? "").trim();
    const selected = assignChoice[entry.id] ?? snapshot?.subject_folders[0] ?? "";
    const target = custom || selected;
    if (!target) {
      setAssignError((prev) => ({
        ...prev,
        [entry.id]: "Pick an existing folder or type a new folder name.",
      }));
      return;
    }
    setAssignError((prev) => {
      const next = { ...prev };
      delete next[entry.id];
      return next;
    });
    setBusyId(entry.id);
    try {
      const wantsLearn = Boolean(assignLearnChecked[entry.id]);
      const rawKw = (assignLearnKeyword[entry.id] ?? "").trim();
      const snap = await invoke<AppSnapshot>("assign_not_sure_file", {
        entryId: entry.id,
        folderName: target,
        fileName: entry.file_name,
        learnKeyword: wantsLearn && rawKw ? rawKw : null,
      });
      setSnapshot(snap);
      setAssignNewFolder((prev) => {
        const next = { ...prev };
        delete next[entry.id];
        return next;
      });
      setAssignLearnChecked((prev) => {
        const next = { ...prev };
        delete next[entry.id];
        return next;
      });
    } catch (err) {
      setAssignError((prev) => ({ ...prev, [entry.id]: formatIpcError(err) }));
    } finally {
      setBusyId(null);
    }
  }

  async function handleAssignDuplicate(entry: HistoryEntry) {
    const custom = (dupNewFolder[entry.id] ?? "").trim();
    const selected = dupChoice[entry.id] ?? snapshot?.subject_folders[0] ?? "";
    const target = custom || selected;
    if (!target) {
      setDupError((prev) => ({
        ...prev,
        [entry.id]: "Pick an existing folder or type a new folder name.",
      }));
      return;
    }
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
        folderName: target,
      });
      setSnapshot(snap);
      setDupNewFolder((prev) => {
        const next = { ...prev };
        delete next[entry.id];
        return next;
      });
      setInfoNotice(`Moved "${entry.file_name}" to ${target}/`);
    } catch (err) {
      setDupError((prev) => ({ ...prev, [entry.id]: formatIpcError(err) }));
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

  async function handleAddWatchedFolder() {
    setWatchedError(null);
    try {
      const picked = await openDialog({
        directory: true,
        multiple: false,
        title: "Choose a folder for I-Ligpit to watch",
      });
      if (!picked || typeof picked !== "string") return;
      setBusyId("add-watched");
      const snap = await invoke<AppSnapshot>("add_watched_dir", { path: picked });
      setSnapshot(snap);
    } catch (err) {
      setWatchedError(formatIpcError(err));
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

  const history = snapshot?.history ?? [];
  const reviewEntries = history.filter((e) => e.status === "needs_review" && !e.undone);
  const duplicateEntries = history.filter((e) => e.status === "duplicate" && !e.undone);
  const activitySlice = paginate(history, activityPage, ACTIVITY_PAGE_SIZE);
  const reviewSlice = paginate(reviewEntries, reviewPage, REVIEW_PAGE_SIZE);
  const dupSlice = paginate(duplicateEntries, dupPage, DUP_PAGE_SIZE);
  const isReviewRescan = view === "review" && reviewEntries.length > 0;
  const isPagedView = view === "activity" || view === "review" || view === "duplicates";

  function goToPage(setter: (p: number) => void, next: number) {
    setter(next);
    if (mainRef.current) {
      mainRef.current.scrollTop = 0;
    }
    if (listRef.current) {
      listRef.current.scrollTop = 0;
    }
  }

  const headings: Record<View, { title: string; sub: string }> = {
    activity: {
      title: "Activity",
      sub: snapshot
        ? `Watching ${snapshot.config.watched_dirs.length} folder${snapshot.config.watched_dirs.length === 1 ? "" : "s"} into ${snapshot.config.destination_root}`
        : "Recent file moves and dry-run previews.",
    },
    review: {
      title: "Needs Review",
      sub: "Files I-Ligpit wasn't sure about land in Not sure. Move them into an existing or new folder.",
    },
    duplicates: {
      title: "Duplicates",
      sub: "Identical files are never deleted automatically. Both copies stay intact until you review them.",
    },
    rules: {
      title: "Subject Rules",
      sub: "Starter presets (School and Screenshots) can be edited or deleted anytime.",
    },
    settings: {
      title: "Settings",
      sub: "Manage watched folders, Iggy companion preferences, shortcuts, and Windows startup.",
    },
  };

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
              <IconClock />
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
              <IconAlert />
              <span>Needs Review</span>
            </span>
            {reviewEntries.length > 0 && <span className="nav-count">{reviewEntries.length}</span>}
          </button>

          <button
            type="button"
            className={`nav-item ${view === "duplicates" ? "active" : ""}`}
            onClick={() => setView("duplicates")}
          >
            <span className="nav-item-label">
              <IconCopy />
              <span>Duplicates</span>
            </span>
            {duplicateEntries.length > 0 && <span className="nav-count">{duplicateEntries.length}</span>}
          </button>

          <button
            type="button"
            className={`nav-item ${view === "rules" ? "active" : ""}`}
            onClick={() => setView("rules")}
          >
            <span className="nav-item-label">
              <IconSliders />
              <span>Subject Rules</span>
            </span>
          </button>

          <button
            type="button"
            className={`nav-item ${view === "settings" ? "active" : ""}`}
            onClick={() => setView("settings")}
          >
            <span className="nav-item-label">
              <IconSettings />
              <span>Settings</span>
            </span>
          </button>
        </nav>

        <div className="sidebar-footer">
          <button
            type="button"
            className={`toggle-btn ${snapshot?.config.paused ? "is-active" : ""}`}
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

          <div className="toggle-row">
            <label htmlFor="sb-dry-run">Dry-run preview</label>
            <ToggleSwitch
              id="sb-dry-run"
              checked={snapshot?.config.dry_run ?? true}
              disabled={!snapshot || busyId === "dry-run"}
              onChange={(checked) =>
                void runCommand("dry-run", () =>
                  invoke<AppSnapshot>("set_dry_run", { enabled: checked }),
                )
              }
            />
          </div>

          <div className="toggle-row">
            <label htmlFor="sb-show-iggy">Show Iggy</label>
            <ToggleSwitch
              id="sb-show-iggy"
              checked={snapshot?.config.mascot?.enabled ?? true}
              disabled={!snapshot || busyId === "mascot"}
              onChange={(checked) =>
                void runCommand("mascot", () =>
                  invoke<AppSnapshot>("set_mascot_settings", { enabled: checked }),
                )
              }
            />
          </div>

          <button
            type="button"
            className="btn btn-quiet"
            style={{ justifyContent: "flex-start", padding: "4px 2px", fontSize: "0.8125rem" }}
            disabled={!snapshot}
            onClick={() =>
              void invoke("open_destination_root").catch((err) =>
                setBannerError(formatIpcError(err)),
              )
            }
          >
            <IconFolder />
            <span>Open I-Ligpit folder</span>
          </button>

          <div className="privacy-line">
            <IconLock />
            <span>On-device only</span>
          </div>
        </div>
      </aside>

      <main ref={mainRef} className={`main ${isPagedView ? "main-paged" : ""}`}>
        <header className="header">
          <div>
            <h1>{headings[view].title}</h1>
            <p className="header-sub">{headings[view].sub}</p>
          </div>
          <button
            type="button"
            className="btn btn-primary"
            disabled={!snapshot || snapshot.config.paused || isScanning}
            onClick={() => void (isReviewRescan ? handleRescanNotSure() : handleScanNow())}
          >
            <IconRefresh />
            <span>
              {isScanning
                ? isReviewRescan || scanProgress?.kind === "not_sure"
                  ? "Re-scanning..."
                  : "Scanning..."
                : isReviewRescan
                  ? "Re-scan"
                  : "Scan now"}
            </span>
          </button>
        </header>

        {scanProgress?.active && (
          <div className="banner banner-scan" role="status" aria-live="polite">
            <div className="scan-progress-main">
              <div className="scan-progress-top">
                <span className="scan-progress-title">
                  {scanProgress.kind === "not_sure"
                    ? "Re-scanning Not sure..."
                    : "Scanning watched folders..."}
                </span>
                <span className="scan-progress-count">
                  {scanProgress.total > 0
                    ? `${scanProgress.current} / ${scanProgress.total}`
                    : "Listing files..."}
                  {scanProgress.remaining > 0 ? ` (${scanProgress.remaining} queued after batch)` : ""}
                </span>
              </div>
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
                <span className="mono-path scan-current-file">{scanProgress.current_file}</span>
              )}
            </div>
            <button type="button" className="btn" onClick={() => void handleCancelScan()}>
              Cancel
            </button>
          </div>
        )}

        {scanProgress && scanProgress.done && !scanProgress.active && (
          <div className="banner banner-info" role="status">
            <span className="banner-text">
              <IconCheck />
              <span>{formatScanSummary(scanProgress)}</span>
            </span>
            <div className="row-actions">
              {scanProgress.remaining > 0 && (
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={!snapshot || snapshot.config.paused || isScanning}
                  onClick={() =>
                    void (scanProgress.kind === "not_sure"
                      ? handleRescanNotSure()
                      : handleScanNow())
                  }
                >
                  <IconRefresh />
                  <span>
                    {scanProgress.kind === "not_sure" ? "Re-scan next 50" : "Scan next 50"} (
                    {scanProgress.remaining} left)
                  </span>
                </button>
              )}
              <button
                type="button"
                className="btn btn-quiet"
                aria-label="Dismiss scan summary"
                onClick={() => setScanProgress(null)}
              >
                <IconClose />
              </button>
            </div>
          </div>
        )}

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
                className="btn btn-primary"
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
              <IconEye />
              <span>Dry-run preview is on. I-Ligpit logs proposed moves without moving any files.</span>
            </span>
            <button
              type="button"
              className="btn"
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
                className="btn"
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
          <section className="panel panel-paged" aria-label="Activity history">
            {history.length === 0 ? (
              <div className="empty-state">
                <IconFolder />
                <h2>No files processed yet</h2>
                <p>
                  Save a file to your watched Downloads or Screenshots folder, or press Scan now to
                  preview where existing files would go.
                </p>
              </div>
            ) : (
              <>
                <div ref={listRef} className="row-list">
                  {activitySlice.items.map((entry) => {
                  const canUndo = !entry.undone && !entry.from_disk && entry.status !== "dry_run";
                  return (
                    <div key={entry.id} className="row">
                      <div className="row-main">
                        <div className="row-title-line">
                          <span className="row-filename">{entry.file_name}</span>
                          <span className={`status-label status-${entry.status}`}>
                            <StatusIcon status={entry.status} />
                            <span>{statusLabel(entry.status)}</span>
                          </span>
                        </div>
                        <span className="mono-path">
                          {entry.status === "dry_run" ? "Would move to: " : ""}
                          {entry.destination_path}
                        </span>
                        <div className="row-meta">
                          <span>{entry.reason}</span>
                          <span>{formatTime(entry.timestamp_ms)}</span>
                        </div>
                      </div>
                      <div className="row-actions">
                        {entry.status !== "dry_run" && (
                          <button
                            type="button"
                            className="btn btn-quiet"
                            onClick={() =>
                              void handleReveal(
                                entry.undone ? entry.source_path : entry.destination_path,
                              )
                            }
                          >
                            <IconFolder />
                            <span>Show</span>
                          </button>
                        )}
                        {canUndo && (
                          <button
                            type="button"
                            className="btn"
                            disabled={busyId === entry.id}
                            onClick={() =>
                              void runCommand(entry.id, () =>
                                invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                              )
                            }
                          >
                            <IconUndo />
                            <span>{busyId === entry.id ? "Undoing..." : "Undo"}</span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
                </div>
                <PaginationBar
                  page={activitySlice.page}
                  totalPages={activitySlice.totalPages}
                  start={activitySlice.start}
                  end={activitySlice.end}
                  total={activitySlice.total}
                  onPageChange={(next) => goToPage(setActivityPage, next)}
                />
              </>
            )}
          </section>
        )}

        {!loading && !loadError && snapshot && view === "review" && (
          <section className="panel panel-paged" aria-label="Items needing review">
            {reviewEntries.length === 0 ? (
              <div className="empty-state">
                <IconCheck />
                <h2>Nothing waiting in Not sure</h2>
                <p>
                  When I-Ligpit reads a filename or screenshot it cannot match confidently, it
                  routes the file to {snapshot.config.destination_root}\Not sure and notifies you
                  here.
                </p>
              </div>
            ) : (
              <>
                <div ref={listRef} className="row-list">
                  {reviewSlice.items.map((entry) => (
                  <div key={entry.id} className="row">
                    <div className="row-main">
                      <div className="row-title-line">
                        <span className="row-filename">{entry.file_name}</span>
                        <span className="status-label status-needs_review">
                          <IconAlert />
                          <span>Not sure</span>
                        </span>
                      </div>
                      <span className="mono-path">{entry.destination_path}</span>
                      <div className="assign-bar">
                        <label className="sr-only" htmlFor={`select-${entry.id}`}>
                          Choose folder for {entry.file_name}
                        </label>
                        <select
                          id={`select-${entry.id}`}
                          className="select"
                          value={assignChoice[entry.id] ?? snapshot.subject_folders[0] ?? ""}
                          onChange={(e) =>
                            setAssignChoice((prev) => ({ ...prev, [entry.id]: e.target.value }))
                          }
                        >
                          {snapshot.subject_folders.length === 0 && (
                            <option value="">No folders yet</option>
                          )}
                          {snapshot.subject_folders.map((folder) => (
                            <option key={folder} value={folder}>
                              {folder}
                            </option>
                          ))}
                        </select>
                        <label className="sr-only" htmlFor={`new-folder-${entry.id}`}>
                          Or create new folder for {entry.file_name}
                        </label>
                        <input
                          id={`new-folder-${entry.id}`}
                          className="input input-sm"
                          placeholder="Or new folder..."
                          value={assignNewFolder[entry.id] ?? ""}
                          onChange={(e) =>
                            setAssignNewFolder((prev) => ({
                              ...prev,
                              [entry.id]: e.target.value,
                            }))
                          }
                        />
                        <button
                          type="button"
                          className="btn btn-primary"
                          disabled={busyId === entry.id}
                          onClick={() => void handleAssign(entry)}
                        >
                          Move here
                        </button>
                      </div>
                      <div className="learn-row">
                        <label className="learn-check">
                          <input
                            type="checkbox"
                            checked={Boolean(assignLearnChecked[entry.id])}
                            onChange={(e) =>
                              setAssignLearnChecked((prev) => ({
                                ...prev,
                                [entry.id]: e.target.checked,
                              }))
                            }
                          />
                          <span>Also remember keyword</span>
                        </label>
                        <input
                          className="input input-sm"
                          aria-label={`Keyword to remember for ${entry.file_name}`}
                          placeholder="e.g. cs204"
                          value={assignLearnKeyword[entry.id] ?? ""}
                          onChange={(e) =>
                            setAssignLearnKeyword((prev) => ({
                              ...prev,
                              [entry.id]: e.target.value,
                            }))
                          }
                        />
                        <span className="field-hint">from filename only</span>
                      </div>
                      {assignError[entry.id] && (
                        <p className="inline-error" role="alert">
                          {assignError[entry.id]}
                        </p>
                      )}
                    </div>
                    <div className="row-actions">
                      <button
                        type="button"
                        className="btn btn-quiet"
                        onClick={() => void handleReveal(entry.destination_path)}
                      >
                        <IconFolder />
                        <span>Show</span>
                      </button>
                      {!entry.from_disk && (
                        <button
                          type="button"
                          className="btn"
                          disabled={busyId === entry.id}
                          onClick={() =>
                            void runCommand(entry.id, () =>
                              invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                            )
                          }
                        >
                          <IconUndo />
                          <span>Undo</span>
                        </button>
                      )}
                    </div>
                  </div>
                ))}
                </div>
                <PaginationBar
                  page={reviewSlice.page}
                  totalPages={reviewSlice.totalPages}
                  start={reviewSlice.start}
                  end={reviewSlice.end}
                  total={reviewSlice.total}
                  onPageChange={(next) => goToPage(setReviewPage, next)}
                />
              </>
            )}
          </section>
        )}

        {!loading && !loadError && snapshot && view === "duplicates" && (
          <section className="panel panel-paged" aria-label="Flagged duplicates">
            {duplicateEntries.length === 0 ? (
              <div className="empty-state">
                <IconCopy />
                <h2>No duplicates flagged</h2>
                <p>
                  Files with identical SHA-256 content are moved to{" "}
                  {snapshot.config.destination_root}\_Duplicates and never deleted automatically.
                </p>
              </div>
            ) : (
              <>
                <div ref={listRef} className="row-list">
                  {dupSlice.items.map((entry) => (
                  <div key={entry.id} className="row">
                    <div className="row-main">
                      <div className="row-title-line">
                        <span className="row-filename">{entry.file_name}</span>
                        <span className="status-label status-duplicate">
                          <IconCopy />
                          <span>Duplicate</span>
                        </span>
                      </div>
                      <span className="mono-path">Copy: {entry.destination_path}</span>
                      {entry.duplicate_of && (
                        <span className="mono-path">Original: {entry.duplicate_of}</span>
                      )}
                      <div className="row-meta">
                        {entry.sha256 && (
                          <span className="mono-path">sha256:{entry.sha256.slice(0, 12)}</span>
                        )}
                        <span>{formatTime(entry.timestamp_ms)}</span>
                      </div>
                      <div className="assign-bar" style={{ marginTop: 6 }}>
                        <label className="sr-only" htmlFor={`dup-select-${entry.id}`}>
                          Move duplicate {entry.file_name} to folder
                        </label>
                        <select
                          id={`dup-select-${entry.id}`}
                          className="select"
                          value={dupChoice[entry.id] ?? snapshot.subject_folders[0] ?? ""}
                          onChange={(e) =>
                            setDupChoice((prev) => ({ ...prev, [entry.id]: e.target.value }))
                          }
                        >
                          {snapshot.subject_folders.length === 0 && (
                            <option value="">No folders yet</option>
                          )}
                          {snapshot.subject_folders.map((folder) => (
                            <option key={folder} value={folder}>
                              {folder}
                            </option>
                          ))}
                        </select>
                        <label className="sr-only" htmlFor={`dup-new-folder-${entry.id}`}>
                          Or new folder for {entry.file_name}
                        </label>
                        <input
                          id={`dup-new-folder-${entry.id}`}
                          className="input input-sm"
                          placeholder="Or new folder..."
                          value={dupNewFolder[entry.id] ?? ""}
                          onChange={(e) =>
                            setDupNewFolder((prev) => ({
                              ...prev,
                              [entry.id]: e.target.value,
                            }))
                          }
                        />
                        <button
                          type="button"
                          className="btn"
                          disabled={busyId === entry.id}
                          onClick={() => void handleAssignDuplicate(entry)}
                        >
                          Move here
                        </button>
                      </div>
                      {dupError[entry.id] && (
                        <p className="inline-error" role="alert">
                          {dupError[entry.id]}
                        </p>
                      )}
                    </div>
                    <div className="row-actions">
                      <button
                        type="button"
                        className="btn btn-quiet"
                        onClick={() => void handleReveal(entry.destination_path)}
                      >
                        <IconFolder />
                        <span>Show</span>
                      </button>
                      {!entry.from_disk && (
                        <button
                          type="button"
                          className="btn"
                          disabled={busyId === entry.id}
                          onClick={() =>
                            void runCommand(entry.id, () =>
                              invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                            )
                          }
                        >
                          <IconUndo />
                          <span>Undo</span>
                        </button>
                      )}
                      {dupConfirmDeleteId === entry.id ? (
                        <>
                          <button
                            type="button"
                            className="btn btn-danger-solid"
                            disabled={busyId === entry.id}
                            onClick={() => void handleDeleteDuplicate(entry)}
                          >
                            <IconTrash />
                            <span>Confirm Recycle Bin</span>
                          </button>
                          <button
                            type="button"
                            className="btn"
                            disabled={busyId === entry.id}
                            onClick={() => setDupConfirmDeleteId(null)}
                          >
                            Cancel
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          className="btn btn-quiet btn-danger"
                          disabled={busyId === entry.id}
                          onClick={() => setDupConfirmDeleteId(entry.id)}
                        >
                          <IconTrash />
                          <span>Delete</span>
                        </button>
                      )}
                    </div>
                  </div>
                ))}
                </div>
                <PaginationBar
                  page={dupSlice.page}
                  totalPages={dupSlice.totalPages}
                  start={dupSlice.start}
                  end={dupSlice.end}
                  total={dupSlice.total}
                  onPageChange={(next) => goToPage(setDupPage, next)}
                />
              </>
            )}
          </section>
        )}

        {!loading && !loadError && snapshot && view === "rules" && (
          <div className="section-stack">
            <section className="panel sandbox-card" aria-label="Rule test sandbox">
              <div className="sandbox-row">
                <IconSearch />
                <label className="sr-only" htmlFor="rule-sandbox-input">
                  Test a sample filename
                </label>
                <input
                  id="rule-sandbox-input"
                  className="input sandbox-input"
                  placeholder="Test a filename (e.g. midterm_math_notes.pdf)"
                  value={sandboxName}
                  onChange={(e) => setSandboxName(e.target.value)}
                />
              </div>
              {sandboxResult && (
                <p className="sandbox-result" role="status">
                  {sandboxResult.matched ? (
                    <>
                      <strong>→ {sandboxResult.folder}/</strong> ({sandboxResult.reason})
                    </>
                  ) : (
                    <>
                      <strong>→ {sandboxResult.folder ?? "Not sure"}</strong> ({sandboxResult.reason})
                    </>
                  )}
                </p>
              )}
            </section>

            <section>
              <div className="section-header">
                <h2>Rules ({snapshot.config.rules.length})</h2>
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
              </div>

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

              <div className="panel" style={ruleFormOpen ? { marginTop: 12 } : undefined}>
                {snapshot.config.rules.length === 0 ? (
                  <div className="empty-state">
                    <IconSliders />
                    <h2>No sorting rules active</h2>
                    <p>
                      All incoming non-duplicate files will go to {snapshot.config.destination_root}
                      \Not sure until you add a subject rule.
                    </p>
                  </div>
                ) : (
                  <div className="row-list">
                    {snapshot.config.rules.map((rule) => (
                      <div key={rule.id} className="row">
                        <div className="row-main">
                          <div className="row-title-line">
                            <span className="row-filename">{rule.name}</span>
                            <span className="mono-path">→ {rule.folder}/</span>
                          </div>
                          <div className="row-meta">
                            <span>
                              Keywords: {rule.keywords.length > 0 ? rule.keywords.join(", ") : "none"}
                            </span>
                            {rule.extensions.length > 0 && (
                              <span>Types: {rule.extensions.join(", ")}</span>
                            )}
                          </div>
                        </div>
                        <div className="row-actions">
                          <div className="toggle-row">
                            <ToggleSwitch
                              label={`Enable ${rule.name}`}
                              checked={rule.enabled}
                              disabled={busyId === rule.id}
                              onChange={(checked) =>
                                void runCommand(rule.id, () =>
                                  invoke<AppSnapshot>("update_rule", {
                                    rule: { ...rule, enabled: checked },
                                  }),
                                )
                              }
                            />
                          </div>
                          <button
                            type="button"
                            className="btn btn-quiet"
                            aria-label={`Edit ${rule.name}`}
                            onClick={() => startEditRule(rule)}
                          >
                            <IconEdit />
                          </button>
                          <button
                            type="button"
                            className="btn btn-quiet btn-danger"
                            aria-label={`Delete ${rule.name}`}
                            disabled={busyId === rule.id}
                            onClick={() =>
                              void runCommand(rule.id, () =>
                                invoke<AppSnapshot>("delete_rule", { ruleId: rule.id }),
                              )
                            }
                          >
                            <IconTrash />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </section>

            <section>
              <div className="section-header">
                <h2>Folders in I-Ligpit</h2>
              </div>
              <div className="panel">
                <div className="folder-list">
                  {snapshot.subject_folders.length === 0 ? (
                    <span className="field-hint">No custom subject folders created yet.</span>
                  ) : (
                    snapshot.subject_folders.map((folder) => (
                      <span key={folder} className="folder-item">
                        <IconFolder />
                        <span>{folder}</span>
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
                    <button type="submit" className="btn" disabled={busyId === "create-folder"}>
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
          <div className="section-stack">
            <section>
              <div className="section-header">
                <h2>Sorted library folder</h2>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={busyId === "change-dest"}
                  onClick={() => void handleChangeDestinationRoot()}
                >
                  <IconFolder />
                  <span>Change folder</span>
                </button>
              </div>
              <div className="panel">
                <div className="row">
                  <div className="row-main">
                    <span className="mono-path">{snapshot.config.destination_root}</span>
                    <span className="field-hint">
                      Subject folders, Not sure/, and _Duplicates/ live inside this folder.
                      Existing moved files stay where they are until moved manually.
                    </span>
                  </div>
                  <button
                    type="button"
                    className="btn"
                    onClick={() =>
                      void invoke("open_destination_root").catch((err) =>
                        setDestError(formatIpcError(err)),
                      )
                    }
                  >
                    <IconFolder />
                    <span>Open</span>
                  </button>
                </div>
                {destError && (
                  <div style={{ padding: "0 18px 14px" }}>
                    <p className="inline-error" role="alert">
                      {destError}
                    </p>
                  </div>
                )}
              </div>
            </section>

            <section>
              <div className="section-header">
                <h2>Watched folders</h2>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={busyId === "add-watched"}
                  onClick={() => void handleAddWatchedFolder()}
                >
                  <IconPlus />
                  <span>Add folder</span>
                </button>
              </div>
              <div className="panel">
                {snapshot.config.watched_dirs.length === 0 ? (
                  <div className="empty-state">
                    <IconFolder />
                    <h2>No watched folders</h2>
                    <p>Add Downloads, Screenshots, or any folder you want I-Ligpit to watch.</p>
                  </div>
                ) : (
                  <div className="row-list">
                    {snapshot.config.watched_dirs.map((dir) => (
                      <div key={dir} className="row">
                        <div className="row-main">
                          <span className="mono-path">{dir}</span>
                        </div>
                        <button
                          type="button"
                          className="btn btn-quiet btn-danger"
                          disabled={busyId === `rm-${dir}`}
                          onClick={() => void handleRemoveWatchedFolder(dir)}
                        >
                          <IconTrash />
                          <span>Remove</span>
                        </button>
                      </div>
                    ))}
                  </div>
                )}
                {watchedError && (
                  <div style={{ padding: "0 18px 14px" }}>
                    <p className="inline-error" role="alert">
                      {watchedError}
                    </p>
                  </div>
                )}
              </div>
            </section>

            <section>
              <div className="section-header">
                <h2>Iggy companion</h2>
              </div>
              <div className="panel">
                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-show-iggy" className="row-filename">
                      Show Iggy
                    </label>
                    <span className="field-hint">
                      Keep 3D Iggy on your taskbar floor or tucked as a side face tab.
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-show-iggy"
                    checked={snapshot.config.mascot.enabled}
                    disabled={busyId === "mascot-enabled"}
                    onChange={(enabled) =>
                      void runCommand("mascot-enabled", () =>
                        invoke<AppSnapshot>("set_mascot_settings", { enabled }),
                      )
                    }
                  />
                </div>

                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-autowalk" className="row-filename">
                      Auto-walk &amp; rest
                    </label>
                    <span className="field-hint">
                      Walks gently along the taskbar floor and pauses to stand or sit.
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-autowalk"
                    checked={snapshot.config.mascot.mode === "patrol"}
                    disabled={busyId === "mascot-mode"}
                    onChange={(checked) =>
                      void runCommand("mascot-mode", () =>
                        invoke<AppSnapshot>("set_mascot_settings", {
                          mode: checked ? "patrol" : "stand",
                        }),
                      )
                    }
                  />
                </div>

                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-fullscreen" className="row-filename">
                      Auto-hide in fullscreen
                    </label>
                    <span className="field-hint">
                      Tucks Iggy away during fullscreen videos, presentations, or games.
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-fullscreen"
                    checked={snapshot.config.mascot.auto_hide_fullscreen}
                    disabled={busyId === "mascot-fs"}
                    onChange={(checked) =>
                      void runCommand("mascot-fs", () =>
                        invoke<AppSnapshot>("set_mascot_settings", {
                          autoHideFullscreen: checked,
                        }),
                      )
                    }
                  />
                </div>

                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-sound" className="row-filename">
                      Subtle sound effects
                    </label>
                    <span className="field-hint">
                      Soft synthesized pop and chime on drops and sorted moves (off by default).
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-sound"
                    checked={snapshot.config.mascot.sound_enabled}
                    disabled={busyId === "mascot-sound"}
                    onChange={(checked) =>
                      void runCommand("mascot-sound", () =>
                        invoke<AppSnapshot>("set_mascot_settings", {
                          soundEnabled: checked,
                        }),
                      )
                    }
                  />
                </div>

                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-reduced" className="row-filename">
                      Reduced motion
                    </label>
                    <span className="field-hint">
                      Pauses walking and idle animations for calm stillness.
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-reduced"
                    checked={snapshot.config.mascot.reduced_motion}
                    disabled={busyId === "mascot-reduced"}
                    onChange={(checked) =>
                      void runCommand("mascot-reduced", () =>
                        invoke<AppSnapshot>("set_mascot_settings", {
                          reducedMotion: checked,
                        }),
                      )
                    }
                  />
                </div>

                {(snapshot.config.mascot.peek_edge === "left" ||
                  snapshot.config.mascot.peek_edge === "right") && (
                  <div className="row">
                    <div className="row-main">
                      <span className="row-filename">Iggy is peeking from the side</span>
                      <span className="field-hint">Bring full 3D Iggy back onto the taskbar floor.</span>
                    </div>
                    <button
                      type="button"
                      className="btn"
                      onClick={() => void invoke("undock_mascot").catch((err) => setBannerError(formatIpcError(err)))}
                    >
                      Bring Iggy out
                    </button>
                  </div>
                )}
              </div>
            </section>

            <section>
              <div className="section-header">
                <h2>Shortcuts &amp; startup</h2>
              </div>
              <div className="panel">
                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-shortcut" className="row-filename">
                      Global shortcut ({snapshot.shortcut_label})
                    </label>
                    <span className="field-hint">
                      Toggle Iggy&apos;s helper popover from anywhere. Press Ctrl+Z inside I-Ligpit to undo the last move.
                    </span>
                    {snapshot.shortcut_status && (
                      <p className="inline-error" role="alert" style={{ marginTop: 4 }}>
                        {snapshot.shortcut_status}
                      </p>
                    )}
                  </div>
                  <ToggleSwitch
                    id="set-shortcut"
                    checked={snapshot.config.shortcut_enabled}
                    disabled={busyId === "shortcut"}
                    onChange={(enabled) =>
                      void runCommand("shortcut", () =>
                        invoke<AppSnapshot>("set_shortcut_enabled", { enabled }),
                      )
                    }
                  />
                </div>

                <div className="row">
                  <div className="row-main">
                    <label htmlFor="set-autostart" className="row-filename">
                      Start with Windows
                    </label>
                    <span className="field-hint">
                      Launches quietly with Iggy ready in the corner when you sign in.
                    </span>
                  </div>
                  <ToggleSwitch
                    id="set-autostart"
                    checked={snapshot.autostart_enabled}
                    disabled={busyId === "autostart"}
                    onChange={(enabled) =>
                      void runCommand("autostart", () =>
                        invoke<AppSnapshot>("set_autostart", { enabled }),
                      )
                    }
                  />
                </div>
              </div>
            </section>
          </div>
        )}
      </main>
    </div>
  );
}
