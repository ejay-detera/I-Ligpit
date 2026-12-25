import { describe, expect, it } from "vitest";
import { highlightBox, placeTip, tourSteps } from "./tour";

const viewport = { width: 1160, height: 640 };
const tip = { width: 288, height: 180 };

describe("tourSteps", () => {
  it("describes a paused app without claiming preview mode", () => {
    const banner = tourSteps("paused", true, true).find((s) => s.id === "banner");
    expect(banner?.text).toContain("paused");
    expect(banner?.text).not.toContain("Preview");
  });

  it("falls back to the sidebar pause card when the right column is hidden", () => {
    const steps = tourSteps("watching", true, true);
    expect(steps[steps.length - 1].targets).toEqual(["rail", "sidebar-status"]);
  });
});

describe("highlightBox", () => {
  it("returns null when every target is hidden", () => {
    expect(highlightBox([{ left: 0, top: 0, width: 0, height: 0 }], viewport)).toBeNull();
  });

  it("joins several targets and keeps the box inside the window", () => {
    const box = highlightBox(
      [
        { left: 14, top: 100, width: 200, height: 40 },
        { left: 14, top: 600, width: 200, height: 200 },
      ],
      viewport,
    );
    expect(box).toEqual({ left: 10, top: 96, width: 208, height: 542 });
  });
});

describe("placeTip", () => {
  it("centers when there is no target", () => {
    expect(placeTip(null, tip, viewport, "bottom")).toEqual({ left: 436, top: 230 });
  });

  it("uses the preferred side when it fits", () => {
    const target = { left: 240, top: 90, width: 600, height: 150 };
    expect(placeTip(target, tip, viewport, "bottom")).toEqual({ left: 240, top: 252 });
  });

  it("picks another side when the preferred one would leave the window", () => {
    const card = { left: 14, top: 510, width: 196, height: 110 };
    expect(placeTip(card, tip, viewport, "left")).toEqual({ left: 8, top: 318 });
  });

  it("stays inside the window when the target fills it", () => {
    const everything = { left: 2, top: 2, width: 1156, height: 636 };
    expect(placeTip(everything, tip, viewport, "top")).toEqual({ left: 436, top: 452 });
  });
});
