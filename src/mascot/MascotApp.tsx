import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BrandMark } from "../components/Icons";
import { DropBatchSummary, HistoryEntry, MascotUiState } from "../types";
import { SnappyCanvas3D } from "./SnappyCanvas3D";
import { SnappyPose } from "./snappyModel";
import { SnappySvgFallback } from "./SnappySvgFallback";
import { playSnappySound } from "./snappySound";
import "./mascot.css";

const DRAG_THRESHOLD_PX = 6;

const DEFAULT_MASCOT_STATE: MascotUiState = {
  enabled: true,
  mode: "patrol",
  peek_edge: "none",
  peek_expanded: false,
  hidden_for_fullscreen: false,
  sound_enabled: false,
  reduced_motion: false,
  paused: false,
  dry_run: true,
  pending_review_count: 0,
  patrol_dir: -1,
  is_walking: false,
};

export default function MascotApp() {
  const [uiState, setUiState] = useState<MascotUiState>(DEFAULT_MASCOT_STATE);
  const [dropHover, setDropHover] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [reaction, setReaction] = useState<"sorted" | "needs_review" | "duplicate" | null>(null);
  const [useSvgFallback, setUseSvgFallback] = useState(
    () => new URLSearchParams(window.location.search).get("fallback") === "svg",
  );
  const [systemReducedMotion, setSystemReducedMotion] = useState(
    () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false,
  );

  const reactionTimerRef = useRef<number | null>(null);
  const dragStartRef = useRef<{ x: number; y: number; startedDrag: boolean } | null>(null);
  const soundEnabledRef = useRef(false);
  const mutedContextRef = useRef(false);

  const triggerReaction = useCallback((kind: "sorted" | "needs_review" | "duplicate", ms: number) => {
    setReaction(kind);
    if (reactionTimerRef.current !== null) {
      window.clearTimeout(reactionTimerRef.current);
    }
    reactionTimerRef.current = window.setTimeout(() => {
      setReaction(null);
      reactionTimerRef.current = null;
    }, ms);
  }, []);

  useEffect(() => {
    soundEnabledRef.current = uiState.sound_enabled;
    mutedContextRef.current = uiState.paused || uiState.hidden_for_fullscreen;
  }, [uiState.sound_enabled, uiState.paused, uiState.hidden_for_fullscreen]);

  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    if (!mq) return;
    const onChange = (e: MediaQueryListEvent) => setSystemReducedMotion(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    void invoke<MascotUiState>("get_mascot_state")
      .then((s) => setUiState(s))
      .catch(() => {});

    const listeners: Promise<() => void>[] = [
      listen<MascotUiState>("snapshelf://mascot-state", (e) => {
        setUiState(e.payload);
      }),
      listen<boolean>("snapshelf://mascot-drop-hover", (e) => {
        setDropHover(e.payload);
        if (e.payload) {
          playSnappySound("drop", soundEnabledRef.current && !mutedContextRef.current);
        }
      }),
      listen<boolean>("snapshelf://mascot-scanning", (e) => {
        setScanning(e.payload);
      }),
      listen<HistoryEntry>("snapshelf://activity", (e) => {
        if (e.payload.status === "moved") {
          triggerReaction("sorted", 3000);
          playSnappySound("sorted", soundEnabledRef.current && !mutedContextRef.current);
        } else if (e.payload.status === "duplicate") {
          triggerReaction("duplicate", 3500);
          playSnappySound("review", soundEnabledRef.current && !mutedContextRef.current);
        } else if (e.payload.status === "needs_review") {
          triggerReaction("needs_review", 3500);
          playSnappySound("review", soundEnabledRef.current && !mutedContextRef.current);
        }
      }),
      listen<DropBatchSummary>("snapshelf://drop-batch-result", (e) => {
        const s = e.payload;
        if (s.moved > 0) {
          triggerReaction("sorted", 3200);
        } else if (s.needs_review > 0) {
          triggerReaction("needs_review", 3500);
        } else if (s.duplicate > 0) {
          triggerReaction("duplicate", 3500);
        }
      }),
    ];

    return () => {
      if (reactionTimerRef.current !== null) {
        window.clearTimeout(reactionTimerRef.current);
      }
      for (const p of listeners) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [triggerReaction]);

  const effectiveReducedMotion = uiState.reduced_motion || systemReducedMotion;
  const isSideTab = uiState.peek_edge === "left" || uiState.peek_edge === "right";

  const pose: SnappyPose = useMemo(() => {
    if (dropHover) return "drop_ready";
    if (scanning) return "scanning";
    if (reaction) return reaction;
    if (uiState.paused) return "sleeping";
    if (uiState.is_walking && !effectiveReducedMotion) return "patrol";
    return "standing";
  }, [dropHover, scanning, reaction, uiState.paused, uiState.is_walking, effectiveReducedMotion]);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    dragStartRef.current = { x: e.clientX, y: e.clientY, startedDrag: false };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const start = dragStartRef.current;
    if (!start || start.startedDrag) return;
    const dx = e.clientX - start.x;
    const dy = e.clientY - start.y;
    if (Math.hypot(dx, dy) > DRAG_THRESHOLD_PX) {
      start.startedDrag = true;
      void getCurrentWindow()
        .startDragging()
        .catch(() => {});
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const start = dragStartRef.current;
    dragStartRef.current = null;
    if (start && !start.startedDrag) {
      void invoke("toggle_popover").catch(() => {});
    }
  };

  const handleDoubleClick = () => {
    if (isSideTab) {
      void invoke("undock_mascot").catch(() => {});
    }
  };

  const handleContextMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    void invoke("open_mascot_menu").catch(() => {});
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      void invoke("toggle_popover").catch(() => {});
    }
  };

  const isHidden = !uiState.enabled || uiState.hidden_for_fullscreen;

  if (isSideTab) {
    return (
      <div
        className={`side-tab side-tab-${uiState.peek_edge} ${dropHover ? "is-drop-ready" : ""}`}
        role="button"
        tabIndex={0}
        aria-label="Snappy side tab. Click to open helper, double-click or drag inward to bring Snappy out."
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onDoubleClick={handleDoubleClick}
        onPointerCancel={() => {
          dragStartRef.current = null;
        }}
        onContextMenu={handleContextMenu}
        onKeyDown={handleKeyDown}
      >
        <BrandMark className="side-tab-face" />
        {uiState.pending_review_count > 0 && (
          <span className="side-tab-dot" aria-label={`${uiState.pending_review_count} items need review`} />
        )}
      </div>
    );
  }

  const label = dropHover
    ? "Drop files to sort with Snappy"
    : uiState.paused
      ? "Snappy (sorting paused). Click to open helper."
      : "Snappy. Click to open helper, drag to side edge to tuck into a tab, or drop up to 10 files.";

  return (
    <div
      className={`mascot-stage ${dropHover ? "is-drop-ready" : ""}`}
      role="button"
      tabIndex={0}
      aria-label={label}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={() => {
        dragStartRef.current = null;
      }}
      onMouseEnter={() => {
        void invoke("set_mascot_hover", { hovering: true }).catch(() => {});
      }}
      onMouseLeave={() => {
        void invoke("set_mascot_hover", { hovering: false }).catch(() => {});
      }}
      onContextMenu={handleContextMenu}
      onKeyDown={handleKeyDown}
    >
      {useSvgFallback ? (
        <SnappySvgFallback pose={pose} />
      ) : (
        <SnappyCanvas3D
          pose={pose}
          patrolDir={uiState.patrol_dir}
          reducedMotion={effectiveReducedMotion}
          hidden={isHidden}
          onWebglFallback={() => setUseSvgFallback(true)}
        />
      )}

      {uiState.pending_review_count > 0 && (
        <span className="mascot-badge" aria-label={`${uiState.pending_review_count} items need review`}>
          {uiState.pending_review_count > 99 ? "99+" : uiState.pending_review_count}
        </span>
      )}

      {uiState.paused && !dropHover && (
        <span className="mascot-sleep-mark" aria-hidden="true">
          z
        </span>
      )}
    </div>
  );
}
