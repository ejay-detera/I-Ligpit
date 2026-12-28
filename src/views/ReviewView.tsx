import { useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IconCheck, IconFolder, IconMinus, IconPlus, IconSearch } from "../components/Icons";
import { ToastAction } from "../components/toasts";
import { fuzzyMatches } from "./search";
import {
  AppSnapshot,
  BatchAssignResult,
  formatIpcError,
  HistoryEntry,
  SubjectRule,
} from "../types";
import {
  CreateFolderModalState,
  formatFolderSuggestionName,
  inferTopicSuggestion,
  isValidFolderSuggestion,
  paginate,
  PaginationBar,
  suggestKeywordClient,
} from "./viewUtils";

const REVIEW_GROUP_PAGE_SIZE = 4;
const GROUP_COLLAPSE_LIMIT = 2;

interface ReviewGroup {
  key: string;
  keyword: string | null;
  label: string;
  entries: HistoryEntry[];
}

interface FolderSuggestion {
  name: string;
  isNew: boolean;
  learnKeyword: string | null;
}

function normalizeFolderKey(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]+/g, "");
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

interface ReviewViewProps {
  reviewEntries: HistoryEntry[];
  subjectFolders: string[];
  rules: SubjectRule[];
  destRoot: string;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setBannerError: (msg: string | null) => void;
  setInfoNotice: (msg: string | null, action?: ToastAction) => void;
  onReveal: (path: string) => Promise<void>;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onOpenCreateFolderModal: (next: CreateFolderModalState) => void;
  onUndoBatch: (entryIds: string[]) => Promise<void>;
  onScrollTop: () => void;
}

