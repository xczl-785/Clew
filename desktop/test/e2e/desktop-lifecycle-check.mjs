import {
  openThreadMenu,
  releaseSession,
  releaseState,
} from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import {
  readdir,
  readFile,
  writeFile,
  mkdir,
  realpath,
} from "node:fs/promises";
import { pathToFileURL, fileURLToPath } from "node:url";
import { promisify } from "node:util";
import path from "node:path";

// Run on a native macOS graphical session. This is not a browser mock.
function arg(name) {
  const i = process.argv.indexOf(name);
  return i < 0 ? undefined : process.argv[i + 1];
}
const here = fileURLToPath(new URL(".", import.meta.url));
const fixtureDir = arg("--fixtures") ?? here;
const desktop = path.resolve(fixtureDir, "../..");
const exe = arg("--packaged"),
  bin = arg("--cli"),
  artifacts = arg("--artifacts");
assert.equal(
  process.platform,
  "darwin",
  "requires native macOS PTY + graphical session",
);
assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "set a dedicated CBA_QA_TMPDIR",
);
assert(
  exe && path.isAbsolute(exe) && bin && path.isAbsolute(bin),
  "pass absolute --packaged and --cli executable paths",
);
assert.notEqual(await realpath(exe), await realpath(bin));
assert.notEqual(
  await realpath(bin),
  await realpath(path.resolve(exe, "../../Resources/bin/codebase-agent")),
  "CLI must be outside the app bundle",
);
const { _electron } = createRequire(path.join(desktop, "package.json"))(
  "playwright-core",
);
const from = (name) => pathToFileURL(path.join(fixtureDir, name));
const { newFixture, longQuestion } = await import(from("fixture.mjs"));
const { deadline } = await import(from("sidecar-check.mjs"));
const f = await newFixture();
const run = promisify(execFile);
const options = {
  env: f.env,
  cwd: f.repo,
  timeout: 24000,
  maxBuffer: 1024 * 1024,
};
const uiPath = path.join(f.userData, "desktop-state-v1.json");
let app, page, cliHolding, cliParked;
const AUTO_WAIT_MS = 13000;
const ONE_VISIBLE_TICK_MS = 5200;
const moments = [],
  errors = [];
const out = (label, value = {}) => {
  moments.push(label);
  console.log("PASS", label, JSON.stringify(value));
};
const by = (id) => page.getByTestId(id);
const thread = (id) => by("thread-" + id).first();
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const project = () =>
  nav().getByRole("button", { name: path.basename(f.repo), exact: true });
const timeline = () => page.getByLabel("会话记录", { exact: true });
const menu = () => page.getByRole("menu");
const threadRows = (id) => nav().getByTestId("thread-" + id);
const composer = () => by("composer-input");
const keptDraft =
  "QA nonempty draft saved before removing Desktop registration.";
const passThread = "QA thread created in CLI while desktop was dormant.";
const refreshThread =
  "QA thread created in CLI while desktop remained focused.";
const original = "QA prior normal CLI history.";
const takeover = "QA continued the exact CLI id in Desktop.";
const restored = "QA continued the original archived and restored id.";
const freshDesktop = "QA Desktop-created thread for neutral preview parity.";
const actualConflict =
  /另一个(?:进程|客户端| CBA)|另一個(?:處理程序|用戶端)|会话.*占用|thread_active|thread_already_active/;

