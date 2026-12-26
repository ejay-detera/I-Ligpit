import { describe, expect, it } from "vitest";
import { fuzzyMatches } from "./search";

describe("fuzzyMatches", () => {
  it("returns true for blank queries", () => {
    expect(fuzzyMatches("", ["anything.pdf"])).toBe(true);
    expect(fuzzyMatches("   ", [])).toBe(true);
  });

  it("matches case-insensitively and across multiple fields", () => {
    expect(fuzzyMatches("school lecture", ["notes.pdf", "C:\\Lib\\School\\notes.pdf", "Lecture match"])).toBe(true);
    expect(fuzzyMatches("missing", ["notes.pdf", "School"])).toBe(false);
  });

  it("ignores punctuation separators like it301 for IT-301", () => {
    expect(fuzzyMatches("it301", ["IT-301_Lecture1.pdf"])).toBe(true);
    expect(fuzzyMatches("it-301", ["IT301_Lecture1.pdf"])).toBe(true);
    expect(fuzzyMatches("it302", ["IT-301_Lecture1.pdf"])).toBe(true);
  });

  it("forgives small typos and transpositions without over-matching short queries", () => {
    expect(fuzzyMatches("resme", ["E-jay-Detera-Resume.pdf"])).toBe(true);
    expect(fuzzyMatches("resuem", ["E-jay-Detera-Resume.pdf"])).toBe(true);
    expect(fuzzyMatches("lectrue", ["IT-301_Lecture1.pdf"])).toBe(true);
    expect(fuzzyMatches("rz", ["E-jay-Detera-Resume.pdf"])).toBe(false);
    expect(fuzzyMatches("xy", ["IT-301_Lecture1.pdf"])).toBe(false);
    expect(fuzzyMatches("zzzzzz", ["E-jay-Detera-Resume.pdf"])).toBe(false);
  });

  it("does not fuzzy-match punctuated filename queries against unrelated files", () => {
    expect(fuzzyMatches("report (1).pdf", ["report (1).pdf"])).toBe(true);
    expect(fuzzyMatches("report (1).pdf", ["report.pdf"])).toBe(false);
    expect(fuzzyMatches("same_name.pdf", ["same_name.pdf"])).toBe(true);
    expect(fuzzyMatches("same_name.pdf", ["other_name.pdf"])).toBe(false);
  });
});
