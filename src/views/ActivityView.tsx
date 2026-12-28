import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IconFolder, IconInfo, IconSearch, IconUndo } from "../components/Icons";
import {
  AppSnapshot,
  BatchAssignResult,
  formatIpcError,
  HistoryEntry,
  ScanProgress,
  SubjectFolderInfo,
} from "../types";
import { ToastAction } from "../components/toasts";
import { buildActivityRows, pickFolders } from "./activityData";
import { ActivityHero } from "./ActivityHero";
import { fuzzyMatches } from "./search";
import {
  baseName,
  CreateFolderModalState,
  extractFolderLabel,
  formatFolderSuggestionName,
  paginate,
  PaginationBar,
  pickTopKeyword,
  RuleDraft,
  suggestTopicOrCourseKeyword,
  undoneDestinationInfo,
} from "./viewUtils";

type ActivityFilter = "all" | "needs_review" | "sorted";
const ACTIVITY_PAGE_SIZE = 7;

interface FolderCountState {
  loading: boolean;
  count?: number;
  error?: string;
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

interface ActivityViewProps {
  snapshot: AppSnapshot;
  scanProgress: ScanProgress | null;
  history: HistoryEntry[];
  reviewEntries: HistoryEntry[];
  subjectFolders: string[];
  destRoot: string;
  watchedDirsList: string[];
  defaultDownloadDir: string | null;
  activeScanSource: string;
  isDefaultWatchedOnly: boolean;
  newlyMovedIds: Set<string>;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setBannerError: (msg: string | null) => void;
  setInfoNotice: (msg: string | null, action?: ToastAction) => void;
  onSelectScanSource: (val: string) => void;
  onAddWatchedFolder: () => void;
  onResetWatchedDirs: () => void;
  onChangeDestinationRoot: () => void;
  onScanNow: () => void;
  onResumeSorting: () => void;
  onEnableAutoMove: () => void;
  onViewProgress: () => void;
  onNavigateRules: () => void;
  onNavigateSettings: () => void;
  onReveal: (path: string, retryable?: boolean) => Promise<void>;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onOpenCreateFolderModal: (next: CreateFolderModalState) => void;
  onSaveRuleFromSelection: (draft: RuleDraft) => void;
  onUndoBatch: (entryIds: string[]) => Promise<void>;
  onScrollTop: () => void;
}

export function ActivityView({
  snapshot,
  scanProgress,
  history,
  reviewEntries,
  subjectFolders,
  destRoot,
  watchedDirsList,
  defaultDownloadDir,
  activeScanSource,
  isDefaultWatchedOnly,
  newlyMovedIds,
  busyId,
  setBusyId,
  setSnapshot,
  setBannerError,
  setInfoNotice,
  onSelectScanSource,
  onAddWatchedFolder,
  onResetWatchedDirs,
  onChangeDestinationRoot,
  onScanNow,
  onResumeSorting,
  onEnableAutoMove,
  onViewProgress,
  onNavigateRules,
  onNavigateSettings,
  onReveal,
  onRunCommand,
  onOpenCreateFolderModal,
  onSaveRuleFromSelection,
  onUndoBatch,
  onScrollTop,
}: ActivityViewProps) {
  const [activitySearch, setActivitySearch] = useState("");
  const [activityFilter, setActivityFilter] = useState<ActivityFilter>("all");
  const [activityPage, setActivityPage] = useState(1);
  const [selectedActivityIds, setSelectedActivityIds] = useState<Record<string, boolean>>({});
  const [bulkMoveOpen, setBulkMoveOpen] = useState(false);
  const [bulkTarget, setBulkTarget] = useState("");
  const [bulkError, setBulkError] = useState<string | null>(null);
  const [folderCounts, setFolderCounts] = useState<Record<string, FolderCountState>>({});

  const listRef = useRef<HTMLDivElement | null>(null);
  const bulkInputRef = useRef<HTMLInputElement | null>(null);

  const featuredFolders = useMemo(
    () => pickFolders(history, subjectFolders, destRoot),
    [history, subjectFolders, destRoot],
  );
  const featuredFoldersKey = featuredFolders.join("\0");
  const historyFoldersKey = useMemo(
    () =>
      history
        .map((e) => `${e.id}:${e.status}:${e.undone ? 1 : 0}:${e.destination_path}`)
        .join("\n"),
    [history],
  );

  useEffect(() => {
    if (featuredFolders.length === 0) {
      setFolderCounts({});
      return;
    }
    let active = true;
    setFolderCounts((prev) => {
      const next: Record<string, FolderCountState> = {};
      for (const name of featuredFolders) {
        next[name] = { loading: true, count: prev[name]?.count };
      }
      return next;
    });

    for (const name of featuredFolders) {
      void invoke<SubjectFolderInfo>("inspect_subject_folder", { name })
        .then((info) => {
          if (!active) return;
          setFolderCounts((prev) => ({
            ...prev,
            [name]: { loading: false, count: info.file_count },
          }));
        })
        .catch((err) => {
          if (!active) return;
          setFolderCounts((prev) => ({
            ...prev,
            [name]: { loading: false, error: formatIpcError(err) },
          }));
        });
    }

    return () => {
      active = false;
    };
  }, [featuredFoldersKey, historyFoldersKey]);

  const filteredActivity = useMemo(() => {
    return history.filter((entry) => {
      if (activityFilter === "needs_review" && !(entry.status === "needs_review" && !entry.undone)) {
        return false;
      }
      if (activityFilter === "sorted" && entry.status !== "moved") {
        return false;
      }
      const displayName =
        entry.status !== "dry_run" && entry.destination_path
          ? baseName(entry.destination_path) || entry.file_name
          : entry.file_name;
      const returnedFolder =
        entry.undone || entry.status === "undone"
          ? undoneDestinationInfo(entry.returned_to ?? entry.source_path, watchedDirsList).folderName
          : null;
      return fuzzyMatches(activitySearch, [
        entry.file_name,
        displayName,
        entry.destination_path,
        returnedFolder,
        entry.reason,
      ]);
    });
  }, [history, activityFilter, activitySearch, watchedDirsList]);

  const visibleSelectedReviewEntries = useMemo(() => {
    const visibleIds = new Set(filteredActivity.map((e) => e.id));
    return reviewEntries.filter((e) => visibleIds.has(e.id) && selectedActivityIds[e.id]);
  }, [filteredActivity, reviewEntries, selectedActivityIds]);

  const selectedReviewCount = visibleSelectedReviewEntries.length;

  const activityRows = useMemo(
    () => buildActivityRows(filteredActivity, activityFilter === "all"),
    [filteredActivity, activityFilter],
  );

  const activitySlice = paginate(activityRows, activityPage, ACTIVITY_PAGE_SIZE);

  function goToPage(next: number) {
    setActivityPage(next);
    onScrollTop();
    if (listRef.current) listRef.current.scrollTop = 0;
  }

  function clearBulkState(targets?: HistoryEntry[]) {
    setSelectedActivityIds((prev) => {
      if (!targets) return {};
      const next = { ...prev };
      for (const item of targets) delete next[item.id];
      return next;
    });
    setBulkMoveOpen(false);
    setBulkTarget("");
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
        setInfoNotice(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"} to ${targetFolder}/`,
          res.moved_ids.length > 0
            ? { label: "Undo", onClick: () => void onUndoBatch(res.moved_ids) }
            : undefined,
        );
      }
      if (res.errors.length > 0) {
        const msg =
          res.moved > 0
            ? `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`
            : res.errors[0];
        setBulkError(msg);
        setBannerError(msg);
      } else {
        clearBulkState(selected);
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
    const selected = visibleSelectedReviewEntries;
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
    const existing = subjectFolders.find(
      (folder) => folder.toLowerCase() === rawTarget.toLowerCase(),
    );
    if (!existing) {
      onOpenCreateFolderModal({
        mode: "review",
        targetName: rawTarget,
        entries: selected,
        learnKeyword: pickTopKeyword(selected) || null,
        saveRule: false,
        sourceKey: "bulk",
        onSuccess: () => clearBulkState(selected),
      });
      return;
    }
    await executeBulkMove(selected, existing);
  }

  function handleSaveRuleFromSelection() {
    const selected = visibleSelectedReviewEntries;
    const kw = pickTopKeyword(selected);
    clearBulkState(selected);
    onSaveRuleFromSelection({
      id: null,
      name: kw ? kw.toUpperCase() : "",
      folder: kw ? kw.toUpperCase() : "",
      keywords: kw,
      extensions: "",
      enabled: true,
    });
  }

  const trimmedRoot = destRoot.replace(/[\\/]+$/, "");

  return (
    <>
      <h1 className="sr-only">Activity</h1>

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

      <ActivityHero
        snapshot={snapshot}
        scanProgress={scanProgress}
        busyId={busyId}
        watchedDirsList={watchedDirsList}
        defaultDownloadDir={defaultDownloadDir}
        activeScanSource={activeScanSource}
        isDefaultWatchedOnly={isDefaultWatchedOnly}
        destRoot={destRoot}
        onSelectScanSource={onSelectScanSource}
        onAddWatchedFolder={onAddWatchedFolder}
        onResetWatchedDirs={onResetWatchedDirs}
        onChangeDestinationRoot={onChangeDestinationRoot}
        onScanNow={onScanNow}
        onResumeSorting={onResumeSorting}
        onEnableAutoMove={onEnableAutoMove}
        onOpenSettings={onNavigateSettings}
        onViewProgress={onViewProgress}
      />

      <div className="section-head" data-tour="folders">
        <h3>Folders</h3>
        <button type="button" className="link link-btn" onClick={onNavigateRules}>
          See all
        </button>
      </div>

      {featuredFolders.length === 0 ? (
        <div className="folder-empty-line" data-tour="folders">
          <span>No folders yet. Add a subject rule to create one.</span>
          <button type="button" className="btn btn-sm" onClick={onNavigateRules}>
            Subject rules
          </button>
        </div>
      ) : (
        <div className="folder-grid" data-tour="folders">
          {featuredFolders.map((name, idx) => {
            const info = folderCounts[name];
            const isLoading = !info || info.loading;
            const hasErr = Boolean(info?.error);
            const count = info?.count;
            const countLabel = isLoading
              ? "..."
              : hasErr
                ? "Count unavailable"
                : `${count ?? 0} ${(count ?? 0) === 1 ? "file" : "files"}`;
            const ariaLabel = isLoading
              ? `Show ${name} in Explorer`
              : hasErr
                ? `Show ${name} in Explorer, count unavailable`
                : `Show ${name} in Explorer, ${count ?? 0} ${(count ?? 0) === 1 ? "file" : "files"}`;
            return (
              <button
                key={name}
                type="button"
                className="folder-card"
                style={{ "--tab": `var(--folder-tab-${(idx % 4) + 1})` } as React.CSSProperties}
                aria-label={ariaLabel}
                onClick={() => void onReveal(`${trimmedRoot}\\${name}`)}
              >
                <span className="folder-name" title={name}>
                  {name}
                </span>
                <span className="folder-count" title={info?.error ?? undefined}>
                  {countLabel}
                </span>
              </button>
            );
          })}
        </div>
      )}

      <div className="section-head" data-tour="activity">
        <h3>Recent activity</h3>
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

      <section className="panel panel-activity" data-tour="activity" aria-label="Activity history">
        {activityRows.length === 0 ? (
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
              {activitySlice.items.map((row, idx) => {
                const entry = row.entry;
                const bucket = dayBucketLabel(row.timestampMs);
                const prevBucket =
                  idx > 0 ? dayBucketLabel(activitySlice.items[idx - 1].timestampMs) : null;
                const badge = getFileBadge(entry.file_name);
                const displayName =
                  entry.status !== "dry_run" && entry.destination_path
                    ? baseName(entry.destination_path) || entry.file_name
                    : entry.file_name;
                if (row.kind === "undo") {
                  const lost = snapshot?.lost_undone_ids?.includes(entry.id);
                  const undoLabel = lost
                    ? "Moved or deleted"
                    : `Back in ${undoneDestinationInfo(entry.returned_to ?? entry.source_path, watchedDirsList).folderName}`;
                  return (
                    <Fragment key={row.key}>
                      {bucket !== prevBucket && <div className="day-header">{bucket}</div>}
                      <div className="activity-row is-undo-event">
                        <div className="activity-left">
                          <input
                            type="checkbox"
                            checked={false}
                            disabled
                            aria-label={`Undid ${displayName}`}
                          />
                          <span className={`file-badge ${badge.cls}`}>{badge.label}</span>
                          <span className="activity-name" title={`Undid: ${displayName}`}>
                            Undid: {displayName}
                          </span>
                        </div>
                        <div className="activity-right">
                          <span className="activity-dest is-undone" title={entry.reason}>
                            <span>{undoLabel}</span>
                          </span>
                          <span className="activity-time">{formatTime(row.timestampMs)}</span>
                          <div className="activity-actions" />
                        </div>
                      </div>
                    </Fragment>
                  );
                }
                const isReview = entry.status === "needs_review" && !entry.undone;
                const isSelected = Boolean(selectedActivityIds[entry.id]);
                const suggested = isReview ? suggestTopicOrCourseKeyword(entry.file_name) : null;
                const displayTitle =
                  displayName !== entry.file_name
                    ? `${displayName} (from ${entry.file_name})`
                    : entry.file_name;
                const folderLabel = extractFolderLabel(entry.destination_path, destRoot);
                const canUndo = !entry.undone && !entry.from_disk && entry.status !== "dry_run";
                const isNewMoved = newlyMovedIds.has(entry.id);
                return (
                  <Fragment key={row.key}>
                    {bucket !== prevBucket && <div className="day-header">{bucket}</div>}
                    <div
                      className={`activity-row ${isSelected ? "is-selected" : ""} ${isNewMoved ? "is-new-moved" : ""}`}
                    >
                      <div className="activity-left">
                        <input
                          type="checkbox"
                          checked={isSelected}
                          disabled={!isReview}
                          aria-label={
                            isReview
                              ? `Select ${displayName} for bulk action`
                              : `${displayName} already processed`
                          }
                          onChange={(e) =>
                            setSelectedActivityIds((prev) => ({
                              ...prev,
                              [entry.id]: e.target.checked,
                            }))
                          }
                        />
                        <span className={`file-badge ${badge.cls}`}>{badge.label}</span>
                        <span className="activity-name" title={displayTitle}>
                          {displayName}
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
                        {(entry.undone || entry.status === "undone") && (() => {
                          const info = snapshot?.lost_undone_ids?.includes(entry.id)
                            ? {
                                label: "Moved or deleted",
                                tooltip: "Iggy put this file back, but it is not there anymore.",
                              }
                            : (() => {
                                const found = undoneDestinationInfo(
                                  entry.returned_to ?? entry.source_path,
                                  watchedDirsList,
                                );
                                return { label: `Back in ${found.folderName}`, tooltip: found.tooltip };
                              })();
                          return (
                            <span className="activity-dest is-undone">
                              <span>{info.label}</span>
                              <span
                                className="info-tip-wrap"
                                tabIndex={0}
                                role="note"
                                aria-label={info.tooltip}
                              >
                                <IconInfo className="info-tip-icon" />
                                <span className="info-tip" role="tooltip">
                                  {info.tooltip}
                                </span>
                              </span>
                            </span>
                          );
                        })()}
                        <span className="activity-time">{formatTime(entry.timestamp_ms)}</span>
                        <div className="activity-actions">
                          {entry.status !== "dry_run" &&
                            !snapshot?.lost_undone_ids?.includes(entry.id) && (
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm"
                              title="Show in Explorer"
                              aria-label={`Show ${entry.file_name} in Explorer`}
                              onClick={() =>
                                void onReveal(
                                  entry.undone
                                    ? (entry.returned_to ?? entry.source_path)
                                    : entry.destination_path,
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
                                void onRunCommand(entry.id, () =>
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
              onPageChange={goToPage}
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
                clearBulkState(visibleSelectedReviewEntries);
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
                setBulkError(null);
                setBulkMoveOpen((open) => {
                  const next = !open;
                  if (next) {
                    setBulkTarget("");
                    requestAnimationFrame(() => bulkInputRef.current?.focus());
                  }
                  return next;
                });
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
  );
}
