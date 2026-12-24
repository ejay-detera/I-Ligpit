import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  BrandMark,
  IconAlert,
  IconCheck,
  IconCopy,
  IconEye,
  IconFolder,
  IconPause,
  IconPlay,
  IconRefresh,
  IconUndo,
} from "../components/Icons";
import {
  ActionStatus,
  AppSnapshot,
  DropBatchSummary,
  formatIpcError,
} from "../types";
import "../App.css";
import "./popover.css";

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

function formatBatchSummary(s: DropBatchSummary): string {
  const parts: string[] = [];
  if (s.moved > 0) parts.push(`${s.moved} sorted`);
  if (s.dry_run > 0) parts.push(`${s.dry_run} previewed`);
  if (s.needs_review > 0) parts.push(`${s.needs_review} Not sure`);
  if (s.duplicate > 0) parts.push(`${s.duplicate} duplicate`);
  if (s.skipped_folders > 0) parts.push(`${s.skipped_folders} folder skipped`);
  if (s.skipped_over_limit > 0) parts.push(`${s.skipped_over_limit} over max 10`);
  if (s.skipped_invalid > 0) parts.push(`${s.skipped_invalid} invalid skipped`);
  if (s.errors.length > 0) parts.push(`${s.errors.length} error`);
  return parts.length > 0 ? parts.join(" · ") : "No sortable files in drop";
}

export default function PopoverApp() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [batchNote, setBatchNote] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const loadState = useCallback(async () => {
    try {
      const snap = await invoke<AppSnapshot>("get_state");
      setSnapshot(snap);
      setError(null);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }, []);

  useEffect(() => {
    void loadState();

    const listeners: Promise<() => void>[] = [
      listen<AppSnapshot>("snapshelf://state-changed", (e) => {
        setSnapshot(e.payload);
      }),
      listen<DropBatchSummary>("snapshelf://drop-batch-result", (e) => {
        setBatchNote(formatBatchSummary(e.payload));
      }),
    ];

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        void invoke("hide_popover").catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      for (const p of listeners) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [loadState]);

  async function runAction(id: string, fn: () => Promise<AppSnapshot>) {
    setBusy(id);
    setError(null);
    try {
      const snap = await fn();
      setSnapshot(snap);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setBusy(null);
    }
  }

  const openFullApp = (view?: string) => {
    void invoke("open_main_window", { view: view ?? null }).catch((err) => {
      setError(formatIpcError(err));
    });
  };

  const recent = snapshot?.history.slice(0, 3) ?? [];
  const stateLine = !snapshot
    ? "Loading..."
    : snapshot.config.paused
      ? "Paused"
      : snapshot.config.dry_run
        ? "Dry-run preview"
        : "Watching locally";

  return (
    <div className="popover-shell">
      <header className="popover-header">
        <div className="popover-brand">
          <BrandMark className="popover-mark" />
          <div>
            <h1>Snappy</h1>
            <p>{stateLine}</p>
          </div>
        </div>
        <button
          type="button"
          className="btn btn-primary popover-open-btn"
          onClick={() => openFullApp()}
        >
          Open full app
        </button>
      </header>

      {snapshot && snapshot.pending_review_count > 0 && (
        <button
          type="button"
          className="popover-notice popover-review"
          onClick={() => openFullApp("review")}
        >
          <span className="banner-text">
            <IconAlert />
            <span>
              {snapshot.pending_review_count} file
              {snapshot.pending_review_count === 1 ? "" : "s"} waiting in Not sure
            </span>
          </span>
          <span className="popover-link-label">Review</span>
        </button>
      )}

      {batchNote && (
        <div className="popover-notice popover-batch" role="status">
          <span>{batchNote}</span>
          <button
            type="button"
            className="btn-quiet-sm"
            onClick={() => setBatchNote(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {error && (
        <div className="popover-notice popover-error" role="alert">
          <span>{error}</span>
        </div>
      )}

      <div className="popover-controls">
        <button
          type="button"
          className="btn popover-ctrl"
          disabled={!snapshot || snapshot.config.paused || busy === "scan"}
          onClick={() => void runAction("scan", () => invoke<AppSnapshot>("scan_now"))}
        >
          <IconRefresh />
          <span>{busy === "scan" ? "Scanning" : "Scan now"}</span>
        </button>

        <button
          type="button"
          className={`btn popover-ctrl ${snapshot?.config.paused ? "is-toggled" : ""}`}
          disabled={!snapshot || busy === "pause"}
          onClick={() =>
            snapshot &&
            void runAction("pause", () =>
              invoke<AppSnapshot>("set_paused", { paused: !snapshot.config.paused }),
            )
          }
        >
          {snapshot?.config.paused ? <IconPlay /> : <IconPause />}
          <span>{snapshot?.config.paused ? "Resume" : "Pause"}</span>
        </button>

        <label className="popover-toggle">
          <span>Dry-run</span>
          <input
            type="checkbox"
            checked={snapshot?.config.dry_run ?? true}
            disabled={!snapshot || busy === "dry"}
            onChange={(e) =>
              void runAction("dry", () =>
                invoke<AppSnapshot>("set_dry_run", { enabled: e.target.checked }),
              )
            }
          />
        </label>

        <label className="popover-toggle">
          <span>Patrol</span>
          <input
            type="checkbox"
            checked={snapshot?.config.mascot.mode === "patrol"}
            disabled={!snapshot || busy === "patrol"}
            onChange={(e) =>
              void runAction("patrol", () =>
                invoke<AppSnapshot>("set_mascot_settings", {
                  mode: e.target.checked ? "patrol" : "stand",
                }),
              )
            }
          />
        </label>
      </div>

      <section className="popover-recent" aria-label="Recent activity">
        <div className="popover-section-title">Recent moves</div>
        {recent.length === 0 ? (
          <p className="popover-empty">
            No moves yet. Drop up to 10 files onto Snappy or click Scan now.
          </p>
        ) : (
          <div className="popover-list">
            {recent.map((entry) => {
              const canUndo = !entry.undone && entry.status !== "dry_run";
              return (
                <div key={entry.id} className="popover-row">
                  <div className="popover-row-main">
                    <span className="popover-filename" title={entry.file_name}>
                      {entry.file_name}
                    </span>
                    <span className={`status-label status-${entry.status}`}>
                      <StatusIcon status={entry.status} />
                      <span>{statusLabel(entry.status)}</span>
                    </span>
                  </div>
                  {canUndo && (
                    <button
                      type="button"
                      className="btn popover-undo-btn"
                      disabled={busy === entry.id}
                      onClick={() =>
                        void runAction(entry.id, () =>
                          invoke<AppSnapshot>("undo_move", { entryId: entry.id }),
                        )
                      }
                    >
                      <IconUndo />
                      <span>Undo</span>
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>

      <footer className="popover-footer">
        <button
          type="button"
          className="btn-quiet-sm"
          onClick={() =>
            void invoke("open_destination_root").catch((err) => setError(formatIpcError(err)))
          }
        >
          <IconFolder />
          <span>Open folder</span>
        </button>
        <button
          type="button"
          className="btn-quiet-sm"
          onClick={() => openFullApp("rules")}
        >
          <span>Rules &amp; setup</span>
        </button>
      </footer>
    </div>
  );
}
