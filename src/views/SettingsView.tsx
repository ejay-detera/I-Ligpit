import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { IconAlert, IconClose } from "../components/Icons";
import { Modal } from "../components/Modal";
import { playSnappySound } from "../mascot/snappySound";
import {
  AppSnapshot,
  formatIpcError,
  RestoreCommandResult,
  ReverseAllInfo,
} from "../types";
import { baseName, renderPathWithBreaks, sameWinPath } from "./viewUtils";

interface SettingsViewProps {
  snapshot: AppSnapshot;
  destRoot: string;
  defaultDownloadDir: string | null;
  isDefaultWatchedOnly: boolean;
  selectedScanSource: string | null;
  setSelectedScanSource: (val: string | null) => void;
  watchedError: string | null;
  setWatchedError: (msg: string | null) => void;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setBannerError: (msg: string | null) => void;
  setInfoNotice: (msg: string | null) => void;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onAddWatchedFolder: (selectAfter?: boolean) => Promise<void>;
  onResetWatchedDirs: () => Promise<void>;
  onViewTutorial: () => void;
}

export function SettingsView({
  snapshot,
  destRoot,
  defaultDownloadDir,
  isDefaultWatchedOnly,
  selectedScanSource,
  setSelectedScanSource,
  watchedError,
  setWatchedError,
  busyId,
  setBusyId,
  setSnapshot,
  setBannerError,
  setInfoNotice,
  onRunCommand,
  onAddWatchedFolder,
  onResetWatchedDirs,
  onViewTutorial,
}: SettingsViewProps) {
  const [destError, setDestError] = useState<string | null>(null);
  const [reverseAllTarget, setReverseAllTarget] = useState<ReverseAllInfo | null>(null);
  const [reverseAllError, setReverseAllError] = useState<string | null>(null);
  const [confirmClearHistory, setConfirmClearHistory] = useState(false);
  const [confirmResetHashes, setConfirmResetHashes] = useState(false);
  const cancelReverseBtnRef = useRef<HTMLButtonElement | null>(null);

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
      if (sameWinPath(snap.config.destination_root, picked)) {
        setInfoNotice(`Sorted library updated to ${snap.config.destination_root}`);
      } else {
        setInfoNotice(
          `Folder was not empty, so I-Ligpit created and selected ${snap.config.destination_root}`,
        );
      }
    } catch (err) {
      setDestError(formatIpcError(err));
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
          `Restored ${res.moved} file${res.moved === 1 ? "" : "s"} back to original folders (or Downloads). Sorting is paused until you resume.`,
        );
      }
    } catch (err) {
      setReverseAllError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleClearDryRun() {
    await onRunCommand("clear-dry-run", async () => {
      const snap = await invoke<AppSnapshot>("clear_dry_run_history");
      setInfoNotice("Cleared dry-run preview logs.");
      return snap;
    });
  }

  async function handleClearHistory() {
    await onRunCommand("clear-history", async () => {
      const snap = await invoke<AppSnapshot>("clear_activity_history");
      setConfirmClearHistory(false);
      setInfoNotice("Cleared activity history log (files on disk were not modified).");
      return snap;
    });
  }

  async function handleResetHashes() {
    await onRunCommand("reset-hashes", async () => {
      const snap = await invoke<AppSnapshot>("reset_hash_index");
      setConfirmResetHashes(false);
      setInfoNotice("Reset SHA-256 duplicate index (files on disk were not modified).");
      return snap;
    });
  }

  return (
    <div className="settings-grid">
      <div className="settings-col">
        <section className="settings-card">
          <h2>Library folder</h2>
          <span className="mono-path">{renderPathWithBreaks(destRoot)}</span>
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
            Live watching monitors all folders below. Downloads is the default scan source — change it here or on the Activity screen.
          </span>
          {(snapshot.missing_watched_dirs?.length ?? 0) > 0 && (
            <p className="inline-error" role="alert">
              {(snapshot.missing_watched_dirs?.length ?? 0) === 1
                ? "1 watched folder is missing on disk and is not being monitored. Change or remove it below."
                : `${snapshot.missing_watched_dirs?.length ?? 0} watched folders are missing on disk and are not being monitored. Change or remove them below.`}
            </p>
          )}
          {snapshot.config.watched_dirs.length === 0 ? (
            <span className="field-hint">
              No folders set. Add a folder or reset to Downloads (default).
            </span>
          ) : (
            <div className="settings-path-list">
              {snapshot.config.watched_dirs.map((dir) => {
                const isDef = sameWinPath(dir, defaultDownloadDir);
                const isMissing = (snapshot.missing_watched_dirs ?? []).some((m) =>
                  sameWinPath(dir, m),
                );
                return (
                  <div key={dir} className="settings-path-item">
                    <div className="settings-path-meta">
                      <span className="mono-path">{renderPathWithBreaks(dir)}</span>
                      {isDef && <span className="default-tag">Default</span>}
                      {isMissing && <span className="missing-tag">Folder missing on disk</span>}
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
              onClick={() => void onAddWatchedFolder(true)}
            >
              Add folder
            </button>
            {defaultDownloadDir && !isDefaultWatchedOnly && (
              <button
                type="button"
                className="btn btn-quiet btn-sm"
                disabled={busyId === "reset-watched"}
                onClick={() => void onResetWatchedDirs()}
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
                  void onRunCommand("dry-run", () =>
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
                  void onRunCommand("shortcut", () =>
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
                  void onRunCommand("autostart", () =>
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
                  Restore files to their original folders (or Downloads if unavailable).
                </span>
              </span>
              <button
                type="button"
                className="btn btn-sm btn-warn"
                disabled={busyId === "inspect-reverse-all"}
                onClick={() => void handleOpenReverseAll()}
              >
                Restore all files
              </button>
            </div>
          </div>
        </section>
      </div>

      <div className="settings-col">
        <section className="settings-card">
          <h2>Help</h2>
          <div className="settings-check-list">
            <div className="settings-reverse-row">
              <span className="settings-check-copy">
                <span className="settings-check-title">Tutorial</span>
                <span className="field-hint">See how I-Ligpit works again.</span>
              </span>
              <button type="button" className="btn btn-sm" onClick={onViewTutorial}>
                View tutorial
              </button>
            </div>
          </div>
        </section>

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
                  void onRunCommand("mascot-enabled", () =>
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
                  void onRunCommand("mascot-mode", () =>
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
                  void onRunCommand("mascot-fs", () =>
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
                    void onRunCommand("mascot-sound", () =>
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
                  void onRunCommand("mascot-reduced", () =>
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

        <section className="settings-card">
          <h2>Data &amp; privacy</h2>
          <div className="settings-check-list">
            <div className="settings-reverse-row">
              <span className="settings-check-copy">
                <span className="settings-check-title">Dry-run preview logs</span>
                <span className="field-hint">Remove simulated move previews from Activity.</span>
              </span>
              <button
                type="button"
                className="btn btn-sm"
                disabled={busyId === "clear-dry-run"}
                onClick={() => void handleClearDryRun()}
              >
                Clear dry-run logs
              </button>
            </div>

            <div className="settings-reverse-row">
              <span className="settings-check-copy">
                <span className="settings-check-title">Activity history</span>
                <span className="field-hint">Clear saved move logs without touching files on disk.</span>
              </span>
              {confirmClearHistory ? (
                <div className="row-actions">
                  <button
                    type="button"
                    className="btn btn-sm btn-danger-solid"
                    disabled={busyId === "clear-history"}
                    onClick={() => void handleClearHistory()}
                  >
                    Confirm
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyId === "clear-history"}
                    onClick={() => setConfirmClearHistory(false)}
                  >
                    Cancel
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="btn btn-sm btn-danger"
                  disabled={busyId === "clear-history"}
                  onClick={() => setConfirmClearHistory(true)}
                >
                  Clear history
                </button>
              )}
            </div>

            <div className="settings-reverse-row">
              <span className="settings-check-copy">
                <span className="settings-check-title">Duplicate index</span>
                <span className="field-hint">Reset SHA-256 index stored in app data.</span>
              </span>
              {confirmResetHashes ? (
                <div className="row-actions">
                  <button
                    type="button"
                    className="btn btn-sm btn-danger-solid"
                    disabled={busyId === "reset-hashes"}
                    onClick={() => void handleResetHashes()}
                  >
                    Confirm
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyId === "reset-hashes"}
                    onClick={() => setConfirmResetHashes(false)}
                  >
                    Cancel
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="btn btn-sm btn-danger"
                  disabled={busyId === "reset-hashes"}
                  onClick={() => setConfirmResetHashes(true)}
                >
                  Reset hash index
                </button>
              )}
            </div>
          </div>
        </section>

        <section className="settings-card">
          <h2>About</h2>
          <div className="settings-check-list">
            <div className="settings-reverse-row">
              <span className="settings-check-copy">
                <span className="settings-check-title">I-Ligpit 0.1.0 Beta, by Dev ED</span>
                <span className="field-hint">
                  Private beta, please do not share. Report bugs by email: edetera41@gmail.com
                </span>
                <span className="field-hint">
                  Crash logs are saved locally in error.log without file contents or OCR text.
                </span>
              </span>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() =>
                  void invoke("open_data_folder").catch((err) =>
                    setBannerError(formatIpcError(err)),
                  )
                }
              >
                Open data folder
              </button>
            </div>
          </div>
        </section>
      </div>

      {reverseAllTarget && (
        <Modal
          labelledBy="reverse-all-title"
          dismissible={!busyId}
          initialFocusRef={cancelReverseBtnRef}
          onClose={() => {
            setReverseAllTarget(null);
            setReverseAllError(null);
          }}
        >
          <div className="scan-modal-head">
            <div>
              <div className="scan-modal-title-row">
                <IconAlert />
                <h2 id="reverse-all-title">Restore all sorted files?</h2>
              </div>
              <p className="scan-modal-sub">
                {reverseAllTarget.file_count === 0
                  ? "There are no files inside your I-Ligpit Library to move back."
                  : `This restores ${reverseAllTarget.file_count} file${reverseAllTarget.file_count === 1 ? "" : "s"} from I-Ligpit Library to their original folders.`}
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
              <p className="field-hint">
                If an original folder is gone:{" "}
                <span className="mono-path">{renderPathWithBreaks(reverseAllTarget.downloads_dir)}</span>
              </p>
              <div className="modal-warn-box">
                Existing files are never overwritten (copies get numbered). Sorting pauses so
                restored files stay put until you resume.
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
              ref={cancelReverseBtnRef}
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
                {busyId === "reverse-all"
                  ? "Restoring..."
                  : `Restore ${reverseAllTarget.file_count} file${reverseAllTarget.file_count === 1 ? "" : "s"}`}
              </button>
            )}
          </div>
        </Modal>
      )}
    </div>
  );
}
