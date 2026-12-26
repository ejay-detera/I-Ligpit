import type { HeroState } from "../views/activityData";

export type Side = "bottom" | "top" | "left" | "right";

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface TourStep {
  id: string;
  targets: string[];
  side: Side;
  title: string;
  text: string;
}

const EDGE = 8;
const GAP = 12;
const PAD = 4;

const BANNER_TEXT: Record<HeroState["kind"], string> = {
  loading: "This banner shows what Iggy is doing.",
  paused: "Automatic scanning starts paused and watches Downloads by default. Press Resume sorting when you are ready.",
  missing: "A watched folder is missing. Check it in Settings.",
  "no-folder": "No folder is being watched yet. Press Add folder to pick one.",
  scanning: "A scan is running. Its progress shows here.",
  "dry-run": "Preview mode is on and watches Downloads by default, so nothing moves yet. Press Scan now to see where files would go.",
  watching: "Iggy sorts new files as they arrive. Press Scan now to sort files already in a folder.",
};

export function tourSteps(
  banner: HeroState["kind"],
  hasFolders: boolean,
  hasHistory: boolean,
): TourStep[] {
  return [
    {
      id: "welcome",
      targets: [],
      side: "bottom",
      title: "Meet Iggy",
      text: "Iggy sorts new files from Downloads (default) into your subject folders. Everything stays on this PC.",
    },
    {
      id: "banner",
      targets: ["hero"],
      side: "bottom",
      title: "What Iggy is doing",
      text: BANNER_TEXT[banner],
    },
    {
      id: "folders",
      targets: ["folders"],
      side: "bottom",
      title: "Your folders",
      text: hasFolders
        ? "Sorted files land here. Click a folder to open it in Explorer."
        : "Folders for sorted files show here. Add a subject rule to create one.",
    },
    {
      id: "activity",
      targets: ["activity"],
      side: "top",
      title: "Every move is listed",
      text: hasHistory
        ? "Files Iggy handles show here. Undo puts a moved file back."
        : "Nothing yet. Files show up here, and each moved file gets an Undo button.",
    },
    {
      id: "needs-you",
      targets: ["needs-you"],
      side: "right",
      title: "Files that need you",
      text: "Unsure files wait in Needs review and copies in Duplicates. Nothing is deleted until you choose.",
    },
    {
      id: "rules",
      targets: ["rules"],
      side: "right",
      title: "Add your classes",
      text: "Make a rule like IT-301 so Iggy knows where those files go.",
    },
    {
      id: "pause",
      targets: ["rail", "sidebar-status"],
      side: "left",
      title: "Pause any time",
      text: "Pause or resume sorting here. You can replay this tutorial from Settings.",
    },
  ];
}

function clamp(value: number, size: number, limit: number): number {
  return Math.max(EDGE, Math.min(value, limit - size - EDGE));
}

export function highlightBox(rects: Box[], viewport: Size): Box | null {
  const visible = rects.filter((r) => r.width > 0 && r.height > 0);
  if (visible.length === 0) return null;
  const left = Math.max(2, Math.min(...visible.map((r) => r.left)) - PAD);
  const top = Math.max(2, Math.min(...visible.map((r) => r.top)) - PAD);
  const right = Math.min(viewport.width - 2, Math.max(...visible.map((r) => r.left + r.width)) + PAD);
  const bottom = Math.min(viewport.height - 2, Math.max(...visible.map((r) => r.top + r.height)) + PAD);
  if (right <= left || bottom <= top) return null;
  return { left, top, width: right - left, height: bottom - top };
}

export function placeTip(
  target: Box | null,
  tip: Size,
  viewport: Size,
  preferred: Side,
): { left: number; top: number } {
  const centerX = clamp((viewport.width - tip.width) / 2, tip.width, viewport.width);
  if (!target) {
    return { left: centerX, top: clamp((viewport.height - tip.height) / 2, tip.height, viewport.height) };
  }
  const alignedTop = clamp(target.top, tip.height, viewport.height);
  const spots: Record<Side, { left: number; top: number }> = {
    bottom: {
      left: clamp(target.left, tip.width, viewport.width),
      top: target.top + target.height + GAP,
    },
    top: {
      left: clamp(target.left + (target.width - tip.width) / 2, tip.width, viewport.width),
      top: target.top - tip.height - GAP,
    },
    right: { left: target.left + target.width + GAP, top: alignedTop },
    left: { left: target.left - tip.width - GAP, top: alignedTop },
  };
  const order: Side[] = [preferred, "bottom", "top", "right", "left"];
  for (const side of order) {
    const spot = spots[side];
    const fits =
      spot.left >= EDGE &&
      spot.top >= EDGE &&
      spot.left + tip.width <= viewport.width - EDGE &&
      spot.top + tip.height <= viewport.height - EDGE;
    if (fits) return spot;
  }
  return { left: centerX, top: clamp(viewport.height, tip.height, viewport.height) };
}
