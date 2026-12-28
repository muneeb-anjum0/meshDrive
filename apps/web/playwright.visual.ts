import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "./visual",
  snapshotPathTemplate: "{testDir}/../visual-baselines/{platform}/{arg}{ext}",
  outputDir: "test-results/visual",
  workers: 1,
});
