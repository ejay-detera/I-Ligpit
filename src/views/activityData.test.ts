import { describe, expect, it } from "vitest";
import { AppSnapshot, HistoryEntry, ScanProgress } from "../types";
import { buildActivityRows, heroState, pickFolders } from "./activityData";

function makeSnapshot(overrides?: Partial<AppSnapshot["config"]>, missing: string[] = []): AppSnapshot {
  return {
    config: {
      watched_dirs: ["C:\\Users\\demo\\Downloads"],
      destination_root: "C:\\Users\\demo\\Documents\\I-Ligpit Library",
      dry_run: false,
      paused: false,
      rules: [],
      mascot: {
        enabled: true,
        mode: "stand",
        peek_edge: "none",
        position: null,
        auto_hide_fullscreen: true,
        sound_enabled: true,
        reduced_motion: false,
      },
      first_run_completed: true,
      tutorial_completed: true,
      shortcut_enabled: true,
      ...overrides,
    },
    subject_folders: ["IT-301", "Math", "Receipts"],
    history: [],
    pending_review_count: 0,
    shortcut_label: "Alt+Shift+S",
    shortcut_status: null,
    autostart_enabled: false,
    missing_watched_dirs: missing,
  };
}

function makeScan(active = true, paused = false): ScanProgress {
  return {
    active,
    kind: "watched",
    current: 18,
    total: 50,
    remaining: 12,
    batch_number: 1,
    paused,
    auto_continue: false,
    current_file: "notes.pdf",
    source_label: "Downloads",
    moved: 0,
    needs_review: 0,
    duplicate: 0,
    dry_run: 0,
    cancelled: false,
    done: false,
  };
}

function makeMove(
  id: string,
  destRel: string,
  status: HistoryEntry["status"] = "moved",
  undone = false,
): HistoryEntry {
  return {
    id,
    timestamp_ms: 1,
    file_name: `${id}.pdf`,
    source_path: `C:\\Users\\demo\\Downloads\\${id}.pdf`,
    destination_path: `C:\\Users\\demo\\Documents\\I-Ligpit Library\\${destRel}\\${id}.pdf`,
    sha256: "",
    status,
    reason: "matched",
    rule_id: null,
    duplicate_of: null,
    undone,
  };
}

describe("heroState", () => {
  it("follows priority: loading > paused > missing > no-folder > scanning > dry-run > watching", () => {
    expect(heroState(null, makeScan())).toMatchObject({ kind: "loading" });

    expect(
      heroState(makeSnapshot({ paused: true, dry_run: true }, ["D:\\Gone"]), makeScan()),
    ).toMatchObject({ kind: "paused", title: "Sorting is paused" });

    expect(
      heroState(makeSnapshot({ dry_run: true }, ["D:\\Gone"]), makeScan()),
    ).toMatchObject({ kind: "missing", sub: "D:\\Gone" });

    expect(
      heroState(makeSnapshot({ watched_dirs: [], dry_run: true }), makeScan()),
    ).toMatchObject({ kind: "no-folder" });

    expect(heroState(makeSnapshot({ dry_run: true }), makeScan(true, false))).toMatchObject({
      kind: "scanning",
      title: "Scanning 18 of 50",
      sub: "Source: Downloads",
    });

    expect(heroState(makeSnapshot({ dry_run: true }), makeScan(true, true))).toMatchObject({
      kind: "scanning",
      title: "Scan paused",
    });

    expect(heroState(makeSnapshot({ dry_run: true }), makeScan(false, false))).toMatchObject({
      kind: "dry-run",
    });

    expect(heroState(makeSnapshot(), null)).toMatchObject({
      kind: "watching",
      title: "Iggy is watching 1 folder",
    });
  });
});

describe("pickFolders", () => {
  const root = "C:\\Users\\demo\\Documents\\I-Ligpit Library";

  it("picks recent non-undone moved folders first, excludes Not sure and _Duplicates, and caps at 4", () => {
    const history = [
      makeMove("undone", "Math", "moved", true),
      makeMove("dup", "_Duplicates", "duplicate", false),
      makeMove("ns", "Not sure", "needs_review", false),
      makeMove("dry", "Receipts", "dry_run", false),
      makeMove("r1", "it-301\\Week 2"),
      makeMove("r2", "Receipts"),
      makeMove("r3", "IT-301"),
    ];
    const subjects = ["School", "Math", "Receipts", "IT-301", "Extra", "Not sure", "_Duplicates"];
    expect(pickFolders(history, subjects, root)).toEqual(["IT-301", "Receipts", "School", "Math"]);
  });

  it("works when fewer than 4 folders exist", () => {
    expect(pickFolders([], ["Receipts", "Not sure"], root)).toEqual(["Receipts"]);
    expect(pickFolders([], [], root)).toEqual([]);
  });
});

describe("buildActivityRows", () => {
  it("adds newest-first Undid rows when undone_at_ms is set and omits them when filtered or legacy", () => {
    const legacy = { ...makeMove("legacy", "Math", "undone", true), timestamp_ms: 100 };
    const undone = {
      ...makeMove("restored", "School", "undone", true),
      timestamp_ms: 200,
      undone_at_ms: 500,
    };
    const active = { ...makeMove("active", "School", "moved", false), timestamp_ms: 300 };

    const allRows = buildActivityRows([active, undone, legacy], true);
    expect(allRows.map((r) => `${r.kind}:${r.entry.id}`)).toEqual([
      "undo:restored",
      "entry:active",
      "entry:restored",
      "entry:legacy",
    ]);

    const tie = {
      ...makeMove("same-ms", "School", "undone", true),
      timestamp_ms: 400,
      undone_at_ms: 400,
    };
    expect(buildActivityRows([tie], true).map((r) => r.kind)).toEqual(["undo", "entry"]);

    expect(buildActivityRows([active, undone, legacy], false).map((r) => r.kind)).toEqual([
      "entry",
      "entry",
      "entry",
    ]);
  });
});
