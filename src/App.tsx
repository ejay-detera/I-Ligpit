import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  BrandMark,
  IconAlert,
  IconCheck,
  IconClose,
  IconFolder,
  IconPause,
  IconPlay,
  IconPlus,
  IconRefresh,
} from "./components/Icons";
import {
  AppErrorPayload,
  AppSnapshot,
  BatchAssignResult,
  formatIpcError,
  HistoryEntry,
  ScanProgress,
} from "./types";
import { ActivityView } from "./views/ActivityView";
import { DuplicatesView } from "./views/DuplicatesView";
import { ReviewView } from "./views/ReviewView";
import { RulesView } from "./views/RulesView";
import { SettingsView } from "./views/SettingsView";
import {
  baseName,
  CreateFolderModalState,
  EMPTY_DRAFT,
  isValidFolderSuggestion,
  RuleDraft,
  sameWinPath,
} from "./views/viewUtils";
import "./App.css";

type View = "activity" | "review" | "duplicates" | "rules" | "settings";

const ALL_WATCHED_SENTINEL = "__all_watched__";
const ADD_WATCHED_SENTINEL = "__add_watched__";
const RESET_WATCHED_SENTINEL = "__reset_watched__";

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
  const [startupWarningDismissed, setStartupWarningDismissed] = useState(false);
  const [infoNotice, setInfoNotice] = useState<string | null>(null);
  const [reviewNotice, setReviewNotice] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [scanUntilDone, setScanUntilDone] = useState(false);
  const [scanModalHidden, setScanModalHidden] = useState(false);
  const [selectedScanSource, setSelectedScanSource] = useState<string | null>(null);
  const [lastScanTarget, setLastScanTarget] = useState<string | null>(null);
  const [postRuleRescanPrompt, setPostRuleRescanPrompt] = useState(false);

  const [createFolderModal, setCreateFolderModal] = useState<CreateFolderModalState | null>(null);
  const [createFolderError, setCreateFolderError] = useState<string | null>(null);

  const [draft, setDraft] = useState<RuleDraft>(EMPTY_DRAFT);
  const [ruleFormOpen, setRuleFormOpen] = useState(false);

  const [watchedError, setWatchedError] = useState<string | null>(null);

  const mainRef = useRef<HTMLElement | null>(null);
  const createFolderInputRef = useRef<HTMLInputElement | null>(null);
  const lastSeqRef = useRef<number>(0);
  const snapshotRef = useRef<AppSnapshot | null>(null);
  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  const applySnapshot = useCallback((next: AppSnapshot) => {
    const seq = next.snapshot_seq ?? 0;
    if (seq > 0 && seq < lastSeqRef.current) return;
    if (seq > lastSeqRef.current) lastSeqRef.current = seq;
    setSnapshot(next);
  }, []);

  useEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
  }, [view]);

  const loadState = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const snap = await invoke<AppSnapshot>("get_state");
      applySnapshot(snap);
    } catch (err) {
      setLoadError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }, [applySnapshot]);

  useEffect(() => {
    void loadState();

    const unlisteners: Promise<() => void>[] = [
      listen<AppSnapshot>("iligpit://state-changed", (event) => {
        applySnapshot(event.payload);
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
        if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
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
            applySnapshot(snap);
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
  }, [loadState, applySnapshot]);

  async function runCommand(id: string, fn: () => Promise<AppSnapshot>) {
    setBusyId(id);
    setBannerError(null);
    try {
      const snap = await fn();
      applySnapshot(snap);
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
    if (!createFolderModal) return;
    const onEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || busyId) return;
      setCreateFolderModal(null);
      setCreateFolderError(null);
    };
    window.addEventListener("keydown", onEsc);
    return () => window.removeEventListener("keydown", onEsc);
  }, [createFolderModal, busyId]);

  useEffect(() => {
    if (createFolderModal) {
      createFolderInputRef.current?.focus();
      createFolderInputRef.current?.select();
    }
  }, [createFolderModal?.sourceKey, createFolderModal?.mode]);

  function openCreateFolderModal(next: CreateFolderModalState) {
    setCreateFolderError(null);
    setCreateFolderModal(next);
  }

  function handleSaveRuleFromSelection(nextDraft: RuleDraft) {
    setDraft(nextDraft);
    setRuleFormOpen(true);
    setView("rules");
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
        applySnapshot(snap);
        createFolderModal.onSuccess?.();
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
      applySnapshot(res.snapshot);
      if (res.errors.length > 0) {
        setCreateFolderError(
          res.moved > 0
            ? `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`
            : res.errors[0],
        );
        return;
      }
      createFolderModal.onSuccess?.();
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
      applySnapshot(snap);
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

  async function handleResetWatchedDirs() {
    setWatchedError(null);
    setBannerError(null);
    setBusyId("reset-watched");
    try {
      const snap = await invoke<AppSnapshot>("reset_watched_dirs_to_default");
      applySnapshot(snap);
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

  const history = useMemo(() => snapshot?.history ?? [], [snapshot?.history]);
  const reviewEntries = useMemo(
    () => history.filter((e) => e.status === "needs_review" && !e.undone),
    [history],
  );
  const duplicateEntries = useMemo(
    () => history.filter((e) => e.status === "duplicate" && !e.undone),
    [history],
  );
  const isReviewRescan = view === "review" && reviewEntries.length > 0;
  const isRulesView = view === "rules";
  const isPagedView = view === "activity" || view === "review" || view === "duplicates";

  const watchedCount = snapshot?.config.watched_dirs.length ?? 0;
  const missingWatchedCount = snapshot?.missing_watched_dirs?.length ?? 0;
  const statusDotClass = !snapshot
    ? "dot-idle"
    : snapshot.config.paused
      ? "dot-paused"
      : missingWatchedCount > 0 || snapshot.config.dry_run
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
            {missingWatchedCount > 0 && (
              <button
                type="button"
                className="sidebar-status-warn"
                onClick={() => setView("settings")}
                title="Click to check missing watched folders in Settings"
              >
                {missingWatchedCount} watched folder{missingWatchedCount === 1 ? "" : "s"} missing
              </button>
            )}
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

        {snapshot?.startup_warning && !startupWarningDismissed && (
          <div className="banner banner-error" role="alert">
            <span className="banner-text">
              <IconAlert />
              <span>{snapshot.startup_warning}</span>
            </span>
            <button
              type="button"
              className="btn btn-quiet"
              aria-label="Dismiss recovery warning"
              onClick={() => setStartupWarningDismissed(true)}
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
          <ActivityView
            history={history}
            reviewEntries={reviewEntries}
            duplicateCount={duplicateEntries.length}
            subjectFolders={subjectFolders}
            destRoot={destRoot}
            busyId={busyId}
            setBusyId={setBusyId}
            setSnapshot={applySnapshot}
            setBannerError={setBannerError}
            setInfoNotice={setInfoNotice}
            onNavigateReview={() => {
              setView("review");
              setReviewNotice(null);
            }}
            onNavigateDuplicates={() => setView("duplicates")}
            onReveal={handleReveal}
            onRunCommand={runCommand}
            onOpenCreateFolderModal={openCreateFolderModal}
            onSaveRuleFromSelection={handleSaveRuleFromSelection}
            onScrollTop={() => {
              if (mainRef.current) mainRef.current.scrollTop = 0;
            }}
          />
        )}

        {!loading && !loadError && snapshot && view === "review" && (
          <ReviewView
            reviewEntries={reviewEntries}
            subjectFolders={subjectFolders}
            rules={snapshot.config.rules}
            destRoot={destRoot}
            busyId={busyId}
            setBusyId={setBusyId}
            setSnapshot={applySnapshot}
            setBannerError={setBannerError}
            setInfoNotice={setInfoNotice}
            onReveal={handleReveal}
            onRunCommand={runCommand}
            onOpenCreateFolderModal={openCreateFolderModal}
            onScrollTop={() => {
              if (mainRef.current) mainRef.current.scrollTop = 0;
            }}
          />
        )}

        {!loading && !loadError && snapshot && view === "duplicates" && (
          <DuplicatesView
            duplicateEntries={duplicateEntries}
            subjectFolders={subjectFolders}
            destRoot={destRoot}
            busyId={busyId}
            setBusyId={setBusyId}
            setSnapshot={applySnapshot}
            setInfoNotice={setInfoNotice}
            onReveal={handleReveal}
            onRunCommand={runCommand}
            onOpenCreateFolderModal={openCreateFolderModal}
            onScrollTop={() => {
              if (mainRef.current) mainRef.current.scrollTop = 0;
            }}
          />
        )}

        {!loading && !loadError && snapshot && view === "rules" && (
          <RulesView
            rules={snapshot.config.rules}
            subjectFolders={subjectFolders}
            destRoot={destRoot}
            draft={draft}
            setDraft={setDraft}
            ruleFormOpen={ruleFormOpen}
            setRuleFormOpen={setRuleFormOpen}
            busyId={busyId}
            setBusyId={setBusyId}
            setSnapshot={applySnapshot}
            setInfoNotice={setInfoNotice}
            onRunCommand={runCommand}
            onRuleSavedWithPendingReview={() => setPostRuleRescanPrompt(true)}
          />
        )}

        {!loading && !loadError && snapshot && view === "settings" && (
          <SettingsView
            snapshot={snapshot}
            destRoot={destRoot}
            defaultDownloadDir={defaultDownloadDir}
            isDefaultWatchedOnly={isDefaultWatchedOnly}
            selectedScanSource={selectedScanSource}
            setSelectedScanSource={setSelectedScanSource}
            watchedError={watchedError}
            setWatchedError={setWatchedError}
            busyId={busyId}
            setBusyId={setBusyId}
            setSnapshot={applySnapshot}
            setBannerError={setBannerError}
            setInfoNotice={setInfoNotice}
            onRunCommand={runCommand}
            onAddWatchedFolder={handleAddWatchedFolder}
            onResetWatchedDirs={handleResetWatchedDirs}
          />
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
