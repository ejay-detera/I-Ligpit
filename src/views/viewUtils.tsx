import { useState } from "react";
import { HistoryEntry } from "../types";

export interface RuleDraft {
  id: string | null;
  name: string;
  folder: string;
  keywords: string;
  extensions: string;
  enabled: boolean;
}

export const EMPTY_DRAFT: RuleDraft = {
  id: null,
  name: "",
  folder: "",
  keywords: "",
  extensions: "",
  enabled: true,
};

export interface CreateFolderModalState {
  mode: "review" | "duplicate";
  targetName: string;
  entries: HistoryEntry[];
  learnKeyword: string | null;
  baseLearnKeyword?: string | null;
  learnKeywordEdited?: boolean;
  saveRule: boolean;
  sourceKey: string;
  onSuccess?: () => void;
}

const KEYWORD_STOPWORDS = new Set([
  "screenshot",
  "screen",
  "shot",
  "snip",
  "capture",
  "img",
  "image",
  "photo",
  "picture",
  "pic",
  "document",
  "doc",
  "file",
  "download",
  "copy",
  "final",
  "new",
  "draft",
  "untitled",
  "scan",
  "page",
  "part",
  "version",
  "ver",
  "rev",
  "pxl",
  "dsc",
  "mvimg",
  "received",
  "whatsapp",
  "viber",
  "fb",
  "zoom",
  "the",
  "and",
  "for",
  "with",
]);

function isKeywordStopword(tok: string): boolean {
  if (KEYWORD_STOPWORDS.has(tok)) return true;
  const alphaPrefix = tok.replace(/\d+$/, "");
  return alphaPrefix.length > 0 && KEYWORD_STOPWORDS.has(alphaPrefix);
}

const RESERVED_WIN_NAMES = new Set([
  "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$",
  "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
  "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
]);

const MONTH_TOKENS = new Set([
  "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec",
]);

const TOPIC_KEYWORDS = new Set([
  "resume",
  "resumes",
  "cv",
  "certificate",
  "certificates",
  "cert",
  "diploma",
  "receipt",
  "receipts",
  "invoice",
  "invoices",
  "billing",
  "syllabus",
  "lecture",
  "lectures",
  "midterm",
  "quiz",
  "exam",
  "assignment",
  "homework",
  "notes",
  "report",
  "thesis",
  "worksheet",
  "slides",
  "transcript",
  "contract",
  "payroll",
  "payslip",
  "payout",
  "audit",
  "tax",
  "schedule",
]);

function isCourseCodePair(alpha: string, digits: string): boolean {
  if (!/^[a-z]{2,5}$/.test(alpha) || isKeywordStopword(alpha) || MONTH_TOKENS.has(alpha)) {
    return false;
  }
  return /^\d{2,4}[a-z]?$/.test(digits);
}

function isCompactCourseCode(tok: string): boolean {
  const m = /^([a-z]{2,5})(\d{2,4}[a-z]?)$/.exec(tok);
  if (!m) return false;
  return isCourseCodePair(m[1], m[2]);
}

function filenameTokens(fileName: string): string[] {
  const dot = fileName.lastIndexOf(".");
  const stem = (dot > 0 ? fileName.slice(0, dot) : fileName).toLowerCase();
  return stem.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
}

export function suggestTopicOrCourseKeyword(fileName: string): string | null {
  const rawTokens = filenameTokens(fileName);
  for (let i = 0; i < rawTokens.length; i++) {
    const tok = rawTokens[i];
    if (isCompactCourseCode(tok)) {
      return tok;
    }
    if (i + 1 < rawTokens.length && isCourseCodePair(tok, rawTokens[i + 1])) {
      return `${tok}-${rawTokens[i + 1]}`;
    }
  }
  return rawTokens.find((t) => TOPIC_KEYWORDS.has(t)) ?? null;
}

export function suggestKeywordClient(fileName: string): string | null {
  const strong = suggestTopicOrCourseKeyword(fileName);
  if (strong) return strong;
  const rawTokens = filenameTokens(fileName);
  return (
    rawTokens.find(
      (t) => t.length >= 3 && !/^\d+$/.test(t) && !isKeywordStopword(t),
    ) ?? null
  );
}

export function resolveLearnKeyword(
  targetFolder: string,
  entries: HistoryEntry[],
  fallbackKeyword: string | null,
): string | null {
  const cleanFolder = targetFolder.trim().toLowerCase();
  if (cleanFolder.length >= 2) {
    const folderTokens = cleanFolder.split(/[^\p{L}\p{N}]+/u).filter((t) => t.length >= 2);
    const fileTokList: string[] = [];
    for (const entry of entries) {
      fileTokList.push(...filenameTokens(entry.file_name));
    }
    for (const fTok of folderTokens) {
      const matched = fileTokList.find(
        (t) => t === fTok || `${t}s` === fTok || `${fTok}s` === t,
      );
      if (matched) return matched;
    }
  }
  if (fallbackKeyword && fallbackKeyword.trim().length >= 2) {
    return fallbackKeyword.trim().toLowerCase();
  }
  return cleanFolder.length >= 2 ? cleanFolder : null;
}

