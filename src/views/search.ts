function stripPunct(value: string): string {
  return value.replace(/[^\p{L}\p{N}]+/gu, "");
}

function isPlainWord(value: string): boolean {
  return /^[\p{L}\p{N}]+$/u.test(value);
}

function maxEditDistance(len: number): number {
  if (len <= 2) return 0;
  if (len <= 5) return 1;
  return 2;
}

function osaDistanceWithin(aRaw: string, bRaw: string, maxDist: number): boolean {
  if (Math.abs(aRaw.length - bRaw.length) > maxDist) return false;
  const a = Array.from(aRaw);
  const b = Array.from(bRaw);
  const n = a.length;
  const m = b.length;
  if (Math.abs(n - m) > maxDist) return false;
  if (n === 0) return m <= maxDist;
  if (m === 0) return n <= maxDist;

  let prevPrev = new Array<number>(m + 1).fill(0);
  let prev = Array.from({ length: m + 1 }, (_, j) => j);
  let curr = new Array<number>(m + 1).fill(0);

  for (let i = 1; i <= n; i++) {
    curr[0] = i;
    let rowMin = curr[0];
    for (let j = 1; j <= m; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      let val = Math.min(prev[j] + 1, curr[j - 1] + 1, prev[j - 1] + cost);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        val = Math.min(val, prevPrev[j - 2] + 1);
      }
      curr[j] = val;
      if (val < rowMin) rowMin = val;
    }
    if (rowMin > maxDist) return false;
    const swap = prevPrev;
    prevPrev = prev;
    prev = curr;
    curr = swap;
  }

  return prev[m] <= maxDist;
}

interface PreparedField {
  raw: string;
  stripped: string;
  tokens: string[];
}

function prepareField(field: string): PreparedField {
  const raw = field.toLowerCase();
  const tokens = raw.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  return { raw, stripped: tokens.join(""), tokens };
}

function tokenMatchesField(rawTok: string, strippedTok: string, allowFuzzy: boolean, field: PreparedField): boolean {
  if (field.raw.includes(rawTok)) return true;
  if (strippedTok.length > 0 && field.stripped.includes(strippedTok)) return true;
  if (!allowFuzzy) return false;

  const maxDist = maxEditDistance(strippedTok.length);
  if (maxDist === 0) return false;

  for (let i = 0; i < field.tokens.length; i++) {
    const tok = field.tokens[i];
    if (osaDistanceWithin(strippedTok, tok, maxDist)) return true;
    if (i + 1 < field.tokens.length && osaDistanceWithin(strippedTok, tok + field.tokens[i + 1], maxDist)) {
      return true;
    }
  }
  return false;
}

export function fuzzyMatches(query: string, fields: (string | null | undefined)[]): boolean {
  const trimmed = query.trim().toLowerCase();
  if (!trimmed) return true;

  const queryTokens = trimmed.split(/\s+/).filter(Boolean);
  const prepared = fields
    .filter((f): f is string => typeof f === "string" && f.length > 0)
    .map(prepareField);

  if (prepared.length === 0) return false;

  for (const rawTok of queryTokens) {
    const allowFuzzy = isPlainWord(rawTok);
    const strippedTok = stripPunct(rawTok);
    if (!prepared.some((field) => tokenMatchesField(rawTok, strippedTok, allowFuzzy, field))) {
      return false;
    }
  }
  return true;
}
