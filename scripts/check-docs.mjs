#!/usr/bin/env node
/**
 * Read-only structural validator for foundation-md (--mode=template | --mode=project | --check-drift).
 * Zero external dependencies; --check-drift runs read-only git log ancestry checks.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const args = process.argv.slice(2);
const modeArg = args.find((a) => a.startsWith('--mode='));
const rootArg = args.find((a) => a.startsWith('--root='));
const checkDrift = args.includes('--check-drift');
const mode = modeArg ? modeArg.split('=')[1] : 'template';
const root = path.resolve(rootArg ? rootArg.split('=')[1] : process.cwd());

if (mode !== 'template' && mode !== 'project') {
  console.error(`Invalid --mode=${mode}. Use --mode=template or --mode=project.`);
  process.exit(2);
}

const MAX_AGENTS_LINES = 150;
const IGNORE_DIRS = new Set(['.git', 'node_modules', '.next', 'dist', 'build', 'Not sure', 'School', 'Screenshots', '_Duplicates']);
const TEMPLATE_ONLY = new Set(['README.md', 'CUSTOMIZING.md', 'tests/template-cases.md']);
const PROJECT_TEMPLATE_SKIP = new Set(['docs/adr/ADR-0000-template.md']);
const ROOT_MD_ALLOWLIST = new Set([
  'README.md',
  'AGENTS.md',
  'CLAUDE.md',
  'CONTRIBUTING.md',
  'CHANGELOG.md',
  'SECURITY.md',
  'LICENSE.md',
  'CODE_OF_CONDUCT.md',
]);
const ADR_STATUSES = new Set(['proposed', 'accepted', 'rejected', 'deprecated', 'superseded']);
const findings = [];

function walk(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (IGNORE_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(full));
    else if (entry.isFile() && entry.name.endsWith('.md')) out.push(full);
  }
  return out;
}

function slugify(heading) {
  return heading
    .toLowerCase()
    .replace(/[`*_~]/g, '')
    .replace(/[^\p{L}\p{N}\s-]/gu, '')
    .trim()
    .replace(/\s+/g, '-');
}

function parseFrontmatter(content) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(content);
  if (!m) return null;
  const data = {};
  for (const rawLine of m[1].split(/\r?\n/)) {
    const clean = rawLine.replace(/\s+#.*$/, '').trim();
    if (!clean) continue;
    const sep = clean.indexOf(':');
    if (sep === -1) continue;
    const key = clean.slice(0, sep).trim();
    const val = clean.slice(sep + 1).trim();
    data[key] = val;
  }
  return data;
}

function parseScopeList(raw) {
  if (!raw || raw === 'null') return [];
  const trimmed = raw.replace(/^\[/, '').replace(/\]$/, '').trim();
  if (!trimmed) return [];
  return trimmed.split(',').map((s) => s.trim().replace(/^['"]|['"]$/g, '')).filter(Boolean);
}

function git(cmdArgs) {
  return execFileSync('git', cmdArgs, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
}

function checkAncestryDrift(docRel, scopePath) {
  try {
    const docHash = git(['log', '-1', '--format=%H', '--', docRel]);
    const codeHash = git(['log', '-1', '--format=%H', '--', scopePath]);
    if (!docHash || !codeHash) return `can't tell: no commit touches ${docRel} or ${scopePath}`;
    const shallowFile = path.resolve(root, git(['rev-parse', '--git-path', 'shallow']));
    if (fs.existsSync(shallowFile)) {
      const boundary = new Set(fs.readFileSync(shallowFile, 'utf8').split(/\r?\n/).filter(Boolean));
      if (boundary.has(docHash) || boundary.has(codeHash)) {
        return `can't tell: shallow boundary hit for ${docRel} vs ${scopePath}`;
      }
    }
    if (docHash === codeHash) return null;
    try {
      git(['merge-base', '--is-ancestor', docHash, codeHash]);
      return `stale: ${scopePath} changed after ${docRel}`;
    } catch {
      try {
        git(['merge-base', '--is-ancestor', codeHash, docHash]);
        return null;
      } catch {
        return `can't tell: divergent history for ${docRel} vs ${scopePath}`;
      }
    }
  } catch {
    return `can't tell: git unavailable for ${docRel} vs ${scopePath}`;
  }
}

const mdFiles = walk(root);
const anchorsByFile = new Map();

for (const file of mdFiles) {
  const lines = fs.readFileSync(file, 'utf8').split(/\r?\n/);
  const slugs = new Set();
  let inFence = false;
  for (const line of lines) {
    if (/^\s*```/.test(line)) { inFence = !inFence; continue; }
    if (inFence) continue;
    const m = /^#{1,6}\s+(.+?)\s*$/.exec(line);
    if (m) slugs.add(slugify(m[1]));
  }
  anchorsByFile.set(file, slugs);
}

for (const file of mdFiles) {
  const rel = path.relative(root, file).replace(/\\/g, '/');
  if (mode === 'project' && (TEMPLATE_ONLY.has(rel) || rel.startsWith('extras/'))) continue;
  const content = fs.readFileSync(file, 'utf8');
  const lines = content.split(/\r?\n/);
  let inFence = false;
  let fenceStart = 0;

  if (rel === 'AGENTS.md' && lines.length > MAX_AGENTS_LINES) {
    findings.push(`${rel}:1 [AGENT_BUDGET_EXCEEDED] ${lines.length} lines exceeds ${MAX_AGENTS_LINES}-line limit; move details to docs/ or nested AGENTS.md.`);
  }

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNo = i + 1;
    if (/^\s*```/.test(line)) {
      if (!inFence) fenceStart = lineNo;
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;

    const stripped = line.replace(/`[^`]*`/g, '');
    const linkRe = /!?\[[^\]]*\]\(([^)]+)\)/g;
    for (const m of stripped.matchAll(linkRe)) {
      const raw = m[1].trim().split(/\s+/)[0];
      if (/^(https?:|mailto:|tel:)/i.test(raw)) continue;
      const [targetPath, anchor] = raw.split('#');
      const resolved = targetPath ? path.resolve(path.dirname(file), targetPath) : file;
      if (!fs.existsSync(resolved)) {
        findings.push(`${rel}:${lineNo} [BROKEN_LINK] Target missing: ${raw}`);
        continue;
      }
      if (anchor && resolved.endsWith('.md')) {
        const anchors = anchorsByFile.get(resolved);
        if (anchors && !anchors.has(anchor.toLowerCase())) {
          findings.push(`${rel}:${lineNo} [BROKEN_ANCHOR] Heading #${anchor} not found in ${path.relative(root, resolved).replace(/\\/g, '/')}`);
        }
      }
    }

    if (/\[DEMO_PASSWORD\]/.test(line)) {
      findings.push(`${rel}:${lineNo} [SECRET_PLACEHOLDER] Remove [DEMO_PASSWORD]; reference seed script or env var instead.`);
    }

    if (mode === 'template' && !TEMPLATE_ONLY.has(rel)) {
      const isVocabLine = /Status|legend|Mark|Vocabulary/i.test(line);
      if (!isVocabLine && /✅\s*\[[A-Z0-9_]+\]|\[[A-Z0-9_]+\]\s*✅(?!\s*\/)/.test(line)) {
        findings.push(`${rel}:${lineNo} [PRESET_CHECKMARK] Do not attach ✅ directly to placeholder capability.`);
      }
    }

    if (mode === 'project') {
      if (/\b(CUSTOMIZING\.md|tests\/template-cases\.md)\b/.test(stripped)) {
        findings.push(`${rel}:${lineNo} [TEMPLATE_LINK] Project copy should not require template-only files.`);
      }
      if (!PROJECT_TEMPLATE_SKIP.has(rel)) {
        const noLinks = stripped.replace(/!?\[[^\]]*\]\([^)]+\)/g, '');
        const tokens = noLinks.match(/\[[A-Z][A-Z0-9_]{2,}\]/g);
        if (tokens) {
          findings.push(`${rel}:${lineNo} [UNFILLED_TOKEN] Unresolved placeholder(s): ${tokens.join(', ')}`);
        }
      }
    }
  }

  if (inFence) {
    findings.push(`${rel}:${fenceStart} [UNCLOSED_FENCE] Code fence opened here is never closed.`);
  }

  if (mode === 'project' && !rel.startsWith('docs/') && !rel.startsWith('.github/') && !ROOT_MD_ALLOWLIST.has(rel) && !rel.endsWith('/AGENTS.md')) {
    findings.push(`${rel}:1 [STRAY_MARKDOWN] Unindexed markdown outside docs/ or standard root files; delete, move to docs/, or record an ADR.`);
  }
}

const adrDir = path.join(root, 'docs', 'adr');
const adrReadmePath = path.join(adrDir, 'README.md');
const adrReadme = fs.existsSync(adrReadmePath) ? fs.readFileSync(adrReadmePath, 'utf8') : '';
const adrIds = new Set();
const adrMeta = [];

if (fs.existsSync(adrDir)) {
  const adrFiles = fs.readdirSync(adrDir).filter((name) => /^ADR-\d{4}-.*\.md$/i.test(name) && name !== 'ADR-0000-template.md');
  for (const name of adrFiles) {
    const full = path.join(adrDir, name);
    const rel = path.relative(root, full).replace(/\\/g, '/');
    const content = fs.readFileSync(full, 'utf8');
    const fm = parseFrontmatter(content);
    if (!fm) {
      findings.push(`${rel}:1 [ADR_FRONTMATTER] Missing YAML frontmatter (id, status, date, scope, supersedes).`);
      continue;
    }
    const missing = ['id', 'status', 'date', 'scope'].filter((k) => !fm[k]);
    if (missing.length > 0) {
      findings.push(`${rel}:1 [ADR_FRONTMATTER] Missing required field(s): ${missing.join(', ')}.`);
    }
    if (fm.status && !ADR_STATUSES.has(fm.status.toLowerCase())) {
      findings.push(`${rel}:1 [ADR_FRONTMATTER] Invalid status "${fm.status}". Use: ${[...ADR_STATUSES].join(', ')}.`);
    }
    if (fm.id) adrIds.add(fm.id);
    if (adrReadme && !adrReadme.includes(name) && (!fm.id || !adrReadme.includes(fm.id))) {
      findings.push(`${rel}:1 [ADR_UNINDEXED] Not listed in docs/adr/README.md Scoped Index.`);
    }
    adrMeta.push({ rel, fm });
  }
  for (const { rel, fm } of adrMeta) {
    if (fm.supersedes && fm.supersedes !== 'null' && !adrIds.has(fm.supersedes)) {
      findings.push(`${rel}:1 [ADR_SUPERSEDES_MISSING] Supersedes target "${fm.supersedes}" not found in docs/adr/.`);
    }
  }
}

const driftNotes = [];
if (checkDrift) {
  for (const { rel, fm } of adrMeta) {
    for (const s of parseScopeList(fm.scope)) {
      const note = checkAncestryDrift(rel, s);
      if (note) driftNotes.push(note);
    }
  }
}

if (findings.length > 0) {
  for (const f of findings) console.error(f);
  console.error(`\nFailed (${mode} mode): ${findings.length} finding(s) across ${mdFiles.length} file(s).`);
  process.exit(1);
}

console.log(`OK (${mode} mode): ${mdFiles.length} markdown file(s) checked, 0 findings.`);
if (checkDrift) {
  if (driftNotes.length === 0) console.log('Drift check: no stale scoped ADRs detected.');
  else {
    console.log(`Drift check (${driftNotes.length} note(s)):`);
    for (const n of driftNotes) console.log(`  - ${n}`);
  }
}
