import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  BrandMark,
  IconAlert,
  IconPause,
  IconPlay,
  IconRefresh,
} from "../components/Icons";
import { ToggleSwitch } from "../components/ToggleSwitch";
import {
  AppSnapshot,
  DropBatchSummary,
  formatIpcError,
  ScanProgress,
} from "../types";
import { baseName } from "../views/viewUtils";
import "../App.css";
import "./popover.css";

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

interface PopoverError {
  message: string;
  retry: () => void;
}

export default function PopoverApp() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [error, setError] = useState<PopoverError | null>(null);
  const [batchNote, setBatchNote] = useState<string | null>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [entering, setEntering] = useState(true);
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

  const loadState = useCallback(async () => {
    try {
      const snap = await invoke<AppSnapshot>("get_state");
      applySnapshot(snap);
      setError(null);
    } catch (err) {
      setError({ message: formatIpcError(err), retry: () => void loadState() });
    }
  }, [applySnapshot]);

  useEffect(() => {
    void loadState();

    const listeners: Promise<() => void>[] = [
      listen<AppSnapshot>("iligpit://state-changed", (e) => {
        applySnapshot(e.payload);
      }),
      listen<DropBatchSummary>("iligpit://drop-batch-result", (e) => {
        setBatchNote(formatBatchSummary(e.payload));
      }),
      listen<ScanProgress>("iligpit://scan-progress", (e) => {
        setScanProgress(e.payload);
      }),
    ];

    const onFocus = () => {
      setEntering(false);
      requestAnimationFrame(() => setEntering(true));
    };

    const hidePopover = () => {
      void invoke("hide_popover").catch((err) => {
        setError({ message: formatIpcError(err), retry: hidePopover });
      });
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        hidePopover();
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
    window.addEventListener("focus", onFocus);
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("keydown", onKeyDown);
      for (const p of listeners) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [loadState, applySnapshot]);

  async function runAction(id: string, fn: () => Promise<AppSnapshot>) {
    setBusy(id);
    setError(null);
    try {
      const snap = await fn();
      applySnapshot(snap);
    } catch (err) {
      setError({ message: formatIpcError(err), retry: () => void runAction(id, fn) });
    } finally {
      setBusy(null);
    }
  }

  async function triggerScan() {
    setError(null);
    try {
      await invoke<ScanProgress>("scan_now");
    } catch (err) {
      setError({ message: formatIpcError(err), retry: () => void triggerScan() });
    }
  }

  const isScanning = Boolean(scanProgress?.active);

  const openFullApp = (view?: string) => {
    void invoke("open_main_window", { view: view ?? null }).catch((err) => {
      setError({ message: formatIpcError(err), retry: () => openFullApp(view) });
    });
  };

  const missingDirs = snapshot?.missing_watched_dirs ?? [];
  const isSideDocked =
    snapshot?.config.mascot.peek_edge === "left" ||
    snapshot?.config.mascot.peek_edge === "right";
  const dotClass = !snapshot || snapshot.config.paused
    ? "dot-paused"
    : missingDirs.length > 0 || snapshot.config.dry_run
      ? "dot-warn"
      : "dot-live";
  const stateLine = !snapshot
    ? "Loading..."
    : snapshot.config.paused
      ? "Paused"
      : missingDirs.length > 0
        ? "Folder missing"
        : snapshot.config.dry_run
          ? "Dry-run preview"
          : "Watching locally";

  return (
    <div className="popover-viewport">
      <div
        className={`popover-card ${entering ? "is-entering" : ""}`}
        onAnimationEnd={() => setEntering(false)}
      >
        <BrandMark className="popover-iggy" />

        <header className="popover-head">
          <h1>Iggy</h1>
          <p className="popover-status">
            <span className={`dot ${dotClass}`} aria-hidden="true" />
            <span>{stateLine}</span>
          </p>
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

        <div className="popover-glass">
          <div className="popover-scroll">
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
                  onClick={() => {
                    const retryCancel = () =>
                      void invoke("cancel_scan").catch((err) =>
                        setError({ message: formatIpcError(err), retry: retryCancel }),
                      );
                    retryCancel();
                  }}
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
                <span>{error.message}</span>
                <button
                  type="button"
                  className="popover-text-btn popover-alert-cta"
                  onClick={() => {
                    const retryFn = error.retry;
                    setError(null);
                    retryFn();
                  }}
                >
                  Retry
                </button>
              </div>
            )}

            {missingDirs.length > 0 && (
              <button
                type="button"
                className="popover-alert popover-alert-error"
                onClick={() => openFullApp("settings")}
              >
                <span>
                  {missingDirs.length === 1
                    ? `${baseName(missingDirs[0])} folder not found`
                    : `${missingDirs.length} watched folders not found`}
                </span>
                <span className="popover-alert-cta">Fix</span>
              </button>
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
                  onClick={() => {
                    const retryUndock = () =>
                      void invoke("undock_mascot").catch((err) =>
                        setError({ message: formatIpcError(err), retry: retryUndock }),
                      );
                    retryUndock();
                  }}
                >
                  <span>Bring Iggy out</span>
                  <span className="option-action-hint">&rsaquo;</span>
                </button>
              )}
            </div>
          </div>

          <footer className="popover-footer">
            <button
              type="button"
              className="popover-primary-cta"
              onClick={() => openFullApp()}
            >
              Open I-Ligpit
            </button>
            <div className="popover-sublinks">
              <button
                type="button"
                className="popover-text-btn"
                onClick={() => {
                  const retryOpen = () =>
                    void invoke("open_destination_root").catch((err) =>
                      setError({ message: formatIpcError(err), retry: retryOpen }),
                    );
                  retryOpen();
                }}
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
    </div>
  );
}
