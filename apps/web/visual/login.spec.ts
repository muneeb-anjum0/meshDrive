import { test, expect } from "@playwright/test";
import { join } from "node:path";
test.use({
  reducedMotion: "reduce",
  locale: "en-US",
  timezoneId: "UTC",
  deviceScaleFactor: 1,
});
for (const [width, height] of [
  [1600, 960],
  [1280, 800],
  [768, 920],
  [360, 740],
] as const) {
  test("sign in at " + width, async ({ page }) => {
    await page.setViewportSize({ width, height });
    // Local build only. No cluster, clocks, real credentials or network.
    await page.route("**/*", (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/browser/session")
        return route.fulfill({ status: 401, json: {} });
      if (/^\/console\/assets\/[\w.-]+\.(css|js)$/.test(path))
        return route.fulfill({
          path: join("dist", "assets", path.split("/").at(-1)!),
        });
      if (path === "/console/")
        return route.fulfill({ path: "dist/index.html" });
      return route.abort();
    });
    await page.goto("https://console.test/console/");
    await expect(page.getByLabel("Administrator token")).toBeFocused();
    await expect(page).toHaveScreenshot("login-" + width + ".png", {
      animations: "disabled",
      fullPage: true,
    });
  });
}
