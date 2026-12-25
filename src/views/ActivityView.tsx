import { Fragment, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IconFolder, IconSearch, IconUndo } from "../components/Icons";
import {
  AppSnapshot,
  BatchAssignResult,
  formatIpcError,
  HistoryEntry,
} from "../types";
import {
  CreateFolderModalState,
  extractFolderLabel,
  formatFolderSuggestionName,
  paginate,
  PaginationBar,
  pickTopKeyword,
  RuleDraft,
  suggestKeywordClient,
} from "./viewUtils";

type ActivityFilter = "all" | "needs_review" | "sorted";
const ACTIVITY_PAGE_SIZE = 7;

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
  history: HistoryEntry[];
  reviewEntries: HistoryEntry[];
  duplicateCount: number;
  subjectFolders: string[];
  destRoot: string;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setBannerError: (msg: string | null) => void;
  setInfoNotice: (msg: string | null) => void;
  onNavigateReview: () => void;
  onNavigateDuplicates: () => void;
  onReveal: (path: string) => Promise<void>;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onOpenCreateFolderModal: (next: CreateFolderModalState) => void;
  onSaveRuleFromSelection: (draft: RuleDraft) => void;
  onScrollTop: () => void;
}

export function ActivityView({
  history,
  reviewEntries,
  duplicateCount,
  subjectFolders,
  destRoot,
  busyId,
  setBusyId,
  setSnapshot,
  setBannerError,
  setInfoNotice,
  onNavigateReview,
  onNavigateDuplicates,
  onReveal,
  onRunCommand,
  onOpenCreateFolderModal,
  onSaveRuleFromSelection,
  onScrollTop,
}: ActivityViewProps) {
  const [activitySearch, setActivitySearch] = useState("");
  const [activityFilter, setActivityFilter] = useState<ActivityFilter>("all");
  const [activityPage, setActivityPage] = useState(1);
  const [selectedActivityIds, setSelectedActivityIds] = useState<Record<string, boolean>>({});
  const [bulkMoveOpen, setBulkMoveOpen] = useState(false);
  const [bulkTarget, setBulkTarget] = useState("");
  const [bulkError, setBulkError] = useState<string | null>(null);

  const listRef = useRef<HTMLDivElement | null>(null);
  const bulkInputRef = useRef<HTMLInputElement | null>(null);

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

  function goToPage(next: number) {
    setActivityPage(next);
    onScrollTop();
    if (listRef.current) listRef.current.scrollTop = 0;
  }

  function clearBulkState() {
    setSelectedActivityIds({});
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
        clearBulkState();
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
        onSuccess: clearBulkState,
      });
      return;
    }
    await executeBulkMove(selected, existing);
  }

  function handleSaveRuleFromSelection() {
    const selected = reviewEntries.filter((e) => selectedActivityIds[e.id]);
    const kw = pickTopKeyword(selected);
    setSelectedActivityIds({});
    setBulkMoveOpen(false);
    onSaveRuleFromSelection({
      id: null,
      name: kw ? kw.toUpperCase() : "",
      folder: kw ? kw.toUpperCase() : "",
      keywords: kw,
      extensions: "",
      enabled: true,
    });
  }

  return (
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
          onClick={onNavigateReview}
        >
          <span className="stat-value stat-review">{reviewEntries.length}</span>
          <span className="stat-label">Waiting for review</span>
        </button>
        <button
          type="button"
          className="stat-card"
          onClick={onNavigateDuplicates}
        >
          <span className="stat-value stat-dup">{duplicateCount}</span>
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
                                void onReveal(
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
  );
}
