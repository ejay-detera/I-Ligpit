export type MascotClickAction = "toggle_popover" | "open_main_window" | "undock_mascot";

export function resolveMascotClick(
  isSideTab: boolean,
  isDoubleClick: boolean,
  startedDrag: boolean,
): MascotClickAction | null {
  if (startedDrag) return null;
  if (!isDoubleClick) return "toggle_popover";
  return isSideTab ? "undock_mascot" : "open_main_window";
}
