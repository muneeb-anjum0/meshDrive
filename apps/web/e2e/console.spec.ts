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
    [
      "deploy/demo.py",
      "--cluster",
      lab,
      "--web",
      "apps/web/dist",
      "--empty-web",
    ],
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
  let changed = false;
  page.on("requestfailed", (request) => {
    if (request.failure()?.errorText === "net::ERR_NETWORK_CHANGED")
      changed = true;
    console.log(request.resourceType(), request.failure()?.errorText);
  });
  await page.goto(url);
  // Docker bridge changes can interrupt the initial static GETs.
  if (changed) await page.reload();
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
async function shot(page: Page, name: string) {
  await expect
    .poll(() =>
      page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    )
    .toBe(true);
  if (process.env.MESHDRIVE_SCREENSHOTS)
    await page.screenshot({
      animations: "disabled",
      fullPage: true,
      path: join(process.env.MESHDRIVE_SCREENSHOTS, name + ".png"),
    });
}
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true });
const nav = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("link", { name, exact: true }).click();
test("start empty and approve three real devices", async () => {
  const page = await openConsole();
  await shot(page, "login");
  await login(page);
  await expect(page.getByText("No storage nodes registered.")).toBeVisible();
  await shot(page, "first-run");
  await page.getByRole("link", { name: "Add storage node" }).click();
  await expect(
    page.getByRole("dialog").getByText("Install MeshDrive Node"),
  ).toBeVisible();
  await shot(page, "setup");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 360, height: 740 });
  await shot(page, "setup-mobile");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  for (let i = 1; i <= 3; i++) {
    const name = "node" + i;
    const id = readFileSync(join(lab, name, "config.toml"), "utf8").match(
      /expected_node_id="([a-f0-9-]+)"/,
    )?.[1];
    if (!id) throw Error("Missing test node identity");
    const data = {
      expected_node_id: id,
      display_name: name,
      endpoint_url: "https://" + name + ":9000",
      failure_domain: "same-host",
      outbound_credential_ref: "/data/state/credentials/" + id,
    };
    await button(page, "Add device").click();
    await button(page, "Enter device details").click();
    if (i === 2) {
      await page.getByLabel(/Enter manually/).check();
      await page.getByLabel("Node ID").fill(id);
      await page.getByLabel("Display name").fill(name);
      await page.getByLabel("HTTPS endpoint").fill(data.endpoint_url);
      await page.getByLabel("Failure domain").fill(data.failure_domain);
      await page
        .getByLabel("Coordinator credential reference")
        .fill(data.outbound_credential_ref);
    } else {
      const area = page.getByLabel("Public registration JSON");
      await area.fill("{}");
      await button(page, "Review device").click();
      await expect(page.getByRole("alert")).toContainText(
        "Check the public fields",
      );
      await area.fill(JSON.stringify({ ...data, quota_bytes: 1073741824 }));
    }
    await button(page, "Review device").click();
    const verify = page.getByLabel(/I verified/);
    await expect(verify).toBeVisible();
    if (i === 1) {
      await expect(page.getByRole("dialog")).toContainText(
        "1,073,741,824 bytes",
      );
      await shot(page, "approval-mobile");
      await page.setViewportSize({ width: 1280, height: 840 });
      await shot(page, "approval");
      await page.route(
        "**/browser/nodes",
        async (route) => {
          await new Promise((resolve) => setTimeout(resolve, 600));
          await route.continue();
        },
        { times: 1 },
      );
    }
    await verify.focus();
    await page.keyboard.press("Space");
    await button(page, "Approve registration").click();
    if (i === 1) await expect(button(page, "Submitting…")).toBeDisabled();
    await expect(
      page.getByText("Registered " + name, { exact: true }),
    ).toBeVisible();
    await expect(page.getByText(/Confirmed quota/)).toBeVisible();
    if (i === 3) await shot(page, "registered");
  }
  await page.close();
});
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
  await expect(page.getByRole("link", { name: /node3/ })).toBeVisible();
  const pool = page.locator(".pool");
  await expect(pool).toContainText("3 GiB");
  await expect(pool).toContainText("1.5 GiB theoretical");
  await expect(pool).toContainText("Limited domain diversity");
  await shot(page, "overview");
  await page.setViewportSize({ width: 360, height: 740 });
  await shot(page, "pool-mobile");
  await page.setViewportSize({ width: 1280, height: 800 });
  const quota = pool
    .locator("dt")
    .filter({ hasText: "Reachable quota" })
    .locator("+ dd");
  async function refreshQuota(expected: string) {
    await expect(async () => {
      await button(page, "Refresh").click();
      await expect(quota).toHaveText(expected, { timeout: 1000 });
    }).toPass({ timeout: 30000 });
  }
  compose("stop", "node3");
  try {
    await refreshQuota("2 GiB");
    await expect(page.getByRole("link", { name: /node3/ })).toContainText(
      /unreachable|offline/,
    );
    await shot(page, "offline");
  } finally {
    compose("start", "node3");
  }
  await refreshQuota("3 GiB");

  await nav(page, "Files");
  await page.reload();
  await expect(page.getByText("No files stored")).toBeVisible();
  await shot(page, "empty");
  await page.setViewportSize({ width: 768, height: 900 });
  await expect(page.getByLabel("Navigation")).toBeVisible();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.getByLabel("Navigation").click();
  await shot(page, "mobile-menu");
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
async function addFile(
  page: Page,
  name: string,
  rf = "",
  content = "MeshDrive browser data",
) {
  await button(page, "Upload files").click();
  await page.getByLabel("Select files").setInputFiles({
    name,
    mimeType: "application/octet-stream",
    buffer: Buffer.from(content),
  });
  if (rf) await page.getByLabel("Replication factor").selectOption(rf);
}
const close = async (page: Page) => {
  await button(page, "Close dialog").last().click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
};
test("explorer upload, Unicode search, integrity, save, rename, history and logical deletion", async () => {
  const page = await openConsole();
  await login(page);
  await nav(page, "Files");
  const name = "résumé-東京.txt";
  await addFile(page, name);
  await shot(page, "upload");
  await button(page, "Start upload").click();
  await expect(
    page.getByText("Committed", { exact: true }).first(),
  ).toBeVisible();
  await button(page, "Dismiss").click();
  await page.getByLabel("Search filenames").fill("東京");
  await page.keyboard.press("Enter");
  await expect(page.getByText("1–1 of 1")).toBeVisible();
  const uploadButton = button(page, "Upload files");
  await uploadButton.hover();
  await expect(uploadButton).toHaveCSS("background-color", "rgb(36, 66, 186)");
  await page.mouse.down();
  try {
    await expect(uploadButton).not.toHaveCSS("transform", "none");
  } finally {
    await page.mouse.move(1, 1);
    await page.mouse.up();
  }
  await button(page, name).hover();
  await expect(page.locator("tbody tr")).toHaveCSS(
    "background-color",
    "rgb(246, 248, 255)",
  );
  await shot(page, "files");
  await button(page, name).click();
  await button(page, "Verify file").click();
  await expect(page.getByText("Integrity result · VALID")).toBeVisible();
  await shot(page, "details");
  await close(page);
  const saved = page.waitForEvent("download");
  await button(page, "Download").click();
  const download = await saved;
  expect(download.suggestedFilename()).toBe(name);
  expect(readFileSync(await download.path(), "utf8")).toBe(
    "MeshDrive browser data",
  );
  await expect(page.getByText(/BLAKE3 verified/)).toBeVisible();
  await button(page, "Dismiss").click();
  await button(page, name).click();
  await button(page, "Rename").click();
  await page.getByLabel("New filename").fill("archive.txt");
  await button(page, "Save name").click();
  await expect(page.getByText("No matching files")).toBeVisible();
  await button(page, "Clear").click();
  await button(page, "archive.txt").click();
  await button(page, "Delete").click();
  await expect(page.getByText(/Physical chunks/)).toBeVisible();
  await button(page, "Delete logically").click();
  await expect(page.getByText(/Removed from the file listing/)).toBeVisible();
  await expect(button(page, "archive.txt")).toHaveCount(0);
  await page.goto(
    new URL("files?id=aaaa1111-1111-4111-8111-111111111111", url).href,
  );
  await expect(page.getByRole("dialog").getByRole("alert")).toContainText(
    "Resource not found",
  );
  await close(page);
  await nav(page, "Transfers");
  await expect(button(page, name)).toBeVisible();
  await shot(page, "transfers");
  await button(page, name).click();
  await expect(page.getByText("Inspect committed file")).toBeVisible();
  await close(page);
  await nav(page, "Activity");
  await expect(
    page.getByRole("heading", { name: "Recent uploads" }),
  ).toBeVisible();
  await expect(page.getByText(name)).toBeVisible();
  await shot(page, "activity");
  await nav(page, "Settings");
  await expect(
    page.getByText("Remote_cluster", { exact: false }),
  ).toBeVisible();
  await shot(page, "settings");
  await page.close();
});
test("drain, evaluate protection, inspect a job, cancel, then retire only after approval", async () => {
  const page = await openConsole();
  await login(page);
  await nav(page, "Files");
  await addFile(page, "three-copies.bin", "3", "three copies");
  await button(page, "Start upload").click();
  await button(page, "three-copies.bin").click();
  await page.getByText(/Manifest ·/).click();
  const generation = await page
    .getByText("Inspect protection")
    .getAttribute("href");
  if (!generation) throw Error("Missing manifest link");
  await close(page);
  await button(page, "Dismiss").click();
  await nav(page, "Storage nodes");
  await expect(button(page, "node1")).toBeVisible();
  await shot(page, "nodes");
  await button(page, "node1").click();
  await expect(button(page, "Start drain")).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText("Placement space");
  await expect(page.getByRole("dialog")).toContainText("same-host");
  await shot(page, "node");
  await button(page, "Start drain").click();
  await shot(page, "drain");
  await page
    .getByRole("dialog")
    .last()
    .getByRole("button", { name: "Start drain" })
    .click();
  await expect(page.getByText(/Coordinator confirmed DRAINING/)).toBeVisible();
  await expect(button(page, "Retire node")).toBeDisabled();
  await close(page);
  await page.goto(new URL(generation, url).href);
  await button(page, "Evaluate protection").click();
  await button(page, "Evaluate").click();
  await expect(page.getByText(/Evaluation returned/)).toBeVisible();
  await shot(page, "protection");
  await close(page);
  await expect(page.getByRole("link", { name: /Job #/ }).first()).toBeVisible();
  await shot(page, "repairs");
  await page.getByRole("link", { name: /Job #/ }).first().click();
  await expect(
    page.getByRole("dialog").getByText("Attempts", { exact: true }),
  ).toBeVisible();
  await shot(page, "job");
  await close(page);
  await page.getByLabel("Job state").selectOption("CANCELLED");
  await expect(page.getByText("No matching repair jobs")).toBeVisible();
  await button(page, "Show placement observations").click();
  await expect(
    page.getByRole("heading", { name: "Placement observations" }),
  ).toBeVisible();
  await expect(page.locator(".loading")).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await nav(page, "Storage nodes");
  await button(page, "node1").click();
  await button(page, "Cancel drain").click();
  await page
    .getByRole("dialog")
    .last()
    .getByRole("button", { name: "Cancel drain" })
    .click();
  await expect(page.getByText(/Coordinator confirmed ACTIVE/)).toBeVisible();
  await close(page);
  await nav(page, "Files");
  for (const name of ["three-copies.bin", "café"]) {
    await button(page, name).click();
    await button(page, "Delete").click();
    await button(page, "Delete logically").click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
  await nav(page, "Storage nodes");
  await button(page, "node1").click();
  await button(page, "Start drain").click();
  await page
    .getByRole("dialog")
    .last()
    .getByRole("button", { name: "Start drain" })
    .click();
  await button(page, "Retire node").click();
  await shot(page, "retire");
  await page
    .getByRole("dialog")
    .last()
    .getByRole("button", { name: "Retire node" })
    .click();
  await expect(page.getByText(/Coordinator confirmed RETIRED/)).toBeVisible();
  await page.close();
});
test("lost upload response stays uncertain and can be reconciled against real records", async () => {
  const page = await openConsole();
  await login(page);
  await nav(page, "Files");
  let dispatched = 0;
  const devtools = await page.context().newCDPSession(page);
  await devtools.send("Fetch.enable", {
    patterns: [{ urlPattern: "*/browser/files", requestStage: "Response" }],
  });
  let status = 0;
  devtools.on("Fetch.requestPaused", async (event) => {
    dispatched++;
    status = event.responseStatusCode ?? 0;
    await devtools.send("Fetch.failRequest", {
      requestId: event.requestId,
      errorReason: "Failed",
    });
  });
  await addFile(page, "lost-response.txt");
  await button(page, "Start upload").click();
  await expect(page.getByText(/Outcome uncertain/)).toBeVisible();
  await nav(page, "Transfers");
  await expect(button(page, "lost-response.txt")).toBeVisible();
  expect(dispatched).toBe(1);
  expect(status).toBe(201);
  await page.close();
});
test("keyboard, white theme, loading and reduced motion on four viewports", async () => {
  const page = await openConsole();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await login(page);
  await page.route(
    "**/browser/files?*",
    async (route) => {
      await shot(page, "loading");
      await route.continue();
    },
    { times: 1 },
  );
  await nav(page, "Files");
  await expect(button(page, "lost-response.txt")).toBeVisible();
  await button(page, "Upload files").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(button(page, "Upload files")).toBeFocused();
  for (const [width, height] of [
    [1600, 960],
    [1280, 800],
    [768, 920],
    [360, 740],
  ] as const) {
    await page.setViewportSize({ width, height });
    await expect(page.locator("html")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    await expect(page.locator(".title")).toHaveCSS("animation-name", "none");
    await shot(page, "files-" + width);
  }
  await page.close();
});
test("drop and clear files, then cancel a pending download without a save", async () => {
  const page = await openConsole();
  await login(page);
  await nav(page, "Files");
  await button(page, "Upload files").click();
  const transfer = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File(["demo"], "dropped.txt"));
    return data;
  });
  await page.locator(".drop").dispatchEvent("drop", { dataTransfer: transfer });
  await expect(page.getByText("dropped.txt")).toBeVisible();
  await button(page, "Clear queue").click();
  await expect(button(page, "Start upload")).toBeDisabled();
  await close(page);
  let saves = 0;
  page.on("download", () => saves++);
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/download", async (route) => {
    await held;
    await route.abort();
  });
  const started = page.waitForRequest("**/download");
  await button(page, "Download").click();
  await started;
  try {
    await button(page, "Cancel").click();
    await expect(page.getByText("Cancelled locally")).toBeVisible();
    expect(saves).toBe(0);
  } finally {
    release();
  }
  await page.close();
});
test("serial queue, page order and paging against coordinator records", async () => {
  const page = await openConsole();
  await login(page);
  await nav(page, "Files");
  await button(page, "Upload files").click();
  await page.getByLabel("Select files").setInputFiles(
    Array.from({ length: 11 }, (_, i) => ({
      name: "batch-" + i,
      mimeType: "application/octet-stream",
      buffer: Buffer.from("batch" + i),
    })),
  );
  await button(page, "Start upload").click();
  await expect(button(page, "Dismiss")).toHaveCount(11, { timeout: 30000 });
  await page.getByLabel("Search filenames").fill("batch-");
  await page.keyboard.press("Enter");
  await expect(page.getByText("1–10 of 11")).toBeVisible();
  await page.getByLabel("Sort page").selectOption("name");
  const names = await page
    .locator("tbody tr td:first-child button")
    .allTextContents();
  expect(names).toHaveLength(10);
  expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b)));
  await button(page, "Next").click();
  await expect(page.getByText("11–11 of 11")).toBeVisible();
  await button(page, "Previous").click();
  await expect(page.getByText("1–10 of 11")).toBeVisible();
  await page.close();
});
test("interruption, retry, restart invalidation and idle expiry", async () => {
  const page = await openConsole();
  await login(page);
  compose("stop", "coordinator");
  await button(page, "Refresh").click();
  await expect(page.getByRole("alert")).toContainText(
    /interrupted|unavailable|timed out/,
    { timeout: 15000 },
  );
  await shot(page, "error");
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
  await login(page);
  await nav(page, "Files");
  await addFile(page, "lease-test.txt");
  // Hold the background probe so the pending upload observes expiry first.
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => {
    resume = resolve;
  });
  await page.route("**/browser/session", async (route) => {
    await gate;
    await route.continue();
  });
  await page.route("**/browser/files", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 4500));
    await route.continue();
  });
  const rejected = page.waitForResponse(
    (r) =>
      r.url().endsWith("/browser/files") && r.request().method() === "POST",
  );
  await button(page, "Start upload").click();
  try {
    expect((await rejected).status()).toBe(401);
    await expect(page.getByLabel("Administrator token")).toBeVisible();
  } finally {
    resume();
  }
  await page.close();
});
