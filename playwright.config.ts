import { defineConfig } from "@playwright/test";

const slowMo = Number(process.env.PW_SLOW_MO ?? 0);

export default defineConfig({
  testDir: "./e2e",
  timeout: slowMo > 0 ? Math.max(120_000, 60_000 + slowMo * 300) : 60_000,
  expect: {
    timeout: slowMo > 0 ? 25_000 : 15_000,
  },
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"], ["html", { open: "never", outputFolder: "playwright-report" }]],
  outputDir: "test-results/e2e",
});
