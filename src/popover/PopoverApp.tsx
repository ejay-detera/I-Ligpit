import { useCallback, useEffect, useRef, useState } from "react";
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
import { ToggleSwitch } from "../components/ToggleSwitch";
import {
  ActionStatus,
  AppSnapshot,
  DropBatchSummary,
  formatIpcError,
  ScanProgress,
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
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const snapshotRef = useRef<AppSnapshot | null>(null);

  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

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
      listen<ScanProgress>("snapshelf://scan-progress", (e) => {
        setScanProgress(e.payload);
      }),
    ];

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        void invoke("hide_popover").catch(() => {});
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z" && !e.shiftKey) {
        const tag = (document.activeElement?.tagName ?? "").toLowerCase();
        if (tag === "input" || tag === "textarea" || tag === "select") return;
        const latest = snapshotRef.current?.history.find(
          (item) => !item.undone && !item.from_disk && item.status !== "dry_run",
        );
        if (!latest) return;
        e.preventDefault();
        void runAction(latest.id, async () => {
          const snap = await invoke<AppSnapshot>("undo_move", { entryId: latest.id });
          setBatchNote(`Restored "${latest.file_name}"`);
          return snap;
        });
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

  async function triggerScan() {
    setError(null);
    try {
      const progress = await invoke<ScanProgress>("scan_now");
      setScanProgress(progress);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }

  const isScanning = Boolean(scanProgress?.active);

  const openFullApp = (view?: string) => {
    void invoke("open_main_window", { view: view ?? null }).catch((err) => {
      setError(formatIpcError(err));
    });
  };

  const recent = snapshot?.history.slice(0, 3) ?? [];
  const isSideDocked =
    snapshot?.config.mascot.peek_edge === "left" ||
    snapshot?.config.mascot.peek_edge === "right";
  const dotClass = !snapshot
    ? "dot-idle"
    : snapshot.config.paused
      ? "dot-paused"
      : snapshot.config.dry_run
        ? "dot-dry"
        : "dot-live";
  const stateLine = !snapshot
    ? "Loading..."
    : snapshot.config.paused
      ? "Paused"
      : snapshot.config.dry_run
        ? "Dry-run preview"
        : "Watching locally";

  return (
    <div className="popover-viewport">
      <div className="popover-card">
        <header className="popover-top">
          <div className="popover-identity">
            <div className="popover-avatar">
              <BrandMark className="popover-mark" />
            </div>
            <div>
              <h1>Snappy</h1>
              <p className="popover-status">
                <span className={`status-dot ${dotClass}`} aria-hidden="true" />
                <span>{stateLine}</span>
              </p>
            </div>
          </div>

          <div className="popover-quick-actions">
            <button
              type="button"
              className="icon-chip"
              title="Scan now"
              aria-label="Scan watched folders now"
              disabled={!snapshot || snapshot.config.paused || isScanning}
              onClick={() => void triggerScan()}
            >
              <IconRefresh />
            </button>
            <button
              type="button"
              className={`icon-chip ${snapshot?.config.paused ? "is-active" : ""}`}
              title={snapshot?.config.paused ? "Resume sorting" : "Pause sorting"}
              aria-label={snapshot?.config.paused ? "Resume sorting" : "Pause sorting"}
              disabled={!snapshot || busy === "pause"}
              onClick={() =>
                snapshot &&
                void runAction("pause", () =>
                  invoke<AppSnapshot>("set_paused", { paused: !snapshot.config.paused }),
                )
              }
            >
              {snapshot?.config.paused ? <IconPlay /> : <IconPause />}
            </button>
          </div>
        </header>

        {scanProgress?.active && (
          <div className="popover-alert popover-alert-info" role="status">
            <span>
              Scanning{" "}
              {scanProgress.total > 0
                ? `${scanProgress.current}/${scanProgress.total}`
                : "..."}
            </span>
            <button
              type="button"
              className="popover-text-btn"
              onClick={() => void invoke("cancel_scan").catch(() => {})}
            >
              Cancel
            </button>
          </div>
        )}

        {scanProgress && scanProgress.done && !scanProgress.active && scanProgress.remaining > 0 && (
          <button
            type="button"
            className="popover-alert popover-alert-info"
            onClick={() => void triggerScan()}
          >
            <span>{scanProgress.remaining} more files queued</span>
            <span className="popover-alert-cta">Scan next 50</span>
          </button>
        )}

        {snapshot && snapshot.pending_review_count > 0 && (
          <button
            type="button"
            className="popover-alert popover-alert-review"
            onClick={() => openFullApp("review")}
          >
            <span className="banner-text">
              <IconAlert />
              <span>
                {snapshot.pending_review_count} file
                {snapshot.pending_review_count === 1 ? "" : "s"} in Not sure
              </span>
            </span>
            <span className="popover-alert-cta">Review</span>
          </button>
        )}

        {batchNote && (
          <div className="popover-alert popover-alert-info" role="status">
            <span>{batchNote}</span>
            <button
              type="button"
              className="popover-text-btn"
              onClick={() => setBatchNote(null)}
            >
              OK
            </button>
          </div>
        )}

        {error && (
          <div className="popover-alert popover-alert-error" role="alert">
            <span>{error}</span>
          </div>
        )}

        <div className="popover-options">
          <div className="option-row">
            <label htmlFor="pop-dry-run" className="option-label">
              Dry-run preview
            </label>
            <ToggleSwitch
              id="pop-dry-run"
              checked={snapshot?.config.dry_run ?? true}
              disabled={!snapshot || busy === "dry"}
              onChange={(checked) =>
                void runAction("dry", () =>
                  invoke<AppSnapshot>("set_dry_run", { enabled: checked }),
                )
              }
            />
          </div>

          <div className="option-row">
            <label htmlFor="pop-auto-walk" className="option-label">
              Auto-walk &amp; rest
            </label>
            <ToggleSwitch
              id="pop-auto-walk"
              checked={snapshot?.config.mascot.mode === "patrol"}
              disabled={!snapshot || busy === "patrol"}
              onChange={(checked) =>
                void runAction("patrol", () =>
                  invoke<AppSnapshot>("set_mascot_settings", {
                    mode: checked ? "patrol" : "stand",
                  }),
                )
              }
            />
          </div>

          {isSideDocked && (
            <button
              type="button"
              className="option-action-row"
              onClick={() => void invoke("undock_mascot").catch(() => {})}
            >
              <span>Bring Snappy out</span>
              <span className="option-action-hint">Full 3D</span>
            </button>
          )}
        </div>

        <section className="popover-recent" aria-label="Recent activity">
          {recent.length === 0 ? (
            <div className="popover-drop-hint">
              <IconFolder />
              <span>Drop up to 10 files onto Snappy, or tap Scan</span>
            </div>
          ) : (
            <div className="popover-list">
              {recent.map((entry) => {
                const canUndo = !entry.undone && !entry.from_disk && entry.status !== "dry_run";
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
                        className="popover-undo-chip"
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

        <footer className="popover-cta-stack">
          <button
            type="button"
            className="btn btn-primary popover-primary-cta"
            onClick={() => openFullApp()}
          >
            Open SnapShelf
          </button>
          <div className="popover-sublinks">
            <button
              type="button"
              className="popover-text-btn"
              onClick={() =>
                void invoke("open_destination_root").catch((err) => setError(formatIpcError(err)))
              }
            >
              Open folder
            </button>
            <button
              type="button"
              className="popover-text-btn"
              onClick={() => openFullApp("rules")}
            >
              Rules &amp; setup
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}
