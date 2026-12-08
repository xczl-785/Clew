// Real isolated Electron + production Rust sidecar + loopback model fixture.
// CBA_QA_TMPDIR=/absolute/disposable node test/e2e/settings-preferences-dev.mjs \\
//   --cli /absolute/current/codebase-agent [--artifacts /absolute/disposable/screenshots]
import {
  openThreadMenu,
  releaseSession,
  releaseState,
} from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmod,
  cp,
  mkdir,
  readFile,
  readdir,
  realpath,
  symlink,
  writeFile,
} from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { _electron } from "playwright-core";
import {
  longQuestion,
  navStreamQuestion,
  newFixture,
  receipt,
} from "./fixture.mjs";

const appSource = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const cliFlag = process.argv.indexOf("--cli");
const outFlag = process.argv.indexOf("--artifacts");
assert.equal(process.platform, "darwin", "macOS Dev Electron qualification");
assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "explicit disposable scratch required",
);
assert(
  cliFlag >= 0 && path.isAbsolute(process.argv[cliFlag + 1] ?? ""),
  "absolute current Rust sidecar required",
);
const cli = await realpath(process.argv[cliFlag + 1]);
const artifacts =
  outFlag >= 0 ? path.resolve(process.argv[outFlag + 1]) : undefined;
const electron = require("electron");
const f = await newFixture();
const stage = path.join(f.root, "desktop-app"),
  trace = path.join(f.root, "sidecar-requests.jsonl");
const statePath = path.join(f.userData, "desktop-state-v1.json");
const configPath = path.join(f.home, ".cba", "config.json");
const checks = [],
  faults = [];
let app, page;
const by = (id) => page.getByTestId(id);
const input = () => by("composer-input");
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const settings = () => by("settings-page");
const timeline = () => page.getByLabel("会话记录", { exact: true });
const mark = (name, details = {}) => {
  checks.push(name);
  console.log("PASS", name, JSON.stringify(details));
};
const eventually = async (predicate, description, timeout = 12000) => {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try {
      if (await predicate()) return;
    } catch (error) {
      last = error;
    }
    await sleep(35);
  }
  throw Error("Timed out: " + description, { cause: last });
};
const readState = async () => JSON.parse(await readFile(statePath, "utf8"));
const readTrace = async () =>
  (await readFile(trace, "utf8"))
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
const archiveQuery = (q) => q.op === "archivedTitles";
const archiveQueries = async () => (await readTrace()).filter(archiveQuery);
const screenshot = async (name) => {
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, name + ".png"),
      animations: "disabled",
    });
};
const primary = "Meta+Enter";
const requestCount = (text) => f.seen.filter((q) => q.user === text).length;