export function ReviewView({
  reviewEntries,
  subjectFolders,
  rules,
  destRoot,
  busyId,
  setBusyId,
  setSnapshot,
  setBannerError,
  setInfoNotice,
  onReveal,
  onRunCommand,
  onOpenCreateFolderModal,
  onUndoBatch,
  onScrollTop,
}: ReviewViewProps) {
  const [reviewPage, setReviewPage] = useState(1);
  const [reviewSearch, setReviewSearch] = useState("");
  const [groupChoice, setGroupChoice] = useState<Record<string, string>>({});
  const [groupSelected, setGroupSelected] = useState<Record<string, boolean>>({});
  const [groupExpanded, setGroupExpanded] = useState<Record<string, boolean>>({});
  const [groupError, setGroupError] = useState<Record<string, string>>({});
  const [rememberByGroup, setRememberByGroup] = useState<Record<string, boolean>>({});
  const [bulkMoveOpen, setBulkMoveOpen] = useState(false);
  const [bulkTarget, setBulkTarget] = useState("");
  const [bulkError, setBulkError] = useState<string | null>(null);

  const listRef = useRef<HTMLDivElement | null>(null);
  const bulkInputRef = useRef<HTMLInputElement | null>(null);
  const groupInputRefs = useRef<Record<string, HTMLInputElement | null>>({});

  const filteredReviewEntries = useMemo(
    () =>
      reviewEntries.filter((entry) =>
        fuzzyMatches(reviewSearch, [
          entry.file_name,
          entry.destination_path,
          entry.reason,
          ...(entry.suggested_folders ?? []),
        ]),
      ),
    [reviewEntries, reviewSearch],
  );
  const reviewGroups = useMemo(
    () => buildReviewGroups(filteredReviewEntries),
    [filteredReviewEntries],
  );
  const reviewGroupSlice = paginate(reviewGroups, reviewPage, REVIEW_GROUP_PAGE_SIZE);
  const selectedFilteredEntries = useMemo(
    () => filteredReviewEntries.filter((entry) => groupSelected[entry.id]),
    [filteredReviewEntries, groupSelected],
  );
  const allFilteredSelected =
    filteredReviewEntries.length > 0 &&
    selectedFilteredEntries.length === filteredReviewEntries.length;
  const partiallyFilteredSelected =
    selectedFilteredEntries.length > 0 && !allFilteredSelected;

  function toggleSelectAllFiltered(checked: boolean) {
    setGroupSelected((prev) => {
      const next = { ...prev };
      for (const entry of filteredReviewEntries) {
        if (checked) next[entry.id] = true;
        else delete next[entry.id];
      }
      return next;
    });
    if (!checked) {
      setBulkMoveOpen(false);
      setBulkTarget("");
      setBulkError(null);
    }
  }

  async function handleBulkMoveAll() {
    if (selectedFilteredEntries.length === 0) {
      setBulkError("Select at least one file first.");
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
        entries: selectedFilteredEntries,
        learnKeyword: null,
        saveRule: false,
        sourceKey: "__all__",
        onSuccess: () => {
          clearGroupMoved("__all__", selectedFilteredEntries);
          setBulkMoveOpen(false);
          setBulkTarget("");
          setBulkError(null);
        },
      });
      return;
    }
    await executeGroupMove("__all__", selectedFilteredEntries, existing, null);
    setBulkMoveOpen(false);
    setBulkTarget("");
  }

  function goToPage(next: number) {
    setReviewPage(next);
    onScrollTop();
    if (listRef.current) listRef.current.scrollTop = 0;
  }

  function clearGroupMoved(groupKey: string, targets: HistoryEntry[]) {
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
    setRememberByGroup((prev) => {
      const next = { ...prev };
      delete next[groupKey];
      return next;
    });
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
        clearGroupMoved(groupKey, targets);
        setInfoNotice(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"} to ${targetFolder}/${learnKw ? ` and learned "${learnKw}"` : ""}`,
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
    const existing = subjectFolders.find(
      (folder) => folder.toLowerCase() === rawTarget.toLowerCase(),
    );
    if (!existing) {
      onOpenCreateFolderModal({
        mode: "review",
        targetName: rawTarget,
        entries: targets,
        learnKeyword: group.keyword,
        saveRule: Boolean(rememberByGroup[group.key] && group.keyword),
        sourceKey: group.key,
        onSuccess: () => clearGroupMoved(group.key, targets),
      });
      return;
    }
    const learnKw = rememberByGroup[group.key] && group.keyword ? group.keyword : null;
    await executeGroupMove(group.key, targets, existing, learnKw);
  }

  return (
    <section className="panel panel-paged panel-transparent" aria-label="Items needing review">
      {reviewEntries.length > 0 && (
        <div className="search-wrap">
          <span className="search-icon" aria-hidden="true">
            <IconSearch />
          </span>
          <label className="sr-only" htmlFor="review-search">
            Search files needing review
          </label>
          <input
            id="review-search"
            type="search"
            className="search-input"
            placeholder="Search files, folders, or reason"
            value={reviewSearch}
            onChange={(e) => {
              setReviewSearch(e.target.value);
              setReviewPage(1);
            }}
          />
        </div>
      )}
      {reviewEntries.length === 0 ? (
        <div className="panel empty-state">
          <IconCheck />
          <h2>Nothing waiting in Not sure</h2>
          <p>
            When I-Ligpit reads a file it cannot match confidently, it routes it to{" "}
            {destRoot}\Not sure and notifies you here.
          </p>
        </div>
      ) : filteredReviewEntries.length === 0 ? (
        <div className="panel empty-state">
          <IconSearch />
          <h2>No files match this search</h2>
          <p>Try clearing the search query.</p>
        </div>
      ) : (
        <>
          <div className="bulk-select-bar">
            <label className="review-group-select-all">
              <input
                type="checkbox"
                checked={allFilteredSelected}
                ref={(el) => {
                  if (el) el.indeterminate = partiallyFilteredSelected;
                }}
                aria-label={`Select all ${filteredReviewEntries.length} files needing review`}
                onChange={(e) => toggleSelectAllFiltered(e.target.checked)}
              />
              <span>
                Select all ({filteredReviewEntries.length} file
                {filteredReviewEntries.length === 1 ? "" : "s"})
              </span>
            </label>
          </div>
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
              const suggestions = buildFolderSuggestions(group, subjectFolders, rules);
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
                          <span className="review-file-meta">
                            <span className="review-file-name" title={entry.destination_path}>
                              {entry.file_name}
                            </span>
                            {entry.reason && (
                              <span className="review-file-reason" title={entry.reason}>
                                {entry.reason}
                              </span>
                            )}
                          </span>
                        </label>
                        <div className="row-actions">
                          <button
                            type="button"
                            className="btn btn-quiet btn-sm"
                            title="Show in Explorer"
                            aria-label={`Show ${entry.file_name} in Explorer`}
                            onClick={() => void onReveal(entry.destination_path)}
                          >
                            <IconFolder />
                          </button>
                          {!entry.from_disk && (
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm"
                              disabled={busyId === entry.id}
                              onClick={() =>
                                void onRunCommand(entry.id, () =>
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

                  {(hiddenCount > 0 || group.keyword) && (
                    <div className="review-group-footer">
                      {hiddenCount > 0 && (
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
                      )}
                      {group.keyword && (
                        <label className="learn-check">
                          <input
                            type="checkbox"
                            checked={Boolean(rememberByGroup[group.key])}
                            onChange={(e) =>
                              setRememberByGroup((prev) => ({
                                ...prev,
                                [group.key]: e.target.checked,
                              }))
                            }
                          />
                          <span>Remember "{group.keyword}" as a rule</span>
                        </label>
                      )}
                    </div>
                  )}
                </article>
              );
            })}
          </div>

          <PaginationBar
            standalone
            page={reviewGroupSlice.page}
            totalPages={reviewGroupSlice.totalPages}
            start={reviewGroupSlice.start}
            end={reviewGroupSlice.end}
            total={reviewGroupSlice.total}
            unit="groups"
            onPageChange={goToPage}
          />

          {selectedFilteredEntries.length > 0 && (
            <div className="bulk-bar" role="region" aria-label="Bulk selection actions">
              <div className="bulk-bar-left">
                <span>
                  {selectedFilteredEntries.length} file
                  {selectedFilteredEntries.length === 1 ? "" : "s"} selected
                </span>
                <button
                  type="button"
                  className="bulk-clear-btn"
                  onClick={() => toggleSelectAllFiltered(false)}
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
                      void handleBulkMoveAll();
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
                      disabled={busyId === "group-__all__"}
                    >
                      {busyId === "group-__all__" ? "Moving..." : "Confirm move"}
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
    </section>
  );
}
