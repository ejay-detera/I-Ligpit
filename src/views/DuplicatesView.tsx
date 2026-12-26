import { useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IconCopy, IconSearch } from "../components/Icons";
import { AppSnapshot, formatIpcError, HistoryEntry } from "../types";
import { fuzzyMatches } from "./search";
import {
  baseName,
  CreateFolderModalState,
  extractFolderLabel,
  paginate,
  PaginationBar,
} from "./viewUtils";

const DUP_PAGE_SIZE = 4;

interface DuplicatesViewProps {
  duplicateEntries: HistoryEntry[];
  subjectFolders: string[];
  destRoot: string;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setInfoNotice: (msg: string | null) => void;
  onReveal: (path: string) => Promise<void>;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onOpenCreateFolderModal: (next: CreateFolderModalState) => void;
  onScrollTop: () => void;
}

export function DuplicatesView({
  duplicateEntries,
  subjectFolders,
  destRoot,
  busyId,
  setBusyId,
  setSnapshot,
  setInfoNotice,
  onReveal,
  onRunCommand,
  onOpenCreateFolderModal,
  onScrollTop,
}: DuplicatesViewProps) {
  const [dupPage, setDupPage] = useState(1);
  const [dupSearch, setDupSearch] = useState("");
  const [dupMoveOpenId, setDupMoveOpenId] = useState<string | null>(null);
  const [dupChoice, setDupChoice] = useState<Record<string, string>>({});
  const [dupError, setDupError] = useState<Record<string, string>>({});
  const [dupConfirmDeleteId, setDupConfirmDeleteId] = useState<string | null>(null);
  const [dupMissingOrigId, setDupMissingOrigId] = useState<string | null>(null);

  const listRef = useRef<HTMLDivElement | null>(null);
  const filteredDuplicates = useMemo(
    () =>
      duplicateEntries.filter((entry) =>
        fuzzyMatches(dupSearch, [
          entry.file_name,
          entry.destination_path,
          entry.duplicate_of,
          entry.reason,
        ]),
      ),
    [duplicateEntries, dupSearch],
  );
  const dupSlice = paginate(filteredDuplicates, dupPage, DUP_PAGE_SIZE);

  function goToPage(next: number) {
    setDupPage(next);
    onScrollTop();
    if (listRef.current) listRef.current.scrollTop = 0;
  }

  function clearDuplicateMoveState(entryId: string) {
    setDupMoveOpenId(null);
    setDupChoice((prev) => {
      const next = { ...prev };
      delete next[entryId];
      return next;
    });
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
      clearDuplicateMoveState(entry.id);
      setInfoNotice(`Moved "${entry.file_name}" to ${targetFolder}/`);
    } catch (err) {
      setDupError((prev) => ({ ...prev, [entry.id]: formatIpcError(err) }));
    } finally {
      setBusyId(null);
    }
  }

  async function handleAssignDuplicate(entry: HistoryEntry) {
    const rawTarget = (dupChoice[entry.id] ?? "").trim();
    if (!rawTarget) {
      setDupError((prev) => ({
        ...prev,
        [entry.id]: "Type or pick a folder name first.",
      }));
      return;
    }
    const existing = subjectFolders.find(
      (folder) => folder.toLowerCase() === rawTarget.toLowerCase(),
    );
    if (!existing) {
      onOpenCreateFolderModal({
        mode: "duplicate",
        targetName: rawTarget,
        entries: [entry],
        learnKeyword: null,
        saveRule: false,
        sourceKey: entry.id,
        onSuccess: () => clearDuplicateMoveState(entry.id),
      });
      return;
    }
    await executeAssignDuplicate(entry, existing);
  }

  async function handleDeleteDuplicate(entry: HistoryEntry, force = false) {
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
        force,
      });
      setSnapshot(snap);
      setDupConfirmDeleteId(null);
      setDupMissingOrigId(null);
      setInfoNotice(`Moved "${entry.file_name}" to Windows Recycle Bin.`);
    } catch (err) {
      const msg = formatIpcError(err);
      setDupError((prev) => ({ ...prev, [entry.id]: msg }));
      if (msg.includes("Original file is missing")) {
        setDupMissingOrigId(entry.id);
      }
    } finally {
      setBusyId(null);
    }
  }

  return (
    <section className="panel panel-paged panel-transparent" aria-label="Flagged duplicates">
      {duplicateEntries.length > 0 && (
        <div className="search-wrap">
          <span className="search-icon" aria-hidden="true">
            <IconSearch />
          </span>
          <label className="sr-only" htmlFor="dup-search">
            Search duplicates
          </label>
          <input
            id="dup-search"
            type="search"
            className="search-input"
            placeholder="Search duplicates, originals, or reason"
            value={dupSearch}
            onChange={(e) => {
              setDupSearch(e.target.value);
              setDupPage(1);
            }}
          />
        </div>
      )}
      {duplicateEntries.length === 0 ? (
        <div className="panel empty-state">
          <IconCopy />
          <h2>No duplicates flagged</h2>
          <p>
            Files with identical SHA-256 content are moved to {destRoot}\_Duplicates and
            never deleted automatically.
          </p>
        </div>
      ) : filteredDuplicates.length === 0 ? (
        <div className="panel empty-state">
          <IconSearch />
          <h2>No duplicates match this search</h2>
          <p>Try clearing the search query.</p>
        </div>
      ) : (
        <>
          <div ref={listRef} className="dup-list">
            {dupSlice.items.map((entry) => {
              const keepName = entry.duplicate_of
                ? baseName(entry.duplicate_of)
                : "Original not recorded";
              const keepPath = entry.duplicate_of
                ? extractFolderLabel(entry.duplicate_of, destRoot)
                : "Added outside I-Ligpit";
              const copyPath = extractFolderLabel(entry.destination_path, destRoot);
              const moveOpen = dupMoveOpenId === entry.id;
              const rawDupChoice = dupChoice[entry.id] ?? "";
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
                        onClick={() => void onReveal(entry.destination_path)}
                      >
                        Show
                      </button>
                      {entry.duplicate_of && (
                        <button
                          type="button"
                          className="btn btn-sm btn-quiet"
                          onClick={() => void onReveal(entry.duplicate_of!)}
                        >
                          Show original
                        </button>
                      )}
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
                            void onRunCommand(entry.id, () =>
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
                            onClick={() =>
                              void handleDeleteDuplicate(entry, dupMissingOrigId === entry.id)
                            }
                          >
                            {dupMissingOrigId === entry.id ? "Recycle anyway" : "Confirm"}
                          </button>
                          <button
                            type="button"
                            className="btn btn-sm"
                            disabled={busyId === entry.id}
                            onClick={() => {
                              setDupConfirmDeleteId(null);
                              setDupMissingOrigId(null);
                            }}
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
            onPageChange={goToPage}
          />
        </>
      )}
    </section>
  );
}
