// Native Electron from npm run build, staged Rust sidecar and an isolated HOME.
// From desktop: CBA_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-archives-check.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { observeConfirmations } from "./confirmation.mjs";
import { newFixture, receipt } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const scratch = process.env.CBA_QA_TMPDIR;
assert(path.isAbsolute(scratch ?? ""));
const out = path.join(scratch, "archives-evidence");
await mkdir(out, { recursive: true });
const require = createRequire(import.meta.url);
const f = await newFixture();
const faults = [];
const by = (id) => page.getByTestId(id);
const thread = (id) => by("thread-" + id);
const menu = (name) => page.getByRole("menuitem", { name, exact: true });
const notice = (text) => page.getByText(text, { exact: true });
let page, app, confirmations;

function data(op, more = {}) {
  return JSON.parse(
    execFileSync(
      path.join(desktop, "resources/bin/codebase-agent"),
      ["desktop-data"],
      {
        env: f.env,
        cwd: f.repo,
        input: JSON.stringify({ op, repo: f.repo, ...more }),
        encoding: "utf8",
        timeout: 10000,
      },
    ),
  );
}

async function start() {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [desktop, "--user-data-dir=" + f.userData],
    cwd: f.repo,
    env: f.env,
    timeout: 30000,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => faults.push(e.message));
  await app.evaluate(({ dialog, ipcMain, BrowserWindow }, repo) => {
    globalThis.qaFolder = repo;
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [globalThis.qaFolder],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1180, 800);
    const channel = "cba:threads";
    const call = ipcMain._invokeHandlers.get(channel);
    if (!call) throw Error("real threads handler missing");
    globalThis.qaReads = [];
    ipcMain.removeHandler(channel);
    ipcMain.handle(channel, async (event, ...args) => {
      const [projectId, offset, , archived] = args;
      globalThis.qaReads.push({ projectId, offset, archived });
      return call(event, ...args);
    });
  }, f.repo);
  confirmations = await observeConfirmations(app, { accept: () => false });
}

async function archives(projectId) {
  await by("settings").click();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await by("settings-archive-project").selectOption(projectId);
}

const closeArchives = () => page.keyboard.press("Escape");
const trace = () => app.evaluate(() => globalThis.qaReads);
const shot = (name) => page.screenshot({ path: path.join(out, name + ".png") });

