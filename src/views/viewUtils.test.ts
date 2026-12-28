import { describe, expect, it } from "vitest";
import { HistoryEntry } from "../types";
import {
  inferTopicSuggestion,
  isValidFolderSuggestion,
  resolveLearnKeyword,
  suggestKeywordClient,
  suggestTopicOrCourseKeyword,
  undoneDestinationInfo,
} from "./viewUtils";

function makeEntry(fileName: string): HistoryEntry {
  return {
    id: fileName,
    timestamp_ms: 1,
    file_name: fileName,
    source_path: `C:\\Downloads\\${fileName}`,
    destination_path: `C:\\Lib\\Not sure\\${fileName}`,
    sha256: "",
    status: "needs_review",
    reason: "no rule matched",
    rule_id: null,
    duplicate_of: null,
    undone: false,
  };
}

describe("suggestKeywordClient", () => {
  it("keeps unicode letters intact and matches Rust behavior", () => {
    expect(suggestKeywordClient("résumé_2026.pdf")).toBe("résumé");
  });

  it("strips trailing digits before stopword checks and extracts course codes", () => {
    expect(suggestKeywordClient("page12_notes.pdf")).toBe("notes");
    expect(suggestKeywordClient("img01_receipt.jpg")).toBe("receipt");
    expect(suggestKeywordClient("draft2_contract.docx")).toBe("contract");
    expect(suggestKeywordClient("pxl_2026_biology.jpg")).toBe("biology");
    expect(suggestKeywordClient("CS 204 Lab.pdf")).toBe("cs-204");
    expect(suggestKeywordClient("E-jay-Detera-Resume.pdf")).toBe("resume");
    expect(suggestKeywordClient("DEC 2026 Payout_Allowance.xlsx")).toBe("payout");
    expect(suggestKeywordClient("Gemini_Generated_Gif_4eu6764eu6764eu6.gif")).not.toBe(
      "4eu6764eu6764eu6",
    );
  });
  it("limits Activity badge suggestions to course codes and known topics", () => {
    expect(suggestTopicOrCourseKeyword("empty_zero.pdf")).toBeNull();
    expect(suggestTopicOrCourseKeyword("corrupt.pdf")).toBeNull();
    expect(suggestTopicOrCourseKeyword("corrupt.png")).toBeNull();
    expect(suggestTopicOrCourseKeyword("Gemini_Generated_Gif_4eu6764eu6764eu6.gif")).toBeNull();
    expect(suggestTopicOrCourseKeyword("E-jay-Detera-Resume.pdf")).toBe("resume");
    expect(suggestTopicOrCourseKeyword("CS 204 Lab.pdf")).toBe("cs-204");
  });
});

describe("resolveLearnKeyword", () => {
  it("prefers the typed folder token when it appears in selected filenames", () => {
    const entries = [makeEntry("E-jay-Detera-Resume.pdf")];
    expect(resolveLearnKeyword("Resume", entries, "jay")).toBe("resume");
    expect(resolveLearnKeyword("Resumes", entries, "jay")).toBe("resume");
  });

  it("falls back cleanly when folder does not appear in filenames or is too short", () => {
    const entries = [makeEntry("IMG_001.png")];
    expect(resolveLearnKeyword("Physics", entries, null)).toBe("physics");
    expect(resolveLearnKeyword("X", entries, null)).toBeNull();
  });
});

describe("inferTopicSuggestion", () => {
  it("uses token boundaries so substrings do not false-positive", () => {
    expect(inferTopicSuggestion([makeEntry("billboard_design.png")])).toBeNull();
    expect(inferTopicSuggestion([makeEntry("presume.pdf")])).toBeNull();
    expect(inferTopicSuggestion([makeEntry("himalayas.jpg")])).toBeNull();
    expect(inferTopicSuggestion([makeEntry("soa_notes.pdf")])).toBeNull();
    expect(inferTopicSuggestion([makeEntry("gcash_receipt_01.png")])).toBe("Receipts");
  });
});

describe("isValidFolderSuggestion", () => {
  it("rejects reserved and traversal names while allowing valid subjects", () => {
    expect(isValidFolderSuggestion("IT-301")).toBe(true);
    expect(isValidFolderSuggestion("Not sure")).toBe(false);
    expect(isValidFolderSuggestion("_Duplicates")).toBe(false);
    expect(isValidFolderSuggestion("CON")).toBe(false);
    expect(isValidFolderSuggestion("CONIN$")).toBe(false);
    expect(isValidFolderSuggestion("CONOUT$")).toBe(false);
    expect(isValidFolderSuggestion("trail.")).toBe(false);
    expect(isValidFolderSuggestion("../escape")).toBe(false);
  });
});

describe("undoneDestinationInfo", () => {
  it("detects watched folders, subfolders, prefix traps, and unwatched origins", () => {
    const watched = ["C:\\Users\\demo\\Downloads"];

    const exact = undoneDestinationInfo("C:\\Users\\demo\\Downloads\\notes.pdf", watched);
    expect(exact.folderName).toBe("Downloads");
    expect(exact.isWatched).toBe(true);
    expect(exact.tooltip).toBe("This went back to Downloads. To sort it again, drop it on Iggy.");

    const nested = undoneDestinationInfo("c:/users/demo/downloads/Week 1/notes.pdf", watched);
    expect(nested.folderName).toBe("Week 1");
    expect(nested.isWatched).toBe(true);

    const prefixTrap = undoneDestinationInfo("C:\\Users\\demo\\Downloads2\\notes.pdf", watched);
    expect(prefixTrap.folderName).toBe("Downloads2");
    expect(prefixTrap.isWatched).toBe(false);
    expect(prefixTrap.tooltip).toBe("This went back to Downloads2. To sort it again, drop it on Iggy.");

    const desktop = undoneDestinationInfo("C:\\Users\\demo\\Desktop\\drop.pdf", watched);
    expect(desktop.folderName).toBe("Desktop");
    expect(desktop.isWatched).toBe(false);
    expect(desktop.tooltip).toBe("This went back to Desktop. To sort it again, drop it on Iggy.");
  });
});
