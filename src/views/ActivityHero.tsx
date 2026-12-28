import { BrandMark } from "../components/Icons";
import { AppSnapshot, ScanProgress } from "../types";
import { heroState } from "./activityData";
import { baseName, sameWinPath } from "./viewUtils";

export const ALL_WATCHED_SENTINEL = "__all_watched__";
export const ADD_WATCHED_SENTINEL = "__add_watched__";
export const RESET_WATCHED_SENTINEL = "__reset_watched__";

interface ActivityHeroProps {
  snapshot: AppSnapshot | null;
  scanProgress: ScanProgress | null;
  busyId: string | null;
  watchedDirsList: string[];
  defaultDownloadDir: string | null;
  activeScanSource: string;
  isDefaultWatchedOnly: boolean;
  destRoot: string;
  onSelectScanSource: (val: string) => void;
  onAddWatchedFolder: () => void;
  onResetWatchedDirs: () => void;
  onChangeDestinationRoot: () => void;
  onScanNow: () => void;
  onResumeSorting: () => void;
  onEnableAutoMove: () => void;
  onOpenSettings: () => void;
  onViewProgress: () => void;
}

export function ActivityHero({
  snapshot,
  scanProgress,
  busyId,
  watchedDirsList,
  defaultDownloadDir,
  activeScanSource,
  isDefaultWatchedOnly,
  destRoot,
  onSelectScanSource,
  onAddWatchedFolder,
  onResetWatchedDirs,
  onChangeDestinationRoot,
  onScanNow,
  onResumeSorting,
  onEnableAutoMove,
  onOpenSettings,
  onViewProgress,
}: ActivityHeroProps) {
  const state = heroState(snapshot, scanProgress);

  const sourceSelect = snapshot && (
    <>
      <label className="sr-only" htmlFor="hero-scan-source">
        Folder to scan
      </label>
      <select
        id="hero-scan-source"
        className="btn hero-select"
        disabled={Boolean(scanProgress?.active)}
        title={
          activeScanSource === ALL_WATCHED_SENTINEL
            ? watchedDirsList.join("\n")
            : activeScanSource
        }
        value={activeScanSource}
        onChange={(e) => {
          const val = e.target.value;
          if (val === ADD_WATCHED_SENTINEL) {
            onAddWatchedFolder();
            return;
          }
          if (val === RESET_WATCHED_SENTINEL) {
            onResetWatchedDirs();
            return;
          }
          onSelectScanSource(val);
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
  );

  return (
    <section className="hero" data-tour="hero" aria-label="Sorting status">
      <div className="hero-copy">
        <h2 className="hero-title">{state.title}</h2>
        {state.sub && <p className="hero-sub">{state.sub}</p>}
        {state.kind !== "loading" && (
          <div className="hero-actions">
            {state.kind === "paused" && (
              <button
                type="button"
                className="btn btn-primary"
                disabled={busyId === "pause"}
                onClick={onResumeSorting}
              >
                Resume sorting
              </button>
            )}
            {state.kind === "missing" && (
              <button type="button" className="btn btn-primary" onClick={onOpenSettings}>
                Check in Settings
              </button>
            )}
            {state.kind === "no-folder" && (
              <button
                type="button"
                className="btn btn-primary"
                disabled={busyId === "add-watched"}
                onClick={onAddWatchedFolder}
              >
                Add folder
              </button>
            )}
            {state.kind === "scanning" && (
              <button type="button" className="btn btn-primary" onClick={onViewProgress}>
                View progress
              </button>
            )}
            {state.kind === "dry-run" && (
              <>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={busyId === "dry-run"}
                  onClick={onEnableAutoMove}
                >
                  Enable auto-move
                </button>
                <button type="button" className="btn" onClick={onScanNow}>
                  Scan now
                </button>
                {sourceSelect}
              </>
            )}
            {state.kind === "watching" && (
              <>
                <button type="button" className="btn btn-primary" onClick={onScanNow}>
                  Scan now
                </button>
                {sourceSelect}
              </>
            )}
          </div>
        )}
        {snapshot && destRoot && (state.kind === "dry-run" || state.kind === "watching" || state.kind === "paused") && (
          <p className="hero-dest">
            <span>
              Sorting into:{" "}
              <strong title={destRoot}>{baseName(destRoot) || destRoot}</strong>
            </span>
            <span aria-hidden="true">·</span>
            <button
              type="button"
              className="link link-btn hero-dest-change"
              disabled={busyId === "change-dest" || Boolean(scanProgress?.active)}
              onClick={onChangeDestinationRoot}
            >
              Change
            </button>
          </p>
        )}
      </div>
      <BrandMark className="hero-iggy" />
    </section>
  );
}