try {
  await start();
  await by("project-open").click();
  const project = await page.evaluate(
    async () => (await window.cba.projects())[0],
  );
  assert.equal(project.path, f.repo);
  const projectId = project.id;
  const activeText = "QA archive kept peer";
  const archivedText = "QA archive moved favorite";
  for (const title of [activeText, archivedText]) {
    await by("new-thread").click();
    await by("composer-input").fill(title);
    await by("send").click();
    await page
      .getByLabel("会话记录", { exact: true })
      .getByText(receipt, { exact: true })
      .waitFor();
    await by("release-session").waitFor();
    await page.waitForFunction(
      () =>
        document.querySelector('[data-testid="release-session"]')?.disabled ===
        false,
    );
  }
  const items = data("list").threads;
  const keep = items.find((row) => row.title === activeText);
  const moved = items.find((row) => row.title === archivedText);
  assert(keep && moved);
  const nav = () => page.getByRole("navigation", { name: "项目与会话" });
  await by("composer-input").fill("QA unsent original");
  const titleMenu = page.getByRole("button", {
    name: "整理当前会话",
    exact: true,
  });
  await titleMenu.click();
  await menu("收藏会话").click();
  await thread(moved.id).getByLabel("已收藏").waitFor();

  await by("project-menu-" + projectId).click();
  assert.equal(
    await menu("查看已归档会话").count(),
    0,
    "legacy inline archive browser still present",
  );
  await page.keyboard.press("Escape");

  await titleMenu.click();
  await menu("归档会话").click();
  await notice("会话已归档，可在「设置 → 已归档会话」中恢复。").waitFor();
  assert.equal(await thread(moved.id).count(), 0);
  assert(
    (await data("list", { archived: true })).threads.some(
      (row) => row.id === moved.id,
    ),
  );
  await thread(keep.id).waitFor();
  await by("project-disclosure-" + projectId).click();
  await thread(keep.id).waitFor({ state: "hidden" });
  await by("project-disclosure-" + projectId).click();
  await thread(keep.id).waitFor();
  assert.equal(await thread(moved.id).count(), 0);
  await shot("01-active-sidebar");
  assert.equal(
    (await trace()).some((row) => row.archived),
    false,
  );
  console.log(
    "PASS favorite removed immediately without hiding another active row",
  );

  await archives(projectId);
  const archive = () =>
    by("settings-archive-list")
      .getByRole("listitem")
      .filter({ hasText: archivedText });
  await archive().waitFor();
  assert(await archive().locator("small").isVisible());
  await by("settings-archive-search").fill("no-such-archive");
  await archive().waitFor({ state: "hidden" });
  await by("settings-archive-search").fill(archivedText);
  await archive().waitFor();
  assert(
    (await trace())
      .filter((row) => row.archived)
      .every((row) => row.projectId === projectId),
  );
  await shot("02-archives-settings");
  await archive().getByTestId("settings-archive-delete").click();
  for (let k = 0; k < 120 && !confirmations.records().length; k++)
    await new Promise((resolve) => setTimeout(resolve, 25));
  const deleteMessage = confirmations.records().at(-1);
  assert.match(deleteMessage.message, /delete|删除/i);
  assert(
    (await data("list", { archived: true })).threads.some(
      (row) => row.id === moved.id,
    ),
  );
  await archive().getByTestId("settings-archive-open").click();
  await by("archived-readonly").waitFor();
  assert.equal(await by("composer-input").inputValue(), "QA unsent original");
  assert(await by("composer-input").isDisabled());
  await thread(keep.id).waitFor();
  assert.equal(await nav().getByText(archivedText, { exact: true }).count(), 0);
  await shot("03-archive-readonly-sidebar-active");
  console.log(
    "PASS settings-only archive listing, search/date, cancelled native deletion, read-only opening",
  );

  await app.close();
  app = undefined;
  await start();
  await by("project-" + projectId).waitFor();
  await thread(keep.id).waitFor();
  assert.equal(await thread(moved.id).count(), 0);
  assert.equal(
    (await trace()).some((row) => row.archived),
    false,
  );
  await archives(projectId);
  await archive().getByTestId("settings-archive-restore").click();
  await notice("会话已恢复到项目列表。").waitFor();
  await archive().waitFor({ state: "hidden" });
  await closeArchives();
  await thread(moved.id).waitFor();
  await thread(moved.id).getByLabel("已收藏").waitFor();
  await thread(moved.id).click();
  await by("archived-readonly").waitFor({ state: "hidden" });
  assert.equal(await by("composer-input").inputValue(), "QA unsent original");
  assert((await data("list")).threads.some((row) => row.id === moved.id));
  assert(
    !(await data("list", { archived: true })).threads.some(
      (row) => row.id === moved.id,
    ),
  );
  assert.deepEqual(faults, []);
  await shot("04-original-thread-restored");
  console.log(
    "PASS restart never resurfaces archive; only restore returns original project/ID/draft/favorite",
  );
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(690, 720),
  );
  await page.waitForFunction(() => innerWidth === 690);
  if (await nav().isVisible())
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("composer-input").focus();
  await page.keyboard.press(
    process.platform === "darwin" ? "Meta+," : "Control+,",
  );
  await by("settings-page").waitFor();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await by("settings-archive-project").selectOption(projectId);
  await notice("此工作区没有已归档会话。").waitFor();
  await by("settings-back").click();
  await by("settings-page").waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "composer-input",
  );
  assert.equal(await by("composer-input").inputValue(), "QA unsent original");
  await shot("05-narrow-settings-return");
  console.log(
    "PASS narrow archive settings return preserves original draft and restores composer focus",
  );
} catch (e) {
  await shot("failure").catch(() => {});
  throw e;
} finally {
  await app?.close();
  await f.clean();
}