async function launch() {
  app = await _electron.launch({
    executablePath: electron,
    args: [
      stage,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow({ timeout: 16000 });
  page.setDefaultTimeout(8000);
  page.on("pageerror", (e) => faults.push(e.message));
  await app.evaluate(({ dialog, BrowserWindow, nativeTheme }, repo) => {
    globalThis.qaSettingsProject = repo;
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [globalThis.qaSettingsProject],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1200, 790);
    nativeTheme.themeSource = "light";
  }, f.repo);
  await page.waitForFunction(() => Boolean(window.cba));
}
async function openProject(directory) {
  await app.evaluate((_electron, repo) => {
    globalThis.qaSettingsProject = repo;
  }, directory);
  await by("project-open").click();
  await nav()
    .getByRole("button", { name: path.basename(directory), exact: true })
    .waitFor();
}
async function openSettings(tab) {
  if (!(await settings().isVisible()))
    await nav().getByRole("button", { name: "设置", exact: true }).click();
  if (tab)
    await settings()
      .locator('[aria-controls="cba-settings-panel-' + tab + '"]')
      .click();
}
async function closeSettings() {
  await by("settings-back").click();
  await settings().waitFor({ state: "hidden" });
}
async function change(id, value) {
  const option = settings().getByTestId(id);
  if (!(await option.isVisible())) {
    const target = await option.evaluate(
      (node) => node.closest('[role="tabpanel"]')?.id,
    );
    assert(target, id + " lies in a settings panel");
    await settings()
      .locator('[aria-controls="' + target + '"]')
      .click();
  }
  await option.selectOption(value);
  assert.equal(await option.inputValue(), value);
}
async function selectOptionOwner(id) {
  const option = settings().getByTestId(id);
  const target = await option.evaluate(
    (node) => node.closest('[role="tabpanel"]')?.id,
  );
  if (target)
    await settings()
      .locator('[aria-controls="' + target + '"]')
      .click();
  return option;
}
async function expectSent(text, key) {
  await input().press(key);
  await eventually(
    () => requestCount(text) === 1,
    "loopback received exact body: " + text,
  );
  await eventually(
    () =>
      input()
        .inputValue()
        .then((raw) => raw === ""),
    "sent draft clears",
  );
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "turn closed",
  );
}
async function expectUnsent(text, key, next) {
  const count = f.seen.length;
  await input().fill(text);
  await input().press(key);
  assert.equal(await input().inputValue(), next);
  await sleep(180);
  assert.equal(f.seen.length, count, "editor-only key emitted a model request");
}
async function transcriptFor(text) {
  const root = path.join(f.home, ".cba", "threads");
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    const dir = path.join(root, shard.name);
    for (const item of await readdir(dir)) {
      if (!item.endsWith(".jsonl")) continue;
      const file = path.join(dir, item);
      const raw = await readFile(file, "utf8");
      if (raw.includes(text))
        return { file, entries: raw.trim().split("\n").map(JSON.parse) };
    }
  }
}
async function durable(text) {
  let found;
  await eventually(
    async () => Boolean((found = await transcriptFor(text))),
    "Rust durable transcript: " + text,
  );
  return found;
}
async function initStage() {
  await mkdir(path.join(stage, "resources", "bin"), { recursive: true });
  if (artifacts) await mkdir(artifacts, { recursive: true });
  for (const folder of ["src", "scripts", "assets", "package.json"])
    await cp(path.join(appSource, folder), path.join(stage, folder), {
      recursive: true,
    });
  await symlink(
    path.join(appSource, "node_modules"),
    path.join(stage, "node_modules"),
    "dir",
  );
  await writeFile(trace, "");
  // Transparently capture only operation, known synthetic project/id and paging.
  // The frame then goes to the original Rust binary; no replies are mocked.
  const observe = path.join(stage, "observe-data.cjs");
  await writeFile(
    observe,
    `const fs=require('node:fs');const {spawnSync}=require('node:child_process');\nconst raw=fs.readFileSync(0);const q=JSON.parse(raw);\nfs.appendFileSync(${JSON.stringify(trace)},JSON.stringify({op:q.op,repo:q.repo,id:q.id,archived:q.archived,offset:q.offset,limit:q.limit})+'\\n');\nconst result=spawnSync(${JSON.stringify(cli)},['desktop-data'],{input:raw,stdio:['pipe','inherit','inherit']});\nprocess.exitCode=result.status??1;\n`,
  );
  const quote = (value) => "'" + value.replace(/'/g, "'\\''") + "'";
  const sidecar = path.join(stage, "resources", "bin", "codebase-agent");
  await writeFile(
    sidecar,
    `#!/bin/sh\nif [ "$1" = desktop-data ]; then exec ${quote(process.execPath)} ${quote(observe)}; fi\nexec ${quote(cli)} "$@"\n`,
  );
  await chmod(sidecar, 0o755);
  const built = spawnSync(
    process.execPath,
    [path.join(stage, "scripts", "build.mjs")],
    { cwd: stage, env: f.env, stdio: "inherit" },
  );
  assert.equal(built.status, 0, built.error?.message);
}

try {
  await initStage();
  await launch();
  await openProject(f.repo);
  await input().waitFor();
  const configBefore = await readFile(configPath, "utf8");
  assert.equal(await input().getAttribute("disabled"), null);
  assert.equal((await archiveQueries()).length, 0);

  await expectUnsent("QA default line", "Shift+Enter", "QA default line\n");
  await page.keyboard.insertText("second line");
  await expectSent("QA default line\nsecond line", "Enter");
  mark(
    "default Enter sends once; Shift+Enter creates an exact multiline textarea and model body",
  );

  await openSettings();
  await change("settings-send-key", "multiline_modifier");
  await closeSettings();
  await input().fill("QA smart can send a single line");
  await expectSent("QA smart can send a single line", "Enter");
  await expectUnsent("QA smart\nmultiline", "Enter", "QA smart\nmultiline\n");
  await page.keyboard.insertText("third line");
  await expectSent("QA smart\nmultiline\nthird line", primary);
  mark(
    "smart Enter submits one line, but preserves multiline until the native modifier sends",
  );

  // CDP creates actual Chromium text composition; these are not OS IME UI events.
  // Record trusted DOM events and require no model send during the IME sequence.
  await input().fill("");
  await input().focus();
  await input().evaluate((el) => {
    window.qaInputEvents = [];
    for (const name of [
      "compositionstart",
      "compositionupdate",
      "compositionend",
      "keydown",
    ])
      el.addEventListener(name, (e) =>
        window.qaInputEvents.push({
          type: e.type,
          trusted: e.isTrusted,
          key: e.key,
          composing: e.isComposing,
          keyCode: e.keyCode,
        }),
      );
  });
  const cdp = await page.context().newCDPSession(page);
  const countBeforeIME = f.seen.length;
  await cdp.send("Input.imeSetComposition", {
    text: "中文输入",
    selectionStart: 4,
    selectionEnd: 4,
  });
  await cdp.send("Input.dispatchKeyEvent", {
    type: "keyDown",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 229,
  });
  await cdp.send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 229,
  });
  await sleep(120);
  const imeEvents = await page.evaluate(() => window.qaInputEvents);
  assert(
    imeEvents.some((e) => e.type === "compositionstart" && e.trusted),
    JSON.stringify(imeEvents),
  );
  assert(
    imeEvents.some(
      (e) =>
        e.type === "keydown" && e.trusted && (e.composing || e.keyCode === 229),
    ),
    JSON.stringify(imeEvents),
  );
  assert.equal(f.seen.length, countBeforeIME);
  await cdp.send("Input.insertText", { text: "中文输入" });
  await cdp.detach();
  assert.equal(await input().inputValue(), "中文输入");
  assert.equal(f.seen.length, countBeforeIME);
  await expectSent("中文输入", "Enter");
  mark(
    "trusted Chromium Chinese composition+Enter does not submit; committed text needs a new Enter",
    { imeEvents },
  );

  await openSettings();
  await change("settings-send-key", "modifier");
  await closeSettings();
  await expectUnsent("QA modifier mode", "Enter", "QA modifier mode\n");
  await page.keyboard.insertText("next line");
  await expectSent("QA modifier mode\nnext line", primary);
  mark(
    "modifier-only mode retains plain Enter as newline and sends with Meta+Enter",
  );

  await by("new-thread").first().click();
  await input().fill(longQuestion);
  await input().press(primary);
  await eventually(
    () => requestCount(longQuestion) === 1,
    "initial gated turn started",
  );
  await by("stop").waitFor();
  const steering = "QA B: steer in the same running turn.";
  const queued = "QA B: queue for a new turn.";
  await by("send").waitFor({ state: "hidden" });
  const stopBeforesteering = await by("stop").boundingBox();
  await input().fill(steering);
  assert.equal(await by("send").getAttribute("aria-label"), "插入指示");
  assert.equal(await by("queue-add").count(), 0);
  assert(
    Math.abs((await by("send").boundingBox()).x - stopBeforesteering.x) < 2,
  );
  await by("send").click();
  await eventually(
    () =>
      input()
        .inputValue()
        .then((x) => !x),
    "steer IPC acknowledged",
  );
  assert.equal(
    requestCount(steering),
    0,
    "stream has not reached a model boundary",
  );
  await openSettings();
  await change("settings-follow-up", "queue");
  await closeSettings();
  await by("send").waitFor({ state: "hidden" });
  const stopBeforequeued = await by("stop").boundingBox();
  await input().fill(queued);
  assert.equal(await by("send").getAttribute("aria-label"), "排到下一轮");
  assert.equal(await by("queue-add").count(), 0);
  assert(Math.abs((await by("send").boundingBox()).x - stopBeforequeued.x) < 2);
  await by("send").click();
  await page
    .getByLabel("待发消息", { exact: true })
    .getByText(queued, { exact: true })
    .waitFor();
  assert.equal(requestCount(queued), 0);
  f.releaseStream();
  await eventually(
    () => requestCount(queued) === 1 && requestCount(steering) === 1,
    "steer and queued body reached distinct loopback requests",
  );
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "queued follow-up fulfilled",
  );
  const records = (await durable(longQuestion)).entries;
  const start = records.find((r) => r.content === longQuestion),
    steered = records.find((r) => r.content === steering),
    next = records.find((r) => r.content === queued);
  assert(
    start && steered && next,
    JSON.stringify(records.map((r) => [r.event, r.turn_id])),
  );
  assert.equal(steered.turn_id, start.turn_id);
  assert.notEqual(next.turn_id, start.turn_id);
  assert.equal(next.thread_id, start.thread_id);
  assert(
    f.seen.findIndex((r) => r.user === steering) <
      f.seen.findIndex((r) => r.user === queued),
  );
  mark(
    "active follow-up preference dispatches to actual Rust steer and armed queue; durable same-turn vs next-turn identity",
    { steerTurn: steered.turn_id, queuedTurn: next.turn_id },
  );

  await input().fill(navStreamQuestion);
  await by("send").click();
  await eventually(
    () => requestCount(navStreamQuestion) === 1,
    "started stop trial",
  );
  await by("send").waitFor({ state: "hidden" });
  const pending = "QA stop: keep this queued message";
  const unsent = "QA stop: keep this draft";
  await input().fill(pending);
  await by("send").click();
  const pendingItems = page.getByLabel("待发消息", { exact: true });
  await pendingItems.getByText(pending, { exact: true }).waitFor();
  await input().fill(unsent);
  assert(await by("send").isEnabled());
  await by("stop").click();
  await by("stop").waitFor({ state: "hidden" });
  await eventually(
    () =>
      input()
        .inputValue()
        .then((value) => value === pending + "\n" + unsent),
    "Queue restored ahead of later typing",
  );
  assert.equal(requestCount(unsent), 0);
  assert.equal(requestCount(pending), 0);
  await pendingItems.waitFor({ state: "hidden" });
  assert(
    (await durable(navStreamQuestion)).entries.some(
      (record) => record.event === "turn_cancelled",
    ),
  );
  await sleep(150);
  assert.equal(
    requestCount(pending),
    0,
    "cancel must not automatically replay Queue",
  );
  await input().fill("");
  mark(
    "Stop restores queued text before the editable draft in order, without implicit resend",
  );

  // A cancelled, command-accepted but unrecorded ordinary Steer is salvaged once.
  await openSettings();
  await change("settings-follow-up", "steer");
  await closeSettings();
  await input().fill(navStreamQuestion);
  await by("send").click();
  await eventually(
    () => requestCount(navStreamQuestion) === 2,
    "second held turn",
  );
  const unrecorded = "QA cancel: exact unrecorded steer  ";
  await input().fill(unrecorded);
  await by("send").click();
  await eventually(
    () =>
      input()
        .inputValue()
        .then((text) => !text),
    "steer command accepted",
  );
  assert.equal(requestCount(unrecorded), 0);
  const laterDraft = "Later typing must stay here.";
  await input().fill(laterDraft);
  await by("stop").click();
  await eventually(
    () => requestCount(unrecorded) === 1,
    "one replacement start for unrecorded ordinary steer",
  );
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "replacement completed",
  );
  assert.equal(await input().inputValue(), laterDraft);
  assert.equal(requestCount(unrecorded), 1);
  const recoveredRecords = (await durable(navStreamQuestion)).entries;
  assert.equal(
    recoveredRecords.filter((entry) => entry.content === unrecorded).length,
    1,
  );
  await input().fill("/wat");
  await by("send").click();
  await page.getByText(/未知命令 \/wat/).waitFor();
  assert.equal(await input().inputValue(), "/wat");
  assert.equal(requestCount("/wat"), 0);
  await input().fill("/us");
  await page
    .getByRole("listbox", { name: "本地命令" })
    .getByRole("option")
    .click();
  assert.equal(await input().inputValue(), "/usage");
  await input().fill("/compact");
  const beforeCompact = (await durable(navStreamQuestion)).entries.filter(
    (entry) =>
      entry.event === "user_message_submitted" ||
      entry.event === "user_message",
  ).length;
  await by("send").click();
  await eventually(
    () =>
      input()
        .inputValue()
        .then((text) => !text),
    "compact command accepted",
  );
  await by("stop").waitFor({ state: "hidden" });
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "manual compact terminal",
  );
  const compactRecords = (await durable(navStreamQuestion)).entries;
  assert(
    compactRecords.some(
      (entry) =>
        entry.event === "turn_started" && entry.task_kind === "compact",
    ),
  );
  assert.equal(
    compactRecords.filter(
      (entry) =>
        entry.event === "user_message_submitted" ||
        entry.event === "user_message",
    ).length,
    beforeCompact,
  );
  assert.equal(requestCount("/compact"), 0);
  await screenshot("a-composer-command-and-compaction");
  mark(
    "cancelled unrecorded Steer salvaged exactly once; local slash candidates/unknown and independent manual compact preserve history",
  );

  await openSettings();
  await change("settings-follow-up", "queue");
  await closeSettings();
  // A typed Compact remains an ordered action between ordinary queued inputs.
  await input().fill(navStreamQuestion);
  await by("send").click();
  await eventually(
    () => requestCount(navStreamQuestion) === 3,
    "third held turn",
  );
  const beforeAction = "QA before queued compaction",
    afterAction = "QA after queued compaction";
  for (const text of [beforeAction, "/compact", afterAction]) {
    await input().fill(text);
    await by("send").click();
    await page
      .getByLabel("待发消息", { exact: true })
      .getByText(text, { exact: true })
      .waitFor();
  }
  f.advanceNavigationStream();
  f.finishNavigationStream();
  await eventually(
    () => requestCount(afterAction) === 1,
    "ordinary queue resumes after typed compact",
  );
  await by("stop").waitFor({ state: "hidden" });
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "ordered queue finished",
  );
  const ordered = (await durable(navStreamQuestion)).entries;
  const beforeIndex = ordered.findIndex(
    (entry) => entry.content === beforeAction,
  );
  const compactIndex = ordered.findIndex(
    (entry, i) =>
      i > beforeIndex &&
      entry.event === "turn_started" &&
      entry.task_kind === "compact",
  );
  const afterIndex = ordered.findIndex(
    (entry) => entry.content === afterAction,
  );
  assert(
    beforeIndex >= 0 && compactIndex > beforeIndex && afterIndex > compactIndex,
  );
  assert.equal(requestCount("/compact"), 0);
  assert.equal(requestCount(beforeAction), 1);
  mark(
    "typed Compact is an ordered independent queued action; ordinary inputs on both sides send once",
  );

  await openSettings("permissions");
  const permissionFacts = by("settings-permission-facts");
  await permissionFacts.waitFor();
  await permissionFacts.getByText("每次需要时询问", { exact: true }).waitFor();
  assert.equal(
    await permissionFacts
      .locator("input,select,textarea,button,[contenteditable=true]")
      .count(),
    0,
    "effective permission facts exposed mutation controls",
  );
  const facts = (await permissionFacts.innerText()).trim();
  assert(facts.length > 16, facts);
  assert.match(facts, /只读/);
  assert.match(facts, /当前会话有效权限/);
  assert.match(facts, /不能从默认值推断/);
  assert.match(facts, /每次需要时询问/);
  assert.equal(
    await readFile(configPath, "utf8"),
    configBefore,
    "UI preferences were written to the Rust config",
  );
  await screenshot("permissions-readonly");
  await page.locator("#cba-settings-tab-workspaces").click();
  const sources = by("settings-config-sources");
  await sources.getByText(configPath, { exact: true }).waitFor();
  await sources.getByText(statePath, { exact: true }).waitFor();
  await sources.getByText("macOS", { exact: true }).waitFor();
  mark(
    "effective permissions shown as read-only facts; no UI preference wrote Rust config",
  );
  const toggle = await selectOptionOwner("settings-context-usage");
  assert.equal(await toggle.isChecked(), true);
  await toggle.uncheck();
  assert.equal(await toggle.isChecked(), false);
  const uiFont = await selectOptionOwner("settings-ui-font");
  const initialFont = await uiFont.inputValue();
  await uiFont.press(
    (await uiFont.getAttribute("type")) === "number" ? "ArrowUp" : "ArrowRight",
  );
  assert.notEqual(await uiFont.inputValue(), initialFont);
  const savedFont = await uiFont.inputValue();
  const codeFont = await selectOptionOwner("settings-code-font");
  const initialCodeFont = await codeFont.inputValue();
  await codeFont.press(
    (await codeFont.getAttribute("type")) === "number"
      ? "ArrowUp"
      : "ArrowRight",
  );
  const savedCodeFont = await codeFont.inputValue();
  assert.notEqual(savedCodeFont, initialCodeFont);
  const preview = page.locator(".cba-settings-font-preview");
  assert.equal(
    await preview.evaluate((el) => getComputedStyle(el).fontSize),
    savedFont + "px",
  );
  assert.equal(
    await preview
      .locator("code")
      .evaluate((el) => getComputedStyle(el).fontSize),
    savedCodeFont + "px",
  );
  if ((await uiFont.getAttribute("type")) === "number") {
    // Invalid transient text is not a preference. A blur restores the valid value.
    await uiFont.fill("");
    assert.equal(await uiFont.inputValue(), "");
    await codeFont.focus();
    assert.equal(await uiFont.inputValue(), savedFont);
    await codeFont.fill("1000");
    assert.equal(await codeFont.inputValue(), "1000");
    await uiFont.focus();
    assert.equal(await codeFont.inputValue(), savedCodeFont);
    await eventually(async () => {
      const { ui } = await readState();
      return (
        ui.uiFontSize === Number(savedFont) &&
        ui.codeFontSize === Number(savedCodeFont)
      );
    }, "only valid font sizes persisted in the desktop UI state");
  }
  await screenshot("desktop-preferences");
  await closeSettings();
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  // Release first stops the live peer, then reloads its read-only timeline.
  // Wait until the existing UI has completed that handoff before archiving.
  await input().fill("QA unsent archive handoff sentinel");
  await eventually(
    () => by("send").isEnabled(),
    "released writer and history handoff settled",
  );
  await input().fill("");
  await openThreadMenu(page);
  await page.getByRole("menuitem", { name: "归档会话", exact: true }).click();
  await eventually(
    async () =>
      (await readTrace()).some(
        (q) => q.op === "archive" && q.id === start.thread_id,
      ),
    "real archive mutation",
  );
  await by("thread-" + start.thread_id).waitFor({ state: "hidden" });
  await by("catalog-notice")
    .filter({ hasText: /设置.*已归档会话/ })
    .waitFor();
  await by("new-thread").first().click();
  await openProject(f.worktree);
  await eventually(
    async () => (await readState()).projects.length === 2,
    "two known projects persisted",
  );
  assert.equal(
    (await archiveQueries()).length,
    0,
    "archive list read before explicitly opening Archives",
  );
  await app.close();
  app = undefined;
  await launch();
  await openSettings();
  assert.equal(
    await (await selectOptionOwner("settings-send-key")).inputValue(),
    "modifier",
  );
  assert.equal(
    await (await selectOptionOwner("settings-follow-up")).inputValue(),
    "queue",
  );
  assert.equal(
    await (await selectOptionOwner("settings-context-usage")).isChecked(),
    false,
  );
  assert.equal(
    await (await selectOptionOwner("settings-ui-font")).inputValue(),
    savedFont,
  );
  assert.equal(
    await (await selectOptionOwner("settings-code-font")).inputValue(),
    savedCodeFont,
  );
  mark(
    "send/follow-up/context/font preferences roundtrip through real app shutdown/restart",
    { font: savedFont, codeFont: savedCodeFont },
  );
  await closeSettings();
  await input().waitFor();
  await expectUnsent("QA persisted mode", "Enter", "QA persisted mode\n");
  await input().fill("");
  await openSettings("archives");
  const selector = by("settings-archive-project");
  await selector.waitFor();
  assert.equal(
    await selector.inputValue(),
    "",
    "all registered workspaces by default",
  );
  const list = by("settings-archive-list");
  await list.getByTestId("settings-archive-open").first().waitFor();
  await eventually(
    async () => new Set((await archiveQueries()).map((q) => q.repo)).size === 2,
    "opening Archives immediately reads metadata from both known workspaces",
  );
  const projectId = (await readState()).projects.find(
    (p) => p.path === f.repo,
  )?.id;
  assert(projectId, "expected primary project is known to Desktop registry");
  const startFilter = (await archiveQueries()).length;
  await selector.selectOption(projectId);
  await list.getByTestId("settings-archive-open").first().waitFor();
  let scoped = (await archiveQueries()).slice(startFilter);
  assert(scoped.length > 0);
  assert(
    scoped.every((q) => q.repo === f.repo && q.limit >= 1 && q.limit <= 60),
  );
  const visibleArchives = await list.innerText();
  await screenshot("archives-selected-project");
  await list.getByTestId("settings-archive-open").first().click();
  await settings().waitFor({ state: "hidden" });
  await timeline().getByText(longQuestion, { exact: true }).waitFor();
  assert.equal(await input().isDisabled(), true);
  await openSettings("archives");
  if ((await selector.inputValue()) !== projectId)
    await selector.selectOption(projectId);
  await list.getByTestId("settings-archive-restore").first().click();
  await eventually(
    async () =>
      (await readTrace()).some(
        (q) =>
          q.op === "restore" && q.id === start.thread_id && q.repo === f.repo,
      ),
    "Rust restore is scoped to exact recorded thread",
  );
  await list
    .getByTestId("settings-archive-restore")
    .first()
    .waitFor({ state: "hidden" });
  scoped = await archiveQueries();
  assert(scoped.every((q) => q.repo === f.repo || q.repo === f.worktree));
  mark(
    "central Archives loads known-workspace metadata, filters one workspace, opens read-only and restores the exact Rust thread",
    { visibleArchives, scopedArchiveQueries: scoped.length },
  );
  assert.deepEqual(f.errors, []);
  assert.deepEqual(faults, []);
  console.log(
    JSON.stringify({
      checks,
      platform: process.platform,
      realElectron: true,
      realRust: true,
      syntheticLoopbackModel: true,
      systemImeUi: false,
    }),
  );
} catch (error) {
  if (page && artifacts) await screenshot("failure").catch(() => {});
  console.error("Completed checks:", checks);
  console.error("Renderer faults:", faults);
  console.error(
    "Sidecar tail:",
    await readTrace()
      .then((r) => r.slice(-15))
      .catch(() => []),
  );
  console.error("Model trace:", f.seen);
  throw error;
} finally {
  f.releaseStream();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
