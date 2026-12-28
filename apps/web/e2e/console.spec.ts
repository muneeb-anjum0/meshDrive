import {
  test,
  expect,
  chromium,
  type Browser,
  type Page,
} from "@playwright/test";
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  appendFileSync,
  existsSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createHash, X509Certificate } from "node:crypto";
import { execFileSync } from "node:child_process";
let temp: string, lab: string, url: string, browser: Browser;
const compose = (...args: string[]) =>
  execFileSync("docker", ["compose", ...args], {
    cwd: lab,
    timeout: 60000,
    stdio: "pipe",
  });
test.describe.configure({ mode: "serial", timeout: 180000 });
test.beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), "meshdrive-web-"));
  lab = join(temp, "lab");
  execFileSync(
    "python3",
    ["deploy/demo.py", "--cluster", lab, "--web", "apps/web/dist"],
    { cwd: "../..", timeout: 150000, stdio: "pipe" },
  );
  const port = readFileSync(join(lab, ".env"), "utf8").match(
    /^PORT=(\d+)$/m,
  )?.[1];
  if (!port) throw Error("Missing lab port");
  url = "https://127.0.0.1:" + port + "/console/";
  // Trust only this disposable leaf key in the isolated Chromium process.
  const key = new X509Certificate(
    readFileSync(join(lab, "c/server.pem")),
  ).publicKey.export({ format: "der", type: "spki" });
  const pin = createHash("sha256").update(key).digest("base64");
  browser = await chromium.launch({
    executablePath: process.env.CHROMIUM_PATH,
    args: ["--ignore-certificate-errors-spki-list=" + pin],
  });
  console.log("Chromium engine", browser.version());
});
test.afterAll(async () => {
  await browser?.close();
  if (lab && existsSync(join(lab, ".env"))) compose("down", "--rmi", "local");
  if (temp) rmSync(temp, { recursive: true, force: true });
});
async function openConsole() {
  const page = await browser.newPage();
  page.setDefaultTimeout(15000);
  page.on("requestfailed", (request) => {
    console.log(request.resourceType(), request.failure()?.errorText);
  });
  await page.goto(url);
  await expect(page.getByLabel("Administrator token")).toBeVisible();
  await expect(page.locator(".login")).toHaveCSS("display", "grid");
  return page;
}
async function login(page: Page) {
  await page
    .getByLabel("Administrator token")
    .fill(readFileSync(join(lab, "c/state/admin.token"), "utf8").trim());
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText("Coordinator connected")).toBeVisible();
}
test("production shell, real summary, navigation, mobile and logout", async () => {
  const page = await openConsole();
  await expect(page).toHaveURL(url + "login");
  await expect(page.getByLabel("Administrator token")).toBeFocused();
  await page.getByLabel("Administrator token").fill("0".repeat(64));
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toContainText("Invalid");
  await login(page);
  await expect(
    page
      .locator("article")
      .filter({ hasText: "Registered nodes" })
      .locator("strong"),
  ).toHaveText("3");
  await expect(page.getByText("RF 2")).toBeVisible();
  await page.getByRole("link", { name: "Files" }).click();
  await page.reload();
  await expect(page.getByText(/Planned for/)).toBeVisible();
  await page.setViewportSize({ width: 768, height: 900 });
  await expect(page.getByLabel("Navigation")).toBeVisible();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.getByLabel("Navigation").click();
  await page.getByRole("link", { name: "Overview", exact: true }).click();
  await expect(page.getByText("Coordinator connected")).toBeVisible();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByText("Cancel")).toBeFocused();
  await page.getByRole("dialog").getByText("Sign out").click();
  await expect(page).toHaveURL(url + "login");
  await page.reload();
  await expect(page.getByLabel("Administrator token")).toBeVisible();
  await page.close();
});
test("browser session isolation and real binary round trip", async () => {
  const page = await openConsole();
  await login(page);
  const cookie = (await page.context().cookies()).find(
    (c) => c.name === "__Host-meshdrive",
  );
  expect(
    cookie?.httpOnly && cookie.secure && cookie.sameSite === "Strict",
  ).toBe(true);
  const result = await page.evaluate(async () => {
    const headers = { "X-MeshDrive-Browser": "1" };
    const legacy = await fetch("/api/v1/cluster");
    const refused = await fetch("/browser/session", { method: "DELETE" });
    const size = await fetch("/browser/session", {
      method: "POST",
      headers,
      body: "unexpected",
    });
    const method = await fetch("/browser/session", {
      method: "PATCH",
      headers,
    });
    if (size.status !== 413 || method.status !== 405)
      throw new Error("Session request contract mismatch");
    const data = new File(["meshdrive"], "café");
    const upload = await fetch("/browser/files", {
      method: "POST",
      headers: {
        ...headers,
        "X-File-Name-Hex": "636166c3a9",
        "X-Expected-Size": String(data.size),
      },
      body: data,
    });
    const file = await upload.json();
    const download = await fetch(
      "/browser/files/" + file.file_id + "/download",
      { headers },
    );
    return [
      legacy.status,
      refused.status,
      upload.status,
      file.name,
      file.state,
      download.status,
      download.headers.get("x-meshdrive-file-digest") ===
        file.file_plaintext_digest,
      await download.text(),
    ];
  });
  expect(result).toEqual([
    401,
    403,
    201,
    "café",
    "COMMITTED",
    200,
    true,
    "meshdrive",
  ]);
  await page.close();
});
test("interruption, retry, restart invalidation and idle expiry", async () => {
  const page = await openConsole();
  await login(page);
  compose("stop", "coordinator");
  await page.getByText("Refresh").click();
  await expect(page.getByRole("alert")).toContainText(
    /interrupted|unavailable|timed out/,
    { timeout: 15000 },
  );
  appendFileSync(join(lab, "c/config.toml"), "\nidle_seconds=4\n");
  compose("start", "coordinator");
  await expect
    .poll(
      async () =>
        page.evaluate(async () => {
          try {
            return (await fetch("/ready")).status;
          } catch {
            return 0;
          }
        }),
      { timeout: 30000 },
    )
    .toBe(200);
  await page.getByText("Retry").click();
  await expect(page.getByLabel("Administrator token")).toBeVisible();
  await login(page);
  await expect(page.getByLabel("Administrator token")).toBeVisible({
    timeout: 10000,
  });
  await expect(page.getByText(/Session expired/)).toBeVisible();
  await page.close();
});