export function inferTopicSuggestion(entries: HistoryEntry[]): string | null {
  const counts = new Map<string, number>();
  const bump = (topic: string) => counts.set(topic, (counts.get(topic) ?? 0) + 1);
  for (const entry of entries) {
    const lower = entry.file_name.toLowerCase();
    const dot = lower.lastIndexOf(".");
    const ext = dot > 0 ? lower.slice(dot + 1) : "";
    const stem = (dot > 0 ? lower.slice(0, dot) : lower).replace(/[^\p{L}\p{N}]+/gu, " ");
    if (/\b(receipt|receipts|invoice|invoices|bill|bills|gcash|maya)\b/.test(stem)) {
      bump("Receipts");
    } else if (/\b(certificate|certificates|diploma|cert)\b/.test(stem)) {
      bump("Certificates");
    } else if (/\b(resume|resumes|cv)\b/.test(stem)) {
      bump("Resumes");
    } else if (ext === "ppt" || ext === "pptx") {
      bump("Slides");
    } else if (ext === "xls" || ext === "xlsx" || ext === "csv") {
      bump("Spreadsheets");
    }
  }
  let best: string | null = null;
  let bestCount = 0;
  for (const [topic, count] of counts.entries()) {
    if (count > bestCount) {
      best = topic;
      bestCount = count;
    }
  }
  return best;
}

export function isValidFolderSuggestion(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.endsWith(".") || trimmed.includes("..")) return false;
  if (/[\\/:*?"<>|\u0000-\u001f]/.test(trimmed)) return false;
  const lower = trimmed.toLowerCase();
  if (lower === "not sure" || lower === "_duplicates") return false;
  const stem = trimmed.split(".")[0].toUpperCase();
  return !RESERVED_WIN_NAMES.has(stem);
}

export function formatFolderSuggestionName(raw: string): string {
  const trimmed = raw.trim();
  if (/^[a-z]{2,5}[-_ ]?\d{2,4}[a-z]?$/i.test(trimmed)) {
    return trimmed.toUpperCase().replace(/[_ ]+/g, "-");
  }
  return trimmed
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1).toLowerCase())
    .join(" ");
}

export function pickTopKeyword(entries: HistoryEntry[]): string {
  const counts = new Map<string, number>();
  for (const entry of entries) {
    const kw = suggestKeywordClient(entry.file_name);
    if (!kw) continue;
    counts.set(kw, (counts.get(kw) ?? 0) + 1);
  }
  let best = "";
  let bestCount = 0;
  for (const [kw, count] of counts.entries()) {
    if (count > bestCount) {
      best = kw;
      bestCount = count;
    }
  }
  return best;
}

