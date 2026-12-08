// Synthetic real Electron/catalog/broker. Timer durations are the behavior under test.
import { openThreadMenu } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { readFile } from "node:fs/promises";
import { _electron } from "playwright-core";
import { newFixture, deniedQuestion } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
let app, page;
const errors = [];
const by = (id) => page.getByTestId(id);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function seed(text) {
  const count = await page.evaluate(
    () =>
      window.qaFrames.filter((f) => f.frame.event?.type === "turn_result")
        .length,
  );
  await by("composer-input").fill(text);
  await by("send").click();
  await page.waitForFunction(
    (count) =>
      window.qaFrames.filter((f) => f.frame.event?.type === "turn_result")
        .length > count,
    count,
  );
  return page.evaluate(
    () =>
      window.qaFrames.findLast((f) => f.frame.event?.type === "turn_started")
        .frame.event.thread,
  );
}
async function archive() {
  const previousId = (await by("catalog-notice").count())
    ? await by("catalog-notice").getAttribute("data-notice-id")
    : null;
  await openThreadMenu(page);
  await page.getByRole("menuitem", { name: "归档会话", exact: true }).click();
  await by("catalog-notice").waitFor();
  if (previousId)
    await page.waitForFunction(
      (id) =>
        document
          .querySelector('[data-testid="catalog-notice"]')
          ?.getAttribute("data-notice-id") !== id,
      previousId,
    );
}
try {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await by("project-open").waitFor();
  await app.evaluate(({ dialog, BrowserWindow }, repo) => {
    const w = BrowserWindow.getAllWindows()[0];
    w.hide();
    w.setContentSize(1180, 800);
    dialog.showOpenDialog = async () => ({
      filePaths: [repo],
      canceled: false,
    });
  }, f.repo);
  await page.evaluate(() => {
    window.qaFrames = [];
    window.clew.onFrame((f) => window.qaFrames.push(f));
  });
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await by("new-thread").first().click();
  const a = await seed("TOAST A");
  await archive();
  const firstAt = Date.now();
  await by("catalog-notice").waitFor({ state: "hidden", timeout: 6500 });
  assert(
    Date.now() - firstAt >= 4300,
    "notification should not disappear immediately",
  );
  console.log("PASS ordinary success closes after approximately 5 seconds");
  await by("new-thread").first().click();
  const b = await seed("TOAST B");
  await by("new-thread").first().click();
  await seed("TOAST C");
  await archive();
  const originalId = await by("catalog-notice").getAttribute("data-notice-id");
  await sleep(3100); // Deliberately cross the first notification's deadline after replacing it.
  await by("thread-" + b).click();
  await archive();
  const replacementAt = Date.now();
  assert.notEqual(
    await by("catalog-notice").getAttribute("data-notice-id"),
    originalId,
  );
  await sleep(2300);
  assert(
    await by("catalog-notice").isVisible(),
    "old timeout must not close identical replacement",
  );
  await by("catalog-notice").waitFor({ state: "hidden", timeout: 4000 });
  assert(Date.now() - replacementAt >= 4300);
  console.log(
    "PASS identical success gets new identity and its own five-second lifetime",
  );
  await by("new-thread").first().click();
  await seed("TOAST D");
  await archive();
  await by("catalog-notice")
    .getByRole("button", { name: "关闭操作提示", exact: true })
    .click();
  await by("catalog-notice").waitFor({ state: "hidden" });
  await by("new-thread").first().click();
  const before = await readFile(path.join(f.repo, "denied.txt"), "utf8");
  await by("composer-input").fill(deniedQuestion);
  await by("send").click();
  await by("approve-deny").waitFor();
  await sleep(5500);
  assert(await by("approve-deny").isVisible());
  assert.equal(await readFile(path.join(f.repo, "denied.txt"), "utf8"), before);
  await by("approve-deny").click();
  await by("approve-deny").waitFor({ state: "hidden" });
  console.log(
    "PASS manual close remains; real pending approval is not a transient toast and never auto-decides",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
} finally {
  if (app) await app.close();
  await f.clean();
}
