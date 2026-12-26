import { spawn, ChildProcess } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { chromium, Browser, Page } from "@playwright/test";

export const QA_APP_ID = "com.iligpit.qa";
export const QA_ROOT = path.join(os.tmpdir(), "iligpit-qa-e2e");
export const QA_WATCHED = path.join(QA_ROOT, "watched");
export const QA_WATCHED_2 = path.join(QA_ROOT, "watched-extra");
export const QA_LIBRARY = path.join(QA_ROOT, "library");
export const QA_WEBVIEW_DATA = path.join(QA_ROOT, "webview2");
export const QA_SCREENSHOTS = path.join(os.tmpdir(), "iligpit-qa-screenshots");

export function qaAppDataDir(): string {
  const appData = process.env.APPDATA ?? path.join(os.homedir(), "AppData", "Roaming");
  return path.join(appData, QA_APP_ID);
}

export function qaBinaryPath(): string {
  return (
    process.env.ILIGPIT_QA_BIN ??
    path.resolve("src-tauri", "target", "verify", "debug", "i-ligpit.exe")
  );
}

export function makeMinimalPdf(text: string): Buffer {
  const escaped = text.replace(/\\/g, "\\\\").replace(/\(/g, "\\(").replace(/\)/g, "\\)");
  const stream = `BT /F1 12 Tf 72 720 Td (${escaped}) Tj ET`;
  const objects = [
    "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n",
    "2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n",
    "3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >> endobj\n",
    `4 0 obj << /Length ${Buffer.byteLength(stream, "ascii")} >> stream\n${stream}\nendstream endobj\n`,
    "5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\n",
  ];
  let out = "%PDF-1.4\n";
  const offsets: number[] = [0];
  for (const obj of objects) {
    offsets.push(Buffer.byteLength(out, "ascii"));
    out += obj;
  }
  const xrefOffset = Buffer.byteLength(out, "ascii");
  out += `xref\n0 ${objects.length + 1}\n`;
  out += "0000000000 65535 f \n";
  for (let i = 1; i < offsets.length; i++) {
    out += `${String(offsets[i]).padStart(10, "0")} 00000 n \n`;
  }
  out += `trailer << /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xrefOffset}\n%%EOF\n`;
  return Buffer.from(out, "ascii");
}

export function starterRules() {
  return [
    {
      id: "preset-school",
      name: "School",
      folder: "School",
      keywords: [
        "lecture",
        "syllabus",
        "assignment",
        "homework",
        "exam",
        "midterm",
        "finals",
        "quiz",
        "reviewer",
        "handout",
        "module",
        "slides",
        "worksheet",
        "lab",
      ],
      extensions: [],
      enabled: true,
    },
    {
      id: "preset-screenshots",
      name: "Screenshots",
      folder: "Screenshots",
      keywords: ["screenshot", "screen shot", "snip", "screen capture"],
      extensions: [],
      enabled: true,
    },
  ];
}

export function makeTinyPng(): Buffer {
  return Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64",
  );
}

export function resetQaEnvironment(overrides: Record<string, unknown> = {}) {
  fs.rmSync(QA_ROOT, { recursive: true, force: true });
  fs.rmSync(qaAppDataDir(), { recursive: true, force: true });

  fs.mkdirSync(QA_WATCHED, { recursive: true });
  fs.mkdirSync(QA_WATCHED_2, { recursive: true });
  fs.mkdirSync(QA_LIBRARY, { recursive: true });
  fs.mkdirSync(QA_WEBVIEW_DATA, { recursive: true });
  fs.mkdirSync(QA_SCREENSHOTS, { recursive: true });
  fs.mkdirSync(qaAppDataDir(), { recursive: true });

  const config = {
    watched_dirs: [QA_WATCHED],
    destination_root: QA_LIBRARY,
    dry_run: true,
    paused: false,
    rules: starterRules(),
    mascot: {
      schema_version: 1,
      enabled: false,
      mode: "stand",
      peek_edge: "none",
      position: null,
      auto_hide_fullscreen: true,
      sound_enabled: false,
      reduced_motion: false,
    },
    first_run_completed: false,
    tutorial_completed: false,
    shortcut_enabled: false,
    ...overrides,
  };
  fs.writeFileSync(path.join(qaAppDataDir(), "config.json"), JSON.stringify(config, null, 2));
}

async function getFreePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      if (!addr || typeof addr === "string") {
        server.close(() => reject(new Error("Could not pick free port")));
        return;
      }
      const port = addr.port;
      server.close(() => resolve(port));
    });
    server.on("error", reject);
  });
}

