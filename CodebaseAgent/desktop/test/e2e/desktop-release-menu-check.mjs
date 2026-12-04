// A real Desktop writer backed by the isolated Rust sidecar and loopback model.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture, receipt } from "./fixture.mjs";

const desktop =
  process.env.CBA_QA_DESKTOP ??
  fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const artifacts = process.env.CBA_QA_ARTIFACTS;
if (artifacts) await mkdir(artifacts, { recursive: true });

const first = "QA unrelated saved conversation";
const second = "QA current writer for menu";
const held = "QA intentionally keep this turn running";
const finished = "QA released the isolated model gate";
let finishTurn;
const gate = new Promise((resolve) => {
  finishTurn = resolve;
});
const f = await newFixture({
  async scriptTurn({ user, emit }) {
    if (user !== held) return false;
    emit({ content: "QA running before release." });
    await gate;
    emit({ content: finished }, "stop");
    return true;
  },
});
let app;
try {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [desktop, `--user-data-dir=${f.userData}`],
    cwd: f.repo,
    env: f.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  const by = (id) => page.getByTestId(id);
  const header = page.locator(".thread-head");
  const row = (text) => page.locator(".thread-row").filter({ hasText: text });
  const rowMenu = (text) => row(text).locator("..").locator(".nav-thread-more");
  const oldHeaderMenu = () =>
    header.getByRole("button", { name: "整理当前会话" });
  const popup = () => page.getByRole("menu", { name: "会话操作" });
  const release = () =>
    popup().getByRole("menuitem", { name: "释放会话", exact: true });
  const send = async (text) => {
    await by("composer-input").fill(text);
    await by("send").click();
  };
  const seed = async (text) => {
    await send(text);
    await page.getByText(receipt, { exact: true }).last().waitFor();
    await by("stop").waitFor({ state: "detached" });
    await row(text).waitFor();
  };
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { profile, repo }) => {
      if (app.getPath("userData") !== profile)
        throw Error("fixture profile only");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1200, 800);
      win.showInactive();
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [repo],
      });
    },
    { profile: f.userData, repo: f.repo },
  );

  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await seed(first);
  await by("new-thread").first().click();
  await seed(second);
  const savedId = await row(second).getAttribute("data-testid");
  assert(savedId?.startsWith("thread-"));
  const tui = async (locked) => {
    const { stdout } = await promisify(execFile)(
      "python3",
      [
        fileURLToPath(new URL("./cli-handoff.py", import.meta.url)),
        path.join(desktop, "resources", "bin", "codebase-agent"),
        savedId.slice("thread-".length),
        f.repo,
        ...(locked ? ["--locked"] : []),
      ],
      { cwd: f.repo, env: f.env, timeout: 26000 },
    );
    assert.deepEqual(JSON.parse(stdout), {
      realTui: true,
      writerRejected: locked,
      answered: !locked,
    });
  };
  assert.equal(
    await oldHeaderMenu().count(),
    0,
    "there is no second menu in the header",
  );
  assert.equal(
    await header.getByRole("button", { name: "释放会话" }).count(),
    0,
  );
  await row(first).click({ button: "right" });
  await popup().waitFor();
  assert.equal(
    await release().count(),
    0,
    "other writer cannot be released from this selection",
  );
  await page.keyboard.press("Escape");

  await send(held);
  await by("stop").waitFor();
  await row(second).click({ button: "right" });
  await popup().waitFor();
  assert.equal(await release().getAttribute("aria-disabled"), "true");
  // Menu owns disabled item focus and Enter; do not use an automation click
  // that refuses disabled controls before exercising the actual app handler.
  await page.keyboard.press("End");
  assert(await release().evaluate((el) => el === document.activeElement));
  await page.keyboard.press("Enter");
  await popup().waitFor();
  await by("stop").waitFor();
  assert.equal(await row(second).getAttribute("aria-current"), "page");
  assert(await popup().getByRole("menuitem", { name: "重命名" }).isEnabled());
  await page.keyboard.press("Tab");
  await popup().waitFor({ state: "detached" });
  assert(await row(second).evaluate((el) => el === document.activeElement));
  finishTurn();
  await page.getByText(finished).waitFor();
  await by("stop").waitFor({ state: "detached" });

  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(692, 800),
  );
  const toggle = page.getByRole("button", { name: "切换侧栏", exact: true });
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  await page.locator('[data-nav-drawer="true"]').waitFor();
  await rowMenu(second).focus();
  await page.keyboard.press("Enter");
  await popup().waitFor();
  assert(await release().isEnabled());
  if (process.platform === "darwin") await tui(true);
  if (artifacts)
    await page.screenshot({ path: path.join(artifacts, "release-narrow.png") });
  await page.keyboard.press("Escape");
  assert(await rowMenu(second).evaluate((el) => el === document.activeElement));
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  assert(await release().evaluate((el) => el === document.activeElement));
  await page.keyboard.press("Enter");
  await popup().waitFor({ state: "detached" });
  await page
    .locator(".conversation[data-session-release]")
    .waitFor({ state: "detached" });
  await row(second).waitFor();
  assert.equal(await row(second).getAttribute("data-testid"), savedId);
  assert.equal(await row(second).getAttribute("aria-current"), "page");
  await rowMenu(second).evaluate(async (el) => {
    for (let frame = 0; frame < 24 && el !== document.activeElement; frame++)
      await new Promise(requestAnimationFrame);
    if (el !== document.activeElement)
      throw Error("Release did not restore focus to the original row menu");
  });
  if (process.platform === "darwin") await tui(false);

  // Archived threads stay out of the active tree; the old in-place restore
  // remains available next to their actual read-only state, not in a menu.
  await rowMenu(second).click();
  await popup()
    .getByRole("menuitem", { name: "归档会话", exact: true })
    .click();
  await row(second).waitFor({ state: "detached" });
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  await by("settings").click();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await by("settings-archive-open").click();
  const archived = by("archived-readonly");
  await archived.waitFor();
  assert.equal(await oldHeaderMenu().count(), 0);
  assert.equal(await row(second).count(), 0);
  await archived.getByRole("button", { name: "恢复会话", exact: true }).click();
  await archived.waitFor({ state: "hidden" });
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  await by(savedId).waitFor();
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS unique left-row menu, true busy writer protection, wide/right-click and narrow keyboard flow, exact persistent row",
  );
} finally {
  finishTurn();
  await app?.close();
  await f.clean();
}
