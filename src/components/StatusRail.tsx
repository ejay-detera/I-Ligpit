import { AppSnapshot, HistoryEntry } from "../types";
import {
  BrandMark,
  IconAlert,
  IconChevronLeft,
  IconChevronRight,
  IconPause,
  IconPlay,
} from "./Icons";

interface StatusRailProps {
  snapshot: AppSnapshot | null;
  statusTitle: string;
  reviewEntries: HistoryEntry[];
  busyId: string | null;
  hopping: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
  onHopEnd: () => void;
  onTogglePause: () => void;
  onOpenReview: () => void;
  onOpenSettings: () => void;
}

export function StatusRail({
  snapshot,
  statusTitle,
  reviewEntries,
  busyId,
  hopping,
  collapsed,
  onToggleCollapse,
  onHopEnd,
  onTogglePause,
  onOpenReview,
  onOpenSettings,
}: StatusRailProps) {
  const missingCount = snapshot?.missing_watched_dirs?.length ?? 0;
  const paused = Boolean(snapshot?.config.paused);
  const dotClass = !snapshot || paused
    ? "dot-paused"
    : missingCount > 0 || snapshot.config.dry_run
      ? "dot-warn"
      : "dot-live";

  if (collapsed) {
    return (
      <aside className="rail is-collapsed" data-tour="rail" aria-label="Status and review queue">
        <button
          type="button"
          className="panel-toggle-btn rail-toggle"
          aria-label="Expand status panel"
          aria-expanded={false}
          title="Expand status panel"
          onClick={onToggleCollapse}
        >
          <IconChevronLeft />
        </button>
      </aside>
    );
  }

  return (
    <aside className="rail" data-tour="rail" aria-label="Status and review queue">
      <div
        className={`rail-iggy-wrap ${hopping ? "is-hopping" : ""}`}
        onAnimationEnd={onHopEnd}
      >
        <BrandMark className="rail-iggy" />
      </div>
      <div className="rail-glass">
        <div className="rail-head">
          <div className="rail-status">
            <span className={`dot ${dotClass}`} aria-hidden="true" />
            <span>{statusTitle}</span>
          </div>
          <button
            type="button"
            className="panel-toggle-btn rail-toggle"
            aria-label="Collapse status panel"
            aria-expanded={true}
            title="Collapse status panel"
            onClick={onToggleCollapse}
          >
            <IconChevronRight />
          </button>
        </div>

        {missingCount > 0 && (
          <button
            type="button"
            className="rail-warn-btn"
            onClick={onOpenSettings}
          >
            {missingCount} watched folder{missingCount === 1 ? "" : "s"} missing
          </button>
        )}

        <button
          type="button"
          className="rail-btn"
          disabled={!snapshot || busyId === "pause"}
          onClick={onTogglePause}
        >
          {paused ? <IconPlay /> : <IconPause />}
          <span>{paused ? "Resume sorting" : "Pause sorting"}</span>
        </button>

        <div className="section-head">
          <h3>Needs review</h3>
          <button type="button" className="link link-btn" onClick={onOpenReview}>
            See all
          </button>
        </div>

        {reviewEntries.length === 0 ? (
          <p className="rail-empty">
            Nothing waiting. Files Iggy is unsure about show up here.
          </p>
        ) : (
          reviewEntries.slice(0, 3).map((entry) => (
            <button
              key={entry.id}
              type="button"
              className="rail-item"
              onClick={onOpenReview}
            >
              <IconAlert />
              <div>
                <strong title={entry.file_name}>{entry.file_name}</strong>
                <small>Not sure</small>
              </div>
            </button>
          ))
        )}
      </div>
    </aside>
  );
}
