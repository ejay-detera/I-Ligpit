import { describe, expect, it } from "vitest";
import { HistoryEntry } from "../types";
import {
  inferTopicSuggestion,
  isValidFolderSuggestion,
  suggestKeywordClient,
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
    expect(isValidFolderSuggestion("trail.")).toBe(false);
    expect(isValidFolderSuggestion("../escape")).toBe(false);
  });
});