async function start() {
  app = await _electron.launch({
    executablePath: exe,
    args: ["--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 24000,
  });
  page = await app.firstWindow({ timeout: 20000 });
  page.setDefaultTimeout(10500);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    const win = BrowserWindow.getAllWindows()[0];
    globalThis.qaFocus = [];
    win.on("focus", () => globalThis.qaFocus.push("focus"));
    win.on("blur", () => globalThis.qaFocus.push("blur"));
    dialog.showOpenDialog = async () => ({
      filePaths: [repo],
      canceled: false,
    });
  }, f.repo);
}
async function cliNew(text, repo = f.repo) {
  const result = JSON.parse(
    (
      await run(
        "python3",
        [path.join(here, "cli-lifecycle-pty.py"), bin, repo, text],
        options,
      )
    ).stdout,
  );
  assert(
    result.realTui &&
      result.exitCode === 0 &&
      result.recordsCreated === 1 &&
      result.threadId,
  );
  return result.threadId;
}
async function holdCli(id) {
  const release = path.join(f.root, "independent-tui-release");
  const p = spawn(
    "python3",
    [path.join(here, "cli-lifecycle-pty.py"), bin, f.repo, "", id],
    {
      env: { ...f.env, QA_TUI_RELEASE_FILE: release },
      cwd: f.repo,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const lines = createInterface({ input: p.stdout });
  let stderr = "";
  p.stderr.on("data", (c) => (stderr += c));
  const done = once(p, "exit");
  const [msg] = await deadline(
    once(lines, "line"),
    14000,
    "normal CLI painted the held resumed thread",
  );
  const ready = JSON.parse(msg);
  assert(ready.realTui && ready.ready && ready.threadId === id);
  return {
    alive: () => p.exitCode === null && process.kill(ready.pid, 0),
    release: async () => {
      await writeFile(release, "ok");
      const [code, signal] = await deadline(
        done,
        10000,
        "normal CLI releases and exits",
      );
      assert.equal(code, 0, stderr);
      assert.equal(signal, null);
    },
  };
}
async function parkNewCli(text, repo) {
  const submit = path.join(f.root, "independent-tui-submit");
  const p = spawn(
    "python3",
    [path.join(here, "cli-lifecycle-pty.py"), bin, repo, text],
    {
      env: { ...f.env, QA_TUI_SUBMIT_FILE: submit },
      cwd: repo,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const lines = createInterface({ input: p.stdout });
  const messages = [];
  lines.on("line", (line) => messages.push(line));
  let stderr = "";
  p.stderr.on("data", (c) => (stderr += c));
  const done = once(p, "exit");
  const [msg] = await deadline(
    once(lines, "line"),
    14000,
    "real TUI opens the workspace without sending",
  );
  const ready = JSON.parse(msg);
  assert(ready.realTui && ready.ready && process.kill(ready.pid, 0));
  return {
    submit: async () => {
      await writeFile(submit, "send");
      const [code, signal] = await deadline(
        done,
        23000,
        "new CLI finishes & exits",
      );
      assert.equal(code, 0, stderr);
      assert.equal(signal, null);
      const result = JSON.parse(messages[1]);
      assert(
        result.realTui &&
          result.exitCode === 0 &&
          result.recordsCreated === 1 &&
          result.threadId,
      );
      return result.threadId;
    },
  };
}
async function partitionNames() {
  return (
    await readdir(path.join(f.home, ".cba", "threads"), { withFileTypes: true })
  )
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort();
}
async function settleVisibleTime() {
  assert.equal(await page.evaluate(() => document.visibilityState), "visible");
  await new Promise((r) => setTimeout(r, ONE_VISIBLE_TICK_MS));
  assert.equal(await page.evaluate(() => document.visibilityState), "visible");
}
async function observeVisible(read, label) {
  const started = performance.now();
  await waitUntil(read, label, AUTO_WAIT_MS);
  return Math.round(performance.now() - started);
}
async function record(id) {
  const base = path.join(f.home, ".cba", "threads");
  for (const part of await readdir(base, { withFileTypes: true }))
    if (part.isDirectory()) {
      const file = path.join(base, part.name, id + ".jsonl");
      const data = await readFile(file).catch((e) =>
        e.code === "ENOENT" ? null : Promise.reject(e),
      );
      if (data !== null) {
        const prefix = file.slice(0, -".jsonl".length);
        return {
          data,
          file,
          permissions: await readFile(prefix + ".permissions.json"),
          archive: await readFile(prefix + ".archive.json").catch((e) =>
            e.code === "ENOENT" ? null : Promise.reject(e),
          ),
        };
      }
    }
  throw Error("missing durable fixture thread " + id);
}
async function threadIds() {
  const dirs = await readdir(path.join(f.home, ".cba", "threads"), {
    withFileTypes: true,
  });
  return (
    await Promise.all(
      dirs
        .filter((x) => x.isDirectory())
        .map((x) => readdir(path.join(f.home, ".cba", "threads", x.name))),
    )
  )
    .flat()
    .filter((x) => x.endsWith(".jsonl"))
    .sort();
}
async function admin(...args) {
  const result = await run(bin, args, options).catch((e) => {
    throw Error(e.stderr || e.message);
  });
  return JSON.parse(result.stdout);
}
const list = async (archived) =>
  (
    await admin(
      "thread",
      "list",
      "--repo",
      f.repo,
      ...(archived ? ["--archived"] : []),
    )
  ).threads.map((x) => x.thread_id);
async function waitUntil(predicate, label, ms = 9500) {
  const limit = performance.now() + ms;
  while (performance.now() < limit) {
    if (await predicate()) return;
    await new Promise((r) => setTimeout(r, 40));
  }
  throw new Error("waited for " + label);
}
async function persisted() {
  return JSON.parse(
    await readFile(uiPath, "utf8").catch((e) =>
      e.code === "ENOENT" ? "{}" : Promise.reject(e),
    ),
  );
}
async function shot(name) {
  if (!artifacts) return;
  await mkdir(artifacts, { recursive: true });
  await page.screenshot({
    path: path.join(artifacts, name + ".png"),
    animations: "disabled",
  });
}
async function focusOff() {
  await page.evaluate(() => {
    window.qaFocusTrace = [];
    window.addEventListener("focus", (event) =>
      window.qaFocusTrace.push(event.isTrusted),
    );
  });
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].hide(),
  );
  await waitUntil(
    () =>
      app.evaluate(
        ({ BrowserWindow }) => !BrowserWindow.getAllWindows()[0].isVisible(),
      ),
    "native window background",
  );
}
async function focusOn() {
  await app.evaluate(({ BrowserWindow, app }) => {
    const w = BrowserWindow.getAllWindows()[0];
    w.show();
    app.focus({ steal: true });
    w.focus();
    w.webContents.focus();
  });
  await page.bringToFront();
  try {
    await waitUntil(
      () => page.evaluate(() => window.qaFocusTrace?.includes(true)),
      "trusted DOM focus after bringing native window forward",
      3300,
    );
    return true;
  } catch {
    // Not all remotely orchestrated macOS graphical sessions grant activation.
    // Never dispatch a synthetic focus event or relabel visible polling as native focus.
    return page.evaluate(() => window.qaFocusTrace?.includes(true) || false);
  }
}
// Wrap only the native test application's already-registered IPC route. The
// genuine trusted caller check, child spawn and Rust read finish before its
// first response is withheld. Never replace catalog rows or bypass the flow.
async function holdFirstCatalogReply(pid) {
  await app.evaluate(({ ipcMain }, projectId) => {
    const name = "cba:threads";
    const handler = ipcMain._invokeHandlers.get(name);
    if (typeof handler !== "function" || globalThis.qaCatalogHold)
      throw Error("could not arm isolated catalog reply hold");
    let release;
    const delayed = new Promise((resolve) => {
      release = resolve;
    });
    const state = {
      captured: null,
      release: () => {
        ipcMain.removeHandler(name);
        ipcMain.handle(name, handler);
        delete globalThis.qaCatalogHold;
        release();
      },
    };
    globalThis.qaCatalogHold = state;
    ipcMain.removeHandler(name);
    ipcMain.handle(name, async (event, ...params) => {
      const first =
        !state.captured &&
        params[0] === projectId &&
        params[1] === 0 &&
        !params[3];
      if (first) state.captured = { status: "in-flight", ids: [] };
      const response = await handler(event, ...params);
      if (first) {
        state.captured = {
          status: "read-and-held",
          ids: response.threads.map((row) => row.id),
        };
        await delayed;
      }
      return response;
    });
  }, pid);
  return {
    snapshot: () =>
      app.evaluate(() => globalThis.qaCatalogHold?.captured ?? null),
    release: () => app.evaluate(() => globalThis.qaCatalogHold?.release()),
  };
}
async function selectThread(id, text) {
  await thread(id).click();
  await timeline().getByText(text, { exact: true }).waitFor();
}
async function send(text) {
  await composer().fill(text);
  await by("send").click();
}
async function sameThreadTurn(id, text, useExistingDraft = false) {
  if (useExistingDraft) {
    assert.equal(await composer().inputValue(), text);
    await by("send").click();
  } else await send(text);
  await timeline().getByText(text, { exact: true }).waitFor();
  await releaseState(page).waitFor();
  await waitUntil(
    () => releaseState(page, "ready").isVisible(),
    "normal completed turn in Desktop",
  );
  await waitUntil(async () => {
    const v = await record(id);
    const s = v.data.toString();
    return (
      s.includes(text) &&
      s.lastIndexOf('"event":"turn_completed"') > s.lastIndexOf(text)
    );
  }, "completed turn in the same durable ID");
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
}
async function neutralContinuation() {
  await composer().waitFor();
  assert(await composer().isEnabled());
  assert.equal(
    await by("resume-session").count(),
    0,
    "ordinary history must have no separate continue action",
  );
  assert(
    !(await by("writer-conflict").isVisible()),
    "ordinary historical preview keeps an outdated writer conflict",
  );
  const placeholder = (await composer().getAttribute("placeholder")) ?? "";
  const inputState =
    (await page.locator(".composer-context").innerText()) + " " + placeholder;
  assert.doesNotMatch(
    inputState,
    /只读浏览|继续会话|接手会话|另一个客户端|另一个进程|当前被占用|正在被占用|thread_active|sidecar_disconnected/,
  );
  return placeholder;
}
async function threadAction(id, label) {
  await thread(id)
    .locator("..")
    .locator('button[aria-haspopup="menu"]')
    .click();
  await menu().getByRole("menuitem", { name: label, exact: true }).click();
}
async function openArchives(id) {
  await by("settings").click();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await by("settings-archive-project").selectOption(id);
}
async function readArchived(id, title) {
  await openArchives(id);
  await by("settings-archive-list")
    .getByRole("listitem")
    .filter({ hasText: title })
    .getByTestId("settings-archive-open")
    .click();
}
async function checkCompactCatalog(id) {
  for (const entry of [
    "project-thread-active",
    "project-thread-archived",
    "project-refresh",
  ])
    assert.equal(
      await by(entry).count(),
      0,
      "old inline control remains: " + entry,
    );

  const absentHide = /从桌面侧栏隐藏|在侧栏恢复显示/;
  await thread(id)
    .locator("..")
    .locator('button[aria-haspopup="menu"]')
    .click();
  assert.equal(
    await menu().getByRole("menuitem", { name: absentHide }).count(),
    0,
  );
  await menu()
    .getByRole("menuitem", { name: "归档会话", exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  await menu().waitFor({ state: "hidden" });

  await openThreadMenu(page);
  assert.equal(
    await menu().getByRole("menuitem", { name: absentHide }).count(),
    0,
  );
  await menu()
    .getByRole("menuitem", { name: "归档会话", exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  await menu().waitFor({ state: "hidden" });

  await nav()
    .getByRole("button", { name: /查找会话/ })
    .click();
  const search = page.getByRole("dialog", { name: "查找会话", exact: true });
  await search.waitFor();
  assert.equal(await search.getByRole("checkbox", { name: /隐藏/ }).count(), 0);
  await page.keyboard.press("Escape");
  await search.waitFor({ state: "hidden" });
}
async function projectRemovePrompt(id) {
  await by("project-menu-" + id).click();
  await menu()
    .getByRole("menuitem", { name: "从桌面移除", exact: true })
    .click();
  const d = page.getByRole("dialog", { name: "从桌面移除项目" });
  await d.waitFor();
  return d;
}
async function assertProjectStillUsable() {
  assert.equal(await project().count(), 1);
  assert(await project().isVisible());
}
try {
  const first = await cliNew(original);
  await start();
  await project().waitFor();
  if ((await project().getAttribute("aria-expanded")) !== "true")
    await project().click();
  await thread(first).waitFor();
  // Explicit local registration uses chooser just as a user would (only selection is prefilled).
  await by("project-open").click();
  const pid = (await project().getAttribute("data-testid")).slice(
    "project-".length,
  );
  await waitUntil(
    async () => (await persisted()).projects?.some((p) => p.id === pid),
    "explicit project registered",
  );

  await focusOff();
  const current = await cliNew(passThread);
  assert.equal(
    await thread(current).count(),
    0,
    "test must observe new CLI history before the focus-triggered refresh",
  );
  const atReturn = performance.now();
  const focusProbe = focusOn();
  await observeVisible(
    () => thread(current).isVisible(),
    "automatic discovery on returning to the native window",
  );
  const returnDiscoveryMs = Math.round(performance.now() - atReturn);
  const focusEventObserved = await focusProbe;
  await selectThread(current, passThread);
  const cliPreviewAction = await neutralContinuation();
  await checkCompactCatalog(current);
  await shot("05-closed-cli-history-neutral-preview");
  const priorIds = await threadIds();
  await sameThreadTurn(current, takeover);
  assert.deepEqual(
    await threadIds(),
    priorIds,
    "handoff appended to same thread without copying it",
  );
  await shot("01-automatic-shared-history-and-same-id");
  out(
    "normal TUI completes & exits; returning to Desktop discovers and continues the exact ID without Refresh",
    { focusEventObserved, returnDiscoveryMs, duplicates: 0 },
  );
  out(
    "all three inline catalog controls and both legacy hide menu entries are absent; shared Archive remains",
  );

  const idleDraft =
    "QA draft and selection stay local during passive discovery.";
  await composer().fill(idleDraft);
  assert.equal(await thread(current).getAttribute("aria-current"), "page");
  assert.equal(await page.evaluate(() => document.visibilityState), "visible");
  const extra = await cliNew(refreshThread);
  const foregroundDiscoveryMs = await observeVisible(
    () => thread(extra).isVisible(),
    "automatic discovery of an independent TUI session while Desktop stays visible",
  );
  assert.equal(await threadRows(extra).count(), 1);
  assert.equal(await thread(current).getAttribute("aria-current"), "page");
  assert.equal(await composer().inputValue(), idleDraft);
  assert(await timeline().getByText(passThread, { exact: true }).isVisible());
  await composer().fill("");
  out(
    "visible Desktop lists another real TUI session without navigation, refresh, duplicate, or resetting selection/draft",
    { foregroundDiscoveryMs },
  );

  let base = await record(current);
  assert.equal(base.archive, null);
  cliHolding = await holdCli(current);
  const unsubmitted = "QA unsent input survives a real conflicting writer.";
  await composer().fill(unsubmitted);
  const sendsBeforeFailure = f.seen.filter(
    (x) => x.user === unsubmitted,
  ).length;
  assert.equal(sendsBeforeFailure, 0);
  await by("send").click();
  const writerConflict = by("writer-conflict");
  await writerConflict.waitFor();
  assert.match(await writerConflict.innerText(), actualConflict);
  assert.equal(await composer().inputValue(), unsubmitted);
  assert.equal(f.seen.filter((x) => x.user === unsubmitted).length, 0);
  assert(
    cliHolding.alive(),
    "retry attempt must leave ordinary TUI writer intact",
  );
  assert(
    !(await releaseState(page).isVisible()),
    "Desktop took an active CLI writer",
  );
  await shot("06-actual-active-cli-conflict");
  await threadAction(current, "归档会话");
  const archiveConflict = by("archive-lock-conflict");
  await archiveConflict.waitFor();
  assert.match(await archiveConflict.innerText(), /客户端|释放|进程/);
  assert(cliHolding.alive());
  assert((await list(false)).includes(current));
  assert.deepEqual(await record(current), base);
  await cliHolding.release();
  cliHolding = undefined;
  out(
    "actual independent TUI survives both the rejected GUI continue and rejected archive",
  );
  const beforeRetryIds = await threadIds();
  assert.equal(await composer().inputValue(), unsubmitted);
  assert(
    await by("send").isEnabled(),
    "the rejected turn must remain retryable",
  );
  await sameThreadTurn(current, unsubmitted, true);
  await writerConflict.waitFor({ state: "hidden" });
  assert.deepEqual(await threadIds(), beforeRetryIds);
  assert.equal(
    f.seen.filter((x) => x.user === unsubmitted).length,
    1,
    "retry after releasing the CLI must send the unchanged draft exactly once",
  );
  await archiveConflict.waitFor({ state: "hidden" });
  const postRetryConflict = await page
    .locator("main[aria-label='对话']")
    .getByText(actualConflict)
    .first()
    .isVisible();
  assert(
    !postRetryConflict,
    "stale conflict prompt remained after successful retry",
  );
  assert.equal(await neutralContinuation(), cliPreviewAction);
  out(
    "one normal resend after independent CLI exits writes the original ID once and clears prior conflict",
  );

  await by("new-thread").first().click();
  const beforeDesktop = await threadIds();
  await send(freshDesktop);
  await timeline().getByText(freshDesktop, { exact: true }).waitFor();
  await releaseState(page).waitFor();
  await waitUntil(
    () => releaseState(page, "ready").isVisible(),
    "Desktop-created turn completed",
  );
  const created = (await threadIds()).filter((x) => !beforeDesktop.includes(x));
  assert.equal(created.length, 1);
  const desktopId = created[0].slice(0, -".jsonl".length);
  await releaseSession(page);
  await selectThread(desktopId, freshDesktop);
  assert.equal(await neutralContinuation(), cliPreviewAction);
  await shot("05b-desktop-history-neutral-preview");
  await selectThread(current, passThread);
  out(
    "both CLI-created and Desktop-created released history have the same natural send UI and no continue control",
    { placeholder: cliPreviewAction },
  );

  base = await record(current);
  await threadAction(current, "归档会话");
  await thread(current).waitFor({ state: "hidden" });
  await waitUntil(
    async () => (await list(true)).includes(current),
    "shared archived list updated by GUI",
  );
  assert(!(await list(false)).includes(current));
  const archivedBeforeRead = await record(current);
  assert.deepEqual(archivedBeforeRead.data, base.data);
  assert.deepEqual(archivedBeforeRead.permissions, base.permissions);
  assert.equal(JSON.parse(archivedBeforeRead.archive).archived, true);
  await readArchived(pid, passThread);
  await thread(current).waitFor({ state: "hidden" });
  await timeline().getByText(takeover, { exact: true }).waitFor();
  await by("archived-readonly").waitFor();
  assert(
    await composer().isDisabled(),
    "archived conversation mistakenly lets the user submit",
  );
  assert(
    !(await by("resume-session").isVisible()),
    "archived read-only must not offer write acquisition",
  );
  assert.deepEqual(
    await record(current),
    archivedBeforeRead,
    "viewing archive modified a shared fact",
  );
  await shot("02-shared-archive-open-readonly");
  await app.close();
  // Simulate a persisted "hide" from before that local concept was removed.
  // The archived thread below remains independently archived by the CLI store.
  const oldUI = await persisted();
  oldUI.ui ??= { drafts: {} };
  oldUI.ui.archivedThreads = [pid + ":" + extra];
  await writeFile(uiPath, JSON.stringify(oldUI));
  await start();
  await project().waitFor();
  if ((await project().getAttribute("aria-expanded")) !== "true")
    await project().click();
  await thread(extra).waitFor();
  assert.equal(await threadRows(extra).count(), 1);
  await thread(current).waitFor({ state: "hidden" });
  await nav()
    .getByRole("button", { name: /查找会话/ })
    .click();
  const search = page.getByRole("dialog", { name: "查找会话", exact: true });
  const activeTitle = await thread(extra).getAttribute("title");
  assert(activeTitle);
  await search
    .getByRole("textbox", { name: "筛选已载入的会话" })
    .fill(activeTitle);
  await search.getByRole("button").filter({ hasText: activeTitle }).waitFor();
  await page.keyboard.press("Escape");
  await search.waitFor({ state: "hidden" });
  out(
    "legacy Desktop hide metadata no longer filters active sidebar rows or Search",
  );
  assert(
    (await list(true)).includes(current),
    "archiving must survive the app restart",
  );
  await readArchived(pid, passThread);
  await thread(current).waitFor({ state: "hidden" });
  await by("archived-readonly").waitFor();
  assert(await composer().isDisabled());
  assert.deepEqual(await record(current), archivedBeforeRead);
  out(
    "shared archived flag, old readable timeline and write gate survive Desktop cold restart",
  );
  await openArchives(pid);
  await by("settings-archive-list")
    .getByRole("listitem")
    .filter({ hasText: passThread })
    .getByTestId("settings-archive-restore")
    .click();
  await waitUntil(
    async () => (await list(false)).includes(current),
    "shared restore via GUI",
  );
  assert(!(await list(true)).includes(current));
  await page.keyboard.press("Escape");
  await selectThread(current, passThread);
  const allBeforeRestoredTurn = await threadIds();
  await sameThreadTurn(current, restored);
  assert.deepEqual(await threadIds(), allBeforeRestoredTurn);
  out(
    "local Desktop menu archives shared history; archive is readable/non-executable; restore continues old ID",
  );

  await selectThread(extra, refreshThread);
  const externallyChanged = await record(extra);
  const preserved =
    "QA draft survives shared archive/restore without taking a writer.";
  await composer().fill(preserved);
  await waitUntil(
    async () =>
      Object.values((await persisted()).ui?.drafts ?? {}).includes(preserved),
    "draft persisted before outside archive",
  );
  assert.equal(
    (await admin("thread", "archive", "--id", extra)).archived,
    true,
  );
  const archivedMs = await observeVisible(
    () => by("archived-readonly").isVisible(),
    "automatic reconcile of archive in the already-open conversation",
  );
  assert.equal(await threadRows(extra).count(), 0);
  assert(
    await timeline().getByText(refreshThread, { exact: true }).isVisible(),
  );
  await by("archived-readonly").waitFor();
  assert(
    await composer().isDisabled(),
    "external CLI archive should lock an already-open historical GUI view",
  );
  assert.equal(
    (await admin("thread", "restore", "--id", extra)).archived,
    false,
  );
  const restoredMs = await observeVisible(
    async () =>
      !(await by("archived-readonly").isVisible()) &&
      (await threadRows(extra).count()) === 1 &&
      (await composer().isEnabled()),
    "automatic reconcile of restore, re-enabling composer",
  );
  assert.equal(await thread(extra).getAttribute("aria-current"), "page");
  assert.equal(await composer().inputValue(), preserved);
  assert(
    !(await releaseState(page).isVisible()),
    "no automatic writer acquisition",
  );
  const afterExternalRestore = await record(extra);
  assert.equal(afterExternalRestore.file, externallyChanged.file);
  assert.deepEqual(afterExternalRestore.data, externallyChanged.data);
  assert.deepEqual(
    afterExternalRestore.permissions,
    externallyChanged.permissions,
  );
  assert.equal(JSON.parse(afterExternalRestore.archive).archived, false);
  assert.equal(f.seen.filter((x) => x.user === preserved).length, 0);
  await selectThread(current, passThread);
  out(
    "without Refresh, external CLI archive/restore changes the open Desktop view and list without altering transcript or draft",
    { archivedMs, restoredMs },
  );

  // A real live Desktop turn is the contention fixture for a local remove operation.
  await send(longQuestion);
  await timeline()
    .getByText(/QA stream is active/)
    .first()
    .waitFor();
  assert(f.metrics.streamBytes > 0);
  await selectThread(extra, refreshThread);
  const raceDraft =
    "QA original draft while the old catalog reply is in flight.";
  await composer().fill(raceDraft);
  assert.equal(await thread(extra).getAttribute("aria-current"), "page");
  const runningLabel = thread(current).getByText("运行中", { exact: true });
  await runningLabel.waitFor();

  const held = await holdFirstCatalogReply(pid);
  const cut = "QA catalog invalidation preceding the stale response.";
  const freshText =
    "QA second real CLI write while the first older response is held.";
  let fresh;
  const sendsBeforeRace = f.seen.filter((x) => x.user === longQuestion).length;
  assert.equal(sendsBeforeRace, 1);
  try {
    // A real outside write starts an automatic query without touching navigation
    // or invoking the project menu. A transient old snapshot is then guaranteed.
    await cliNew(cut);
    await waitUntil(
      async () => (await held.snapshot())?.status === "read-and-held",
      "genuine old Rust catalog response returned but not delivered",
      AUTO_WAIT_MS,
    );
    const beforeOutsideWrite = await held.snapshot();
    fresh = await cliNew(freshText);
    assert(!beforeOutsideWrite.ids.includes(fresh));
    assert.deepEqual(await held.snapshot(), beforeOutsideWrite);
    assert.equal(await threadRows(fresh).count(), 0);

    // Window activation was not reliable on the connected Mac. This is
    // deliberate event injection for the in-flight IPC race, not OS evidence.
    const activityEventTrusted = await page.evaluate(() => {
      const event = new FocusEvent("focus");
      window.dispatchEvent(event);
      return event.isTrusted;
    });
    assert.equal(activityEventTrusted, false);
    assert.equal(await threadRows(fresh).count(), 0);
    assert.equal(await composer().inputValue(), raceDraft);
    assert(await runningLabel.isVisible());
  } finally {
    await held.release();
  }
  const raceCatchupMs = await observeVisible(
    () => thread(fresh).isVisible(),
    "new CLI ID after delivering exactly one old response without manual refresh",
  );
  assert.equal(await threadRows(fresh).count(), 1);
  assert.equal(await thread(extra).getAttribute("aria-current"), "page");
  assert.equal(await composer().inputValue(), raceDraft);
  assert(await runningLabel.isVisible());
  assert.equal(
    f.seen.filter((x) => x.user === longQuestion).length,
    sendsBeforeRace,
  );
  assert.equal(f.seen.filter((x) => x.user === raceDraft).length, 0);
  const running = (await record(current)).data.toString();
  assert(
    running.lastIndexOf(longQuestion) >
      running.lastIndexOf('"event":"turn_completed"'),
    "the real background writer finished or was replaced before release",
  );
  await shot("07-automatic-discovery-keeps-background-writer");
  out(
    "in-flight older catalog result plus foreground invalidation does not lose a real CLI thread or disturb selection, draft or true background writer",
    { raceCatchupMs, focusInput: "injected/untrusted", duplicateRows: 0 },
  );
  await selectThread(current, passThread);
  assert(await by("stop").isVisible());

  const blocked = await projectRemovePrompt(pid);
  const confirm = blocked.getByTestId("project-remove-confirm");
  const blockedDirectly = await confirm.isDisabled();
  if (!blockedDirectly) {
    await confirm.click();
    const blockedNotice = blocked.getByRole("alert");
    await blockedNotice.waitFor();
    assert.match(
      await blockedNotice.innerText(),
      /释放会话.*再移除|会话.*(?:正在连接|正在使用)/,
    );
  }
  assert(
    await by("stop").isVisible(),
    "project removal interrupted the actual running Desktop session",
  );
  await page.keyboard.press("Escape");
  await blocked.waitFor({ state: "hidden" });
  await assertProjectStillUsable();
  f.releaseStream();
  // The streaming body need not be expanded. The same live writer reaches completion.
  await waitUntil(
    () => releaseState(page, "ready").isVisible(),
    "running writer reaches terminal completion",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await selectThread(current, passThread);
  await composer().fill(keptDraft);
  await waitUntil(
    async () =>
      Object.values((await persisted()).ui?.drafts ?? {}).includes(keptDraft),
    "original draft is on disk",
  );
  const prior = await record(current),
    expectedHead = f.git("rev-parse", "HEAD"),
    expectedStatus = f.git("status", "--porcelain");
  const expectedFixture = await readFile(path.join(f.repo, "review.txt"));
  const filesBeforeRemove = await threadIds();
  out(
    "a running Desktop writer prevents local project removal without being stopped",
  );

  const remove = await projectRemovePrompt(pid);
  await remove.getByTestId("project-remove-confirm").click();
  await project().waitFor({ state: "hidden" });
  await remove.waitFor({ state: "hidden" });
  assert.equal(await project().count(), 0);
  await waitUntil(
    async () => (await persisted()).removedProjects?.includes(pid),
    "local suppression tombstone persisted",
  );
  const hiddenState = await persisted();
  assert(!hiddenState.projects.some((p) => p.id === pid));
  assert(Object.values(hiddenState.ui.drafts).includes(keptDraft));
  assert.deepEqual(await record(current), prior);
  assert.deepEqual(await threadIds(), filesBeforeRemove);
  assert.equal(f.git("rev-parse", "HEAD"), expectedHead);
  assert.equal(f.git("status", "--porcelain"), expectedStatus);
  assert.deepEqual(
    await readFile(path.join(f.repo, "review.txt")),
    expectedFixture,
  );
  assert(
    (await list(false)).includes(current),
    "core shared lists changed due to a Desktop-only operation",
  );
  // Produce an actual new shared write in the suppressed root. Another root
  // discovered in the same run proves the watcher/reconciler really fired.
  const elsewhereInRemovedRoot = await cliNew(
    "QA new turn in Desktop-removed root.",
  );
  assert((await list(false)).includes(elsewhereInRemovedRoot));
  const newRootInput = "QA first normal CLI thread in a distinct workspace.";
  const otherProject = nav().getByRole("button", {
    name: path.basename(f.worktree),
    exact: true,
  });
  assert.equal(await otherProject.count(), 0);
  const originalPartitions = await partitionNames();
  const originalLogs = await threadIds();
  cliParked = await parkNewCli(newRootInput, f.worktree);
  const emptyPartitions = (await partitionNames()).filter(
    (part) => !originalPartitions.includes(part),
  );
  assert.equal(
    emptyPartitions.length,
    1,
    "only the ordinary CLI created a blank partition",
  );
  assert.deepEqual(await threadIds(), originalLogs);
  await settleVisibleTime();
  assert.equal(
    await otherProject.count(),
    0,
    "empty partition must not appear as a project",
  );
  assert.equal(
    await project().count(),
    0,
    "automatic discovery resurrected local removal",
  );
  const otherThread = await cliParked.submit();
  cliParked = undefined;
  const newRootDiscoveryMs = await observeVisible(
    () => otherProject.isVisible(),
    "automatic discovery after the first turn in an already-existing empty partition",
  );
  assert.equal(await otherProject.count(), 1);
  assert.equal(
    await project().count(),
    0,
    "automatic discovery resurrected local removal",
  );
  await otherProject.click();
  await selectThread(otherThread, newRootInput);
  assert.equal(await threadRows(otherThread).count(), 1);
  out(
    "the real CLI first opens an empty partition, then saves a thread; live Desktop discovers its one new project automatically",
    { blankVisibleMs: ONE_VISIBLE_TICK_MS, newRootDiscoveryMs },
  );
  await app.close();
  await start();
  await by("project-open").waitFor();
  assert.equal(
    await project().count(),
    0,
    "cold discovery resurrected a locally removed root",
  );
  assert(Object.values((await persisted()).ui.drafts).includes(keptDraft));
  await shot("03-desktop-root-remains-removed-after-restart");
  await by("project-open").click();
  await project().waitFor();
  assert.equal(await project().getAttribute("data-testid"), "project-" + pid);
  assert.equal(await project().count(), 1);
  await selectThread(current, passThread);
  assert.equal(await composer().inputValue(), keptDraft);
  assert.deepEqual(await record(current), prior);
  assert.equal(f.git("status", "--porcelain"), expectedStatus);
  assert(!(await persisted()).removedProjects.includes(pid));
  await shot("04-explicit-reopen-restores-existing-history-and-draft");
  out(
    "Desktop-only project removal survives rediscovery and app restart; explicit reopen restores original ID/history/draft/Git",
    { externalWriteWhileRemoved: true },
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(JSON.stringify({ mode: "packaged", moments }));
} catch (e) {
  if (page) {
    console.error(
      "UI:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-5300),
    );
    await shot("failure").catch(() => {});
  }
  throw e;
} finally {
  if (cliHolding) await cliHolding.release().catch(() => {});
  // Release only our synthetic provider fixture, even on assertion failure.
  if (cliParked) await cliParked.submit().catch(() => {});
  f.releaseStream();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