async function waitForCdp(port: number, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) return;
    } catch {
      // still booting
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`Timed out waiting for WebView2 CDP on port ${port}`);
}

export interface QaSession {
  proc: ChildProcess;
  browser: Browser;
  mainPage: Page;
  popoverPage: () => Promise<Page | null>;
  consoleErrors: string[];
  pageErrors: string[];
  close: () => Promise<void>;
}

export async function launchQaApp(): Promise<QaSession> {
  const bin = qaBinaryPath();
  if (!fs.existsSync(bin)) {
    throw new Error(`QA binary missing at ${bin}. Build it with --config e2e/tauri.qa.json first.`);
  }
  const port = await getFreePort();
  const extraArgs = [
    `--remote-debugging-port=${port}`,
    "--disable-gpu-sandbox",
  ].join(" ");

  const proc = spawn(bin, [], {
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: QA_WEBVIEW_DATA,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: extraArgs,
    },
    stdio: "ignore",
  });

  await waitForCdp(port);
  const slowMo = Number(process.env.PW_SLOW_MO ?? 0);
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { slowMo });

  const consoleErrors: string[] = [];
  const pageErrors: string[] = [];

  let mainPage: Page | null = null;
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline && !mainPage) {
    for (const ctx of browser.contexts()) {
      for (const p of ctx.pages()) {
        const url = p.url();
        if (
          url.includes("localhost") &&
          !url.includes("popover.html") &&
          !url.includes("mascot.html")
        ) {
          mainPage = p;
          break;
        }
      }
      if (mainPage) break;
    }
    if (!mainPage) await new Promise((r) => setTimeout(r, 200));
  }
  if (!mainPage) {
    await browser.close().catch(() => {});
    killTree(proc.pid);
    throw new Error("Could not find main WebView2 page in CDP targets");
  }

  mainPage.on("console", (msg) => {
    if (msg.type() === "error") consoleErrors.push(msg.text());
  });
  mainPage.on("pageerror", (err) => {
    pageErrors.push(err.message);
  });
  await mainPage.waitForLoadState("domcontentloaded");
  await mainPage.locator(".app-shell").waitFor({ state: "visible", timeout: 20_000 });

  return {
    proc,
    browser,
    mainPage,
    popoverPage: async () => {
      for (const ctx of browser.contexts()) {
        for (const p of ctx.pages()) {
          if (p.url().includes("popover.html")) return p;
        }
      }
      return null;
    },
    consoleErrors,
    pageErrors,
    close: async () => {
      await browser.close().catch(() => {});
      killTree(proc.pid);
      await new Promise((r) => setTimeout(r, 400));
    },
  };
}

function killTree(pid: number | undefined) {
  if (!pid) return;
  try {
    spawn("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
  } catch {
    // already exited
  }
}

export async function waitForConfig(
  predicate: (cfg: Record<string, unknown>) => boolean,
  timeoutMs = 10_000,
): Promise<Record<string, unknown>> {
  const cfgPath = path.join(qaAppDataDir(), "config.json");
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const parsed = JSON.parse(fs.readFileSync(cfgPath, "utf8")) as Record<string, unknown>;
      if (predicate(parsed)) return parsed;
    } catch {
      // retry
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for config.json condition at ${cfgPath}`);
}

export function holdExclusiveLock(filePath: string): ChildProcess {
  const escaped = filePath.replace(/'/g, "''");
  const ps = [
    `$fs = [System.IO.File]::Open('${escaped}', 'Open', 'ReadWrite', 'None')`,
    "Write-Output 'LOCKED'",
    "Start-Sleep -Seconds 30",
    "$fs.Close()",
  ].join("; ");
  return spawn("powershell.exe", ["-NoProfile", "-Command", ps], {
    stdio: ["ignore", "pipe", "pipe"],
  });
}

export async function waitForLockReady(proc: ChildProcess, timeoutMs = 5_000): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("Lock helper timed out")), timeoutMs);
    proc.stdout?.on("data", (chunk: Buffer) => {
      if (chunk.toString().includes("LOCKED")) {
        clearTimeout(timer);
        resolve();
      }
    });
    proc.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`Lock helper exited early (${code})`));
    });
  });
}

export async function shot(page: Page, name: string): Promise<string> {
  const filePath = path.join(QA_SCREENSHOTS, `${name}.png`);
  await page.screenshot({ path: filePath, fullPage: false });
  return filePath;
}
