// Native Electron from npm run build, staged Rust sidecar and an isolated HOME.
// From desktop: CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-archives-check.mjs
import {
  openThreadMenu,
  releaseSession,
  releaseState,
} from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import {
  mkdir,
  readdir,
  readFile,
  rename,
  utimes,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { observeConfirmations } from "./confirmation.mjs";
import { newFixture, receipt } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const scratch = process.env.CLEW_QA_TMPDIR;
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
let acceptDelete = false;

function data(op, more = {}) {
  return JSON.parse(
    execFileSync(path.join(desktop, "resources/bin/clew"), ["desktop-data"], {
      env: f.env,
      cwd: f.repo,
      input: JSON.stringify({ op, repo: f.repo, ...more }),
      encoding: "utf8",
      timeout: 10000,
    }),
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
    const archiveChannel = "cba:archiveCatalog";
    const archive = ipcMain._invokeHandlers.get(archiveChannel);
    const historyChannel = "cba:history";
    const history = ipcMain._invokeHandlers.get(historyChannel);
    if (!archive || !history)
      throw Error("real archive/history handler missing");
    globalThis.qaArchiveReads = [];
    globalThis.qaHistoryReads = [];
    ipcMain.removeHandler(archiveChannel);
    ipcMain.handle(archiveChannel, async (event, ...args) => {
      const [projects, query, after] = args;
      const response = await archive(event, ...args);
      globalThis.qaArchiveReads.push({ projects, query, after });
      if (globalThis.qaHoldArchive === projects[0] && projects.length === 1) {
        globalThis.qaHoldArchive = null;
        await new Promise((resolve) => {
          globalThis.qaArchiveRelease = resolve;
        });
      }
      return response;
    });
    ipcMain.removeHandler(historyChannel);
    ipcMain.handle(historyChannel, (event, ...args) => {
      globalThis.qaHistoryReads.push(args.slice(0, 2));
      return history(event, ...args);
    });
    ipcMain.removeHandler(channel);
    ipcMain.handle(channel, async (event, ...args) => {
      const [projectId, offset, , archived] = args;
      globalThis.qaReads.push({ projectId, offset, archived });
      return call(event, ...args);
    });
  }, f.repo);
  confirmations = await observeConfirmations(app, {
    accept: () => acceptDelete,
  });
}

async function selectArchiveProject(value) {
  const trigger = by("settings-archive-project");
  await trigger.click();
  await page
    .getByRole("option")
    .and(page.locator(`[data-value=${JSON.stringify(value)}]`))
    .click();
  await page.waitForFunction(
    (value) =>
      document
        .querySelector('[data-testid="settings-archive-project"]')
        ?.getAttribute("data-value") === value,
    value,
  );
}

async function archives(projectId) {
  await by("settings").click();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  if (projectId) await selectArchiveProject(projectId);
}

async function register(folder) {
  await app.evaluate((_, value) => (globalThis.qaFolder = value), folder);
  await by("project-open").click();
  const button = page.getByRole("button", {
    name: path.basename(folder),
    exact: true,
  });
  await button.waitFor();
  return (await button.getAttribute("data-testid")).slice("project-".length);
}
async function saveReleased(text) {
  await by("composer-input").fill(text);
  await by("send").click();
  await page
    .getByLabel("会话记录", { exact: true })
    .getByText(receipt, { exact: true })
    .waitFor();
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
}
// Take the shape of a real synthetic Rust transcript, not anyone's history.
// New files are isolated; archive state itself is written by production Rust.
async function seedArchives(repo, baseId, prefix, names, newer) {
  const threads = path.join(f.home, ".clew", "threads");
  let source;
  for (const part of await readdir(threads)) {
    const file = path.join(threads, part, baseId + ".jsonl");
    try {
      source = {
        file,
        lines: (await readFile(file, "utf8"))
          .trimEnd()
          .split("\n")
          .map(JSON.parse),
      };
      break;
    } catch (e) {
      if (e.code !== "ENOENT") throw e;
    }
  }
  assert(source, "recorded Rust transcript not found");
  const input = source.lines.find((line) =>
    ["user_message", "user_message_submitted"].includes(line.event),
  );
  assert(input, "recorded synthetic input not found");
  const written = [];
  for (let i = 0; i < names.length; i++) {
    const id = prefix + "-" + String(i).padStart(3, "0");
    const file = path.join(path.dirname(source.file), id + ".jsonl");
    const copy = source.lines
      .map((line) =>
        JSON.stringify(
          line === input ? { ...line, content: names[i] } : line,
        ).replaceAll(baseId, id),
      )
      .join("\n");
    await writeFile(file, copy + "\n", { flag: "wx" });
    const date = new Date(Date.UTC(2025, 0, 1, 12, newer - i));
    await utimes(file, date, date);
    assert.deepEqual(data("archive", { repo, id }), { id, archived: true });
    written.push({ id, date: date.toISOString(), file, title: names[i] });
  }
  return written;
}
const closeArchives = () => page.keyboard.press("Escape");
const trace = () => app.evaluate(() => globalThis.qaReads);
const shot = (name) => page.screenshot({ path: path.join(out, name + ".png") });

