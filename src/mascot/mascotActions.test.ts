import { describe, expect, it } from "vitest";
import { resolveMascotClick } from "./mascotActions";

describe("resolveMascotClick", () => {
  it("opens the main window on 3D Iggy double-click and undocks when side-docked", () => {
    expect(resolveMascotClick(false, true, false)).toBe("open_main_window");
    expect(resolveMascotClick(true, true, false)).toBe("undock_mascot");
  });

  it("toggles the popover on single click and ignores drag releases", () => {
    expect(resolveMascotClick(false, false, false)).toBe("toggle_popover");
    expect(resolveMascotClick(true, false, false)).toBe("toggle_popover");
    expect(resolveMascotClick(false, true, true)).toBeNull();
    expect(resolveMascotClick(false, false, true)).toBeNull();
  });
});