export function extractFolderLabel(fullPath: string, root: string): string {
  const normFull = fullPath.replace(/\//g, "\\");
  const normRoot = root.replace(/\//g, "\\").replace(/\\+$/, "");
  let rel = normFull;
  if (normRoot && normFull.toLowerCase().startsWith(`${normRoot.toLowerCase()}\\`)) {
    rel = normFull.slice(normRoot.length + 1);
  }
  const slash = rel.lastIndexOf("\\");
  if (slash > 0) {
    return rel.slice(0, slash);
  }
  return rel;
}

export function baseName(fullPath: string): string {
  const norm = fullPath.replace(/\//g, "\\");
  const slash = norm.lastIndexOf("\\");
  return slash >= 0 ? norm.slice(slash + 1) : norm;
}

export interface UndoneDestinationInfo {
  folderName: string;
  isWatched: boolean;
  tooltip: string;
}

export function undoneDestinationInfo(
  sourcePath: string,
  watchedDirs: string[],
): UndoneDestinationInfo {
  const norm = sourcePath.replace(/\//g, "\\").replace(/\\+$/, "");
  const slash = norm.lastIndexOf("\\");
  const parentDir = slash > 0 ? norm.slice(0, slash) : "";
  const folderName = parentDir ? baseName(parentDir) || "original folder" : "original folder";
  const parentLower = parentDir.toLowerCase();
  const isWatched =
    parentLower.length > 0 &&
    watchedDirs.some((dir) => {
      const wLower = dir.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
      return (
        wLower.length > 0 &&
        (parentLower === wLower || parentLower.startsWith(`${wLower}\\`))
      );
    });
  const tooltip = isWatched
    ? `This went back to ${folderName}. Press Scan now to sort it again.`
    : `This went back to ${folderName}. Drop it on Iggy to sort it again.`;
  return { folderName, isWatched, tooltip };
}

export function renderPathWithBreaks(fullPath: string): React.ReactNode {
  const parts = fullPath.split("\\");
  return parts.map((part, idx) => (
    <span key={`${idx}-${part}`}>
      {part}
      {idx < parts.length - 1 && (
        <>
          {"\\"}
          <wbr />
        </>
      )}
    </span>
  ));
}

export function sameWinPath(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  return (
    a.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase() ===
    b.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase()
  );
}

export interface PageSlice<T> {
  items: T[];
  page: number;
  totalPages: number;
  start: number;
  end: number;
  total: number;
}

export function paginate<T>(items: T[], rawPage: number, pageSize: number): PageSlice<T> {
  const total = items.length;
  const totalPages = Math.max(1, Math.ceil(total / pageSize));
  const page = Math.min(Math.max(1, rawPage), totalPages);
  const offset = (page - 1) * pageSize;
  return {
    items: items.slice(offset, offset + pageSize),
    page,
    totalPages,
    start: total === 0 ? 0 : offset + 1,
    end: Math.min(total, offset + pageSize),
    total,
  };
}

function buildPageNumbers(current: number, totalPages: number): (number | "ellipsis")[] {
  if (totalPages <= 7) {
    return Array.from({ length: totalPages }, (_, i) => i + 1);
  }
  const pages: (number | "ellipsis")[] = [1];
  const left = Math.max(2, current - 1);
  const right = Math.min(totalPages - 1, current + 1);
  if (left > 2) pages.push("ellipsis");
  for (let p = left; p <= right; p++) pages.push(p);
  if (right < totalPages - 1) pages.push("ellipsis");
  pages.push(totalPages);
  return pages;
}

export function PaginationBar({
  page,
  totalPages,
  start,
  end,
  total,
  unit,
  standalone = false,
  onPageChange,
}: {
  page: number;
  totalPages: number;
  start: number;
  end: number;
  total: number;
  unit?: string;
  standalone?: boolean;
  onPageChange: (next: number) => void;
}) {
  const [jumpInput, setJumpInput] = useState("");
  if (totalPages <= 1) return null;
  const nums = buildPageNumbers(page, totalPages);

  function handleJump(e: React.FormEvent) {
    e.preventDefault();
    const parsed = Number.parseInt(jumpInput.trim(), 10);
    if (Number.isNaN(parsed)) return;
    const target = Math.min(Math.max(1, parsed), totalPages);
    setJumpInput("");
    onPageChange(target);
  }

  return (
    <nav
      className={`pagination-bar ${standalone ? "pagination-standalone" : ""}`}
      aria-label="Pagination"
    >
      <span className="pagination-summary">
        Showing {start}–{end} of {total}
        {unit ? ` ${unit}` : ""}
      </span>
      <div className="pagination-right">
        <div className="pagination-controls">
          <button
            type="button"
            className="btn btn-sm"
            disabled={page <= 1}
            onClick={() => onPageChange(page - 1)}
          >
            Previous
          </button>
          {nums.map((item, idx) =>
            item === "ellipsis" ? (
              <span key={`e-${idx}`} className="pagination-ellipsis" aria-hidden="true">
                …
              </span>
            ) : (
              <button
                key={item}
                type="button"
                className={`btn btn-sm pagination-num ${item === page ? "btn-primary" : "btn-quiet"}`}
                aria-current={item === page ? "page" : undefined}
                onClick={() => onPageChange(item)}
              >
                {item}
              </button>
            ),
          )}
          <button
            type="button"
            className="btn btn-sm"
            disabled={page >= totalPages}
            onClick={() => onPageChange(page + 1)}
          >
            Next
          </button>
        </div>
        <form className="pagination-jump" noValidate onSubmit={handleJump}>
          <label className="pagination-summary" htmlFor={`page-jump-${unit ?? "items"}-${total}-${page}`}>
            Go to
          </label>
          <input
            id={`page-jump-${unit ?? "items"}-${total}-${page}`}
            type="number"
            min={1}
            max={totalPages}
            inputMode="numeric"
            className="input pagination-jump-input"
            placeholder={String(page)}
            aria-label={`Jump to page (1 to ${totalPages})`}
            value={jumpInput}
            onChange={(e) => setJumpInput(e.target.value)}
          />
          <button type="submit" className="btn btn-sm" disabled={!jumpInput.trim()}>
            Go
          </button>
        </form>
      </div>
    </nav>
  );
}