try {
  await start();
  await by("project-open").click();
  const project = await page.evaluate(
    async () => (await window.clew.projects())[0],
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
    await releaseState(page, "ready").waitFor();
  }
  const items = data("list").threads;
  const keep = items.find((row) => row.title === activeText);
  const moved = items.find((row) => row.title === archivedText);
  assert(keep && moved);
  const nav = () => page.getByRole("navigation", { name: "项目与会话" });
  await by("composer-input").fill("QA unsent original");
  await openThreadMenu(page);
  await menu("收藏会话").click();
  await thread(moved.id).getByLabel("已收藏").waitFor();

  await by("project-menu-" + projectId).click();
  assert.equal(
    await menu("查看已归档会话").count(),
    0,
    "legacy inline archive browser still present",
  );
  await page.keyboard.press("Escape");

  await openThreadMenu(page);
  await menu("归档会话").click();
  await notice("会话已归档，可在「设置 → 已归档会话」中恢复。").waitFor();
  assert.equal(await thread(moved.id).count(), 0);
  assert(
    (await data("list", { archived: true })).threads.some(
      (row) => row.id === moved.id,
    ),
  );
  await thread(keep.id).waitFor();
  await by("project-" + projectId).click();
  await thread(keep.id).waitFor({ state: "hidden" });
  await by("project-" + projectId).click();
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

  await archives();
  assert.equal(
    await by("settings-archive-search").isEnabled(),
    true,
    "archive search must work before selecting a workspace",
  );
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
  await selectArchiveProject(projectId);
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

  // Two independent projects, including an ordinary non-Git directory.
  const other = path.join(f.root, "standalone-reports");
  const unavailable = path.join(f.root, "unavailable-archive-fixture");
  await mkdir(other);
  await mkdir(unavailable);
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1180, 800),
  );
  await page.waitForFunction(() => innerWidth === 1180);
  if (!(await nav().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await register(unavailable);
  const otherId = await register(other);
  const otherBase = "QA non-Git archive project base";
  await saveReleased(otherBase);
  const otherThread = data("list", { repo: other }).threads.find(
    (row) => row.title === otherBase,
  );
  assert(otherThread);
  const bulk = await seedArchives(
    f.repo,
    keep.id,
    "qa-archive-alpha",
    Array.from({ length: 48 }, (_, i) =>
      i === 46
        ? "Cross-page QALATE results"
        : "Archive alpha " + String(i).padStart(2, "0"),
    ),
    50,
  );
  const peer = await seedArchives(
    other,
    otherThread.id,
    "qa-archive-beta",
    ["Newest peer archive", "Older peer archive"],
    60,
  );
  await app.evaluate(() => (globalThis.qaHistoryReads = []));
  await archives();
  const list = by("settings-archive-list");
  const filter = by("settings-archive-project");
  const search = by("settings-archive-search");
  const count = (n) =>
    page.waitForFunction(
      (size) =>
        document.querySelectorAll('[data-testid="settings-archive-open"]')
          .length === size,
      n,
    );
  assert.equal(await filter.getAttribute("data-value"), "");
  await count(45);
  assert.deepEqual(await list.getByRole("heading").allTextContents(), [
    path.basename(other),
    path.basename(f.repo),
  ]);
  assert.equal(
    await list
      .getByRole("listitem")
      .first()
      .locator("time")
      .getAttribute("datetime"),
    peer[0].date,
  );
  assert.equal(
    await list.getByText(bulk[46].title, { exact: true }).count(),
    0,
  );
  await shot("06-archive-all-grouped");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(680, 720),
  );
  await page.waitForFunction(() => innerWidth === 680);
  const archiveFits = await by("settings-page").evaluate((settings) => {
    const pane = settings.querySelector("[data-testid=settings-scroll]");
    const list = pane.querySelector("[data-testid=settings-archive-list]");
    return (
      pane.scrollWidth <= pane.clientWidth + 1 &&
      list.querySelector("button").getBoundingClientRect().right <= innerWidth
    );
  });
  assert.equal(archiveFits, true);
  await shot("08-archive-narrow");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1180, 800),
  );
  await by("settings-archive-next").click();
  await count(50);
  assert.equal(await by("settings-archive-next").count(), 0);
  const groups = await list.locator("section").evaluateAll((elements) =>
    elements.map((group) =>
      [...group.querySelectorAll("li")].map((row) => ({
        title: row.querySelector("strong").textContent,
        date: row.querySelector("time").dateTime,
      })),
    ),
  );
  assert.equal(new Set(groups.flat().map((row) => row.title)).size, 50);
  for (const rows of groups) {
    assert.deepEqual(
      rows.map((row) => row.date),
      rows
        .map((row) => row.date)
        .sort()
        .reverse(),
    );
  }
  assert.deepEqual(await app.evaluate(() => globalThis.qaHistoryReads), []);
  console.log(
    "PASS default projects grouped by recent conversation time, stable pages, no history reads",
  );

  // Fresh search starts at the backend, not at the already-rendered page.
  await closeArchives();
  await by("settings-page").waitFor({ state: "hidden" });
  await archives();
  await search.fill("ｑａｌａｔｅ");
  await list.getByText(bulk[46].title, { exact: true }).waitFor();
  await count(1);
  await selectArchiveProject(otherId);
  await notice("没有匹配的归档标题。").waitFor();
  assert.equal(await search.inputValue(), "ｑａｌａｔｅ");
  await selectArchiveProject("");
  await list.getByText(bulk[46].title, { exact: true }).waitFor();
  await search.fill("");
  await count(45);

  // A legitimately returned old page must not overwrite another filter,
  // even when IPC completion is deliberately reordered after the Rust read.
  await app.evaluate((_, id) => (globalThis.qaHoldArchive = id), projectId);
  await selectArchiveProject(projectId);
  for (let i = 0; i < 100; i++) {
    if (await app.evaluate(() => !!globalThis.qaArchiveRelease)) break;
    await page.waitForTimeout(30);
  }
  assert(await app.evaluate(() => !!globalThis.qaArchiveRelease));
  await selectArchiveProject(otherId);
  await list.getByText(peer[0].title, { exact: true }).waitFor();
  await app.evaluate(() => {
    globalThis.qaArchiveRelease();
    globalThis.qaArchiveRelease = null;
  });
  await count(2);
  assert.equal(await list.getByText(bulk[0].title, { exact: true }).count(), 0);
  assert.deepEqual(await app.evaluate(() => globalThis.qaHistoryReads), []);
  console.log(
    "PASS search beyond the first page, filters preserve the query, late results ignored",
  );

  // A broken directory is not interpreted as all repositories being empty.
  // It was registered above; invalidate only the disposable fixture.
  await rename(unavailable, unavailable + "-moved");
  await selectArchiveProject("");
  await notice("部分归档无法读取，结果可能不完整。").waitFor();
  await list.getByText(peer[0].title, { exact: true }).waitFor();
  await shot("07-archive-partial");
  await selectArchiveProject(otherId);
  await count(2);
  await search.fill(peer[1].title);
  const toDelete = list
    .getByRole("listitem")
    .filter({ hasText: peer[1].title });
  acceptDelete = true;
  await toDelete.getByTestId("settings-archive-delete").click();
  await notice("会话已永久删除。").waitFor();
  await notice("没有匹配的归档标题。").waitFor();
  assert.deepEqual(
    data("list", { repo: other, archived: true }).threads.map((row) => row.id),
    [peer[0].id],
  );
  assert.equal(
    data("list", { repo: f.repo, archived: true, limit: 60 }).threads.length,
    48,
  );
  assert(confirmations.records().at(-1).detail.includes(peer[1].id));
  assert.deepEqual(await app.evaluate(() => globalThis.qaHistoryReads), []);
  console.log(
    "PASS unavailable project does not mask healthy results, confirmed delete only removes exact peer ID",
  );
} catch (e) {
  await shot("failure").catch(() => {});
  throw e;
} finally {
  await app?.close();
  await f.clean();
}
