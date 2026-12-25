import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { DropBatchSummary, HistoryEntry, MascotUiState } from "../types";
import { resolveMascotClick } from "./mascotActions";
import { SnappyCanvas3D } from "./SnappyCanvas3D";
import { SnappyPose } from "./snappyModel";
import { SnappySvgFallback } from "./SnappySvgFallback";
import { playSnappySound, unlockSnappySound } from "./snappySound";
import "./mascot.css";

const DRAG_THRESHOLD_PX = 6;
const DOUBLE_CLICK_MS = 220;

const DEFAULT_MASCOT_STATE: MascotUiState = {
  enabled: true,
  mode: "patrol",
  peek_edge: "none",
  peek_expanded: false,
  hidden_for_fullscreen: false,
  hidden_for_main_window: false,
  sound_enabled: false,
  reduced_motion: false,
  paused: false,
  dry_run: true,
  pending_review_count: 0,
  patrol_dir: -1,
  is_walking: false,
  pet_state: "idle",
};

function CroppedFaceTabSvg({ side }: { side: "left" | "right" }) {
  const rotation = side === "right" ? -90 : 90;
  return (
    <svg
      className="face-tab-svg"
      viewBox="0 0 128 172"
      width="64"
      height="86"
      aria-hidden="true"
    >
      <g transform={`translate(64 86) rotate(${rotation}) translate(-64 -64)`}>
        <rect
          x="32"
          y="14"
          width="22"
          height="24"
          rx="6"
          fill="#F08B33"
          stroke="#233046"
          strokeWidth="6.5"
          strokeLinejoin="round"
        />
        <rect
          x="52"
          y="6"
          width="22"
          height="32"
          rx="6"
          fill="#5DC28B"
          stroke="#233046"
          strokeWidth="6.5"
          strokeLinejoin="round"
        />
        <rect
          x="10"
          y="29"
          width="108"
          height="130"
          rx="26"
          fill="#6BA5F7"
          stroke="#233046"
          strokeWidth="7"
          strokeLinejoin="round"
        />
        <circle cx="44" cy="69" r="10.5" fill="#233046" />
        <circle cx="48" cy="65" r="3.6" fill="#FFFFFF" />
        <circle cx="84" cy="69" r="10.5" fill="#233046" />
        <circle cx="88" cy="65" r="3.6" fill="#FFFFFF" />
        <ellipse cx="28" cy="85" rx="9" ry="5.5" fill="#FF9EAB" />
        <ellipse cx="100" cy="85" rx="9" ry="5.5" fill="#FF9EAB" />
        <path
          d="M50 85 Q64 98 78 85"
          fill="none"
          stroke="#233046"
          strokeWidth="6.5"
          strokeLinecap="round"
        />
      </g>
    </svg>
  );
}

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
  const clickTimerRef = useRef<number | null>(null);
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
      .catch((err) => {
        console.error("Failed to fetch initial mascot state:", err);
      });

    const listeners: Promise<() => void>[] = [
      listen<MascotUiState>("iligpit://mascot-state", (e) => {
        setUiState(e.payload);
      }),
      listen<boolean>("iligpit://mascot-drop-hover", (e) => {
        setDropHover(e.payload);
        if (e.payload) {
          playSnappySound("drop", soundEnabledRef.current && !mutedContextRef.current);
        }
      }),
      listen<boolean>("iligpit://mascot-scanning", (e) => {
        setScanning(e.payload);
      }),
      listen<HistoryEntry>("iligpit://activity", (e) => {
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
      listen<DropBatchSummary>("iligpit://drop-batch-result", (e) => {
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
      if (clickTimerRef.current !== null) {
        window.clearTimeout(clickTimerRef.current);
        clickTimerRef.current = null;
      }
      for (const p of listeners) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [triggerReaction]);

  const effectiveReducedMotion = uiState.reduced_motion || systemReducedMotion;
  const isSideTab = uiState.peek_edge === "left" || uiState.peek_edge === "right";

  const pose: SnappyPose = useMemo(() => {
    if (uiState.pet_state === "dragged") return "dragged";
    if (uiState.pet_state === "falling") return "falling";
    if (uiState.pet_state === "landing") return "landing";
    if (dropHover) return "drop_ready";
    if (scanning) return "scanning";
    if (reaction) return reaction;
    if (uiState.paused) return "sleeping";
    if (uiState.pet_state === "sitting") return "sitting";
    if ((uiState.is_walking || uiState.pet_state === "walking") && !effectiveReducedMotion) {
      return "patrol";
    }
    return "standing";
  }, [
    uiState.pet_state,
    uiState.paused,
    uiState.is_walking,
    dropHover,
    scanning,
    reaction,
    effectiveReducedMotion,
  ]);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    unlockSnappySound();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch (err) {
      console.warn("Pointer capture failed on mascot press:", err);
    }
    dragStartRef.current = { x: e.clientX, y: e.clientY, startedDrag: false };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const start = dragStartRef.current;
    if (!start || start.startedDrag) return;
    if ((e.buttons & 1) === 0) {
      dragStartRef.current = null;
      return;
    }
    const dx = e.clientX - start.x;
    const dy = e.clientY - start.y;
    if (Math.hypot(dx, dy) > DRAG_THRESHOLD_PX) {
      start.startedDrag = true;
      if (clickTimerRef.current !== null) {
        window.clearTimeout(clickTimerRef.current);
        clickTimerRef.current = null;
      }
      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
      } catch (err) {
        console.warn("Pointer capture release failed before drag:", err);
      }
      void invoke<boolean>("start_mascot_drag")
        .then((started) => {
          if (!started) {
            dragStartRef.current = null;
          }
        })
        .catch((err) => {
          console.error("Failed to start mascot drag:", err);
          dragStartRef.current = null;
        });
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    try {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch (err) {
      console.warn("Pointer capture release failed on pointer up:", err);
    }
    const start = dragStartRef.current;
    dragStartRef.current = null;
    if (!start) return;

    const isDoubleClick = clickTimerRef.current !== null;
    const action = resolveMascotClick(isSideTab, isDoubleClick, start.startedDrag);
    if (!action) return;

    if (isDoubleClick) {
      if (clickTimerRef.current !== null) {
        window.clearTimeout(clickTimerRef.current);
        clickTimerRef.current = null;
      }
      if (action === "undock_mascot") {
        void invoke("undock_mascot").catch((err) => {
          console.error("Failed to undock mascot:", err);
        });
      } else if (action === "open_main_window") {
        void invoke("open_main_window", { view: null }).catch((err) => {
          console.error("Failed to open main window:", err);
        });
      }
      return;
    }

    clickTimerRef.current = window.setTimeout(() => {
      clickTimerRef.current = null;
      void invoke("toggle_popover").catch((err) => {
        console.error("Failed to toggle popover:", err);
      });
    }, DOUBLE_CLICK_MS);
  };

  const handleContextMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    void invoke("open_mascot_menu").catch((err) => {
      console.error("Failed to open mascot menu:", err);
    });
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    unlockSnappySound();
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      void invoke("toggle_popover").catch((err) => {
        console.error("Failed to toggle popover:", err);
      });
    }
  };

  const isHidden =
    !uiState.enabled ||
    uiState.hidden_for_fullscreen ||
    Boolean(uiState.hidden_for_main_window);

  if (isSideTab) {
    const side = uiState.peek_edge === "left" ? "left" : "right";
    return (
      <div
        className={`face-tab face-tab-${side} ${dropHover ? "is-drop-ready" : ""}`}
        role="button"
        tabIndex={0}
        aria-label="Iggy peeking from side edge. Click to open helper, double-click or drag inward to bring him out."
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={() => {
          dragStartRef.current = null;
          if (clickTimerRef.current !== null) {
            window.clearTimeout(clickTimerRef.current);
            clickTimerRef.current = null;
          }
        }}
        onContextMenu={handleContextMenu}
        onKeyDown={handleKeyDown}
      >
        <CroppedFaceTabSvg side={side} />
        {uiState.pending_review_count > 0 && (
          <span
            className="face-tab-dot"
            aria-label={`${uiState.pending_review_count} items need review`}
          />
        )}
      </div>
    );
  }

  const label = dropHover
    ? "Drop files to sort with Iggy"
    : uiState.paused
      ? "Iggy (sorting paused). Click to open helper, double-click to open app."
      : "Iggy. Click to open helper, double-click to open app, drag & drop to toss, drag to left or right edge to peek, or drop up to 10 files.";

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
        if (clickTimerRef.current !== null) {
          window.clearTimeout(clickTimerRef.current);
          clickTimerRef.current = null;
        }
      }}
      onMouseEnter={() => {
        void invoke("set_mascot_hover", { hovering: true }).catch((err) => {
          console.error("Failed to set mascot hover:", err);
        });
      }}
      onMouseLeave={() => {
        void invoke("set_mascot_hover", { hovering: false }).catch((err) => {
          console.error("Failed to clear mascot hover:", err);
        });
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
