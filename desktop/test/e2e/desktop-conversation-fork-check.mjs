// Real Electron + matching Rust, synthetic local model only. No user profile.
import assert from "node:assert/strict";
import {
  appendFile,
  mkdir,
  readdir,
  readFile,
  writeFile,
  unlink,
} from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  newFixture,
  seedSearchTranscript,
  navHistoryId,
  navHistoryTitle,
} from "./fixture.mjs";
const desktop =
  process.env.CLEW_QA_DESKTOP ??
  fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const artifacts = process.env.CLEW_QA_ARTIFACTS;
if (artifacts) await mkdir(artifacts, { recursive: true });
const first = "Fork QA first completed question",
  second = "Fork QA later excluded question",
  held = "Fork QA active excluded question";
let release;
const gate = new Promise((r) => {
  release = r;
});
const requests = [];
const f = await newFixture({
  async scriptTurn({ user, emit, body }) {
    requests.push(body);
    if (user === held) {
      emit({ content: "Active source is still working." });
      await gate;
    }
    emit({ content: `Answer: ${user}` }, "stop");
    return true;
  },
});
let app;
try {
  const launch = async () => {
    app = await _electron.launch({
      executablePath: require("electron"),
      args: [desktop, `--user-data-dir=${f.userData}`],
      cwd: f.repo,
      env: f.env,
    });
    const p = await app.firstWindow();
    p.setDefaultTimeout(15000);
    await app.evaluate(
      ({ app, BrowserWindow, dialog }, { profile, repo }) => {
        assertProfile();
        function assertProfile() {
          if (app.getPath("userData") !== profile)
            throw Error("isolated fixture only");
        }
        BrowserWindow.getAllWindows()[0].setContentSize(1180, 820);
        dialog.showOpenDialog = async () => ({
          canceled: false,
          filePaths: [repo],
        });
      },
      { profile: f.userData, repo: f.repo },
    );
    return p;
  };
  let page = await launch();
  let sourceId;
  const row = (text) =>
    sourceId && text === first
      ? page.getByTestId("thread-" + sourceId)
      : page.locator(".thread-row").filter({ hasText: text });
  const send = async (text) => {
    await page.getByTestId("composer-input").fill(text);
    await page.getByTestId("send").click();
  };
  const done = async (text) => {
    await page
      .getByText(`Answer: ${text}`, { exact: text !== held })
      .last()
      .waitFor();
    await page.getByTestId("stop").waitFor({ state: "detached" });
  };
  const menu = async (text, action) => {
    await row(text).click({ button: "right" });
    await page
      .getByRole("menu", { name: "会话操作" })
      .getByRole("menuitem", { name: action, exact: true })
      .click();
  };
  await page.getByTestId("project-open").click();
  await send(first);
  await done(first);
  await row(first).waitFor();
  sourceId = (await row(first).getAttribute("data-testid")).slice(7);
  const projectId = await page.evaluate(
    async () => (await window.clew.projects())[0].id,
  );
  const threadRoot = path.join(f.home, ".clew", "threads");
  const shard = (await readdir(threadRoot)).find((x) => !x.startsWith("."));
  const sourcePath = path.join(threadRoot, shard, sourceId + ".jsonl");
  const original = await readFile(sourcePath);
  const calls = f.seen.length;
  await menu(first, "分叉会话");
  await page.getByTestId("fork-origin").waitFor();
  assert.equal(f.seen.length, calls, "fork itself makes no model request");
  assert.deepEqual(
    await readFile(sourcePath),
    original,
    "source untouched by fork",
  );
  assert.equal(await page.getByTestId("composer-input").inputValue(), "");
  const firstFork = await page
    .locator(".thread-row[aria-current=page]")
    .getAttribute("data-testid");
  assert(firstFork?.startsWith("thread-fork-"));
  if (artifacts)
    await page.screenshot({ path: path.join(artifacts, "fork-latest.png") });
  await page.getByRole("button", { name: "打开原会话", exact: true }).click();
  await row(first).and(page.locator("[aria-current=page]")).waitFor();
  await send(second);
  await done(second);
  await send(held);
  await page.getByTestId("stop").waitFor();
  await menu(first, "分叉会话");
  await page.getByTestId("fork-dialog").getByRole("alert").waitFor();
  assert.match(await page.getByTestId("fork-dialog").innerText(), /仍在运行/);
  await page
    .getByTestId("fork-dialog")
    .getByRole("button", { name: "选择历史轮", exact: true })
    .click();
  await page
    .getByTestId("fork-point")
    .locator("option")
    .nth(2)
    .waitFor({ state: "attached" });
  const points = await page.evaluate(
    async ({ projectId, sourceId }) =>
      window.clew.forkChoices(projectId, sourceId),
    { projectId, sourceId },
  );
  assert(points.active);
  assert.equal(points.points.length, 2);
  const earliest = Math.min(...points.points.map((p) => p.sequence));
  await page.getByTestId("fork-point").selectOption(String(earliest));
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "fork-history-picker.png"),
    });
  await page.getByTestId("fork-submit").click();
  await page.getByTestId("fork-dialog").waitFor({ state: "detached" });
  await page.getByTestId("fork-origin").waitFor();
  assert.equal(
    await page.getByText(second, { exact: true }).count(),
    0,
    "later history not copied",
  );
  assert.equal(
    await page.getByText(held, { exact: true }).count(),
    0,
    "active input not copied",
  );
  await page.getByText(`Answer: ${first}`, { exact: true }).waitFor();
  const historyFork = (
    await page
      .locator(".thread-row[aria-current=page]")
      .getAttribute("data-testid")
  ).slice(7);
  // Explicit identical identity returns the same target through the real host/Rust path.
  const op = "51d67eb8-180a-42d1-84ee-4a628999a187";
  const same = await page.evaluate(
    async ({ projectId, sourceId, op, earliest }) => {
      const a = await window.clew.forkThread(projectId, sourceId, op, earliest);
      const b = await window.clew.forkThread(projectId, sourceId, op, earliest);
      return [a, b];
    },
    { projectId, sourceId, op, earliest },
  );
  assert.deepEqual(same[0], same[1]);
  await page.getByRole("button", { name: "打开原会话", exact: true }).click();
  await row(first).and(page.locator("[aria-current=page]")).waitFor();
  await page.getByTestId("stop").waitFor(); // Source writer/active task retained.
  await page.getByTestId("stop").click();
  await page.getByTestId("stop").waitFor({ state: "detached" });
  await page.getByText("已停止", { exact: true }).last().waitFor();
  release();
  await app.close();
  app = undefined;
  page = await launch();
  await page.locator(`[data-testid="thread-${historyFork}"]`).waitFor();
  await page.locator(`[data-testid="thread-${historyFork}"]`).click();
  await page.getByTestId("fork-origin").waitFor();
  await page.getByText(`Answer: ${first}`, { exact: true }).waitFor();
  assert.equal(
    await page.getByText(`Answer: ${second}`, { exact: true }).count(),
    0,
  );
  await page
    .getByTestId("thread-" + historyFork)
    .and(page.locator("[aria-current=page]"))
    .waitFor();
  await send("Fork QA independent continuation");
  await done("Fork QA independent continuation");
  const body = requests.at(-1);
  assert(!JSON.stringify(body).includes(second));
  assert(JSON.stringify(body).includes(first));
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "fork-restored-continued.png"),
    });
  // Cold recovery fixture: a real successful fork whose UI receipt was lost.
  // Stop this isolated application before updating only its synthetic UI state;
  // a live renderer deliberately flushes its own state during pagehide.
  await app.close();
  app = undefined;
  const uiFile = path.join(f.userData, "desktop-state-v1.json");
  const saved = JSON.parse(await readFile(uiFile, "utf8"));
  saved.ui.pendingForks = [
    { projectId, threadId: sourceId, operationId: op, cutoff: earliest },
  ];
  await writeFile(uiFile, JSON.stringify(saved));
  const forkFiles = async () =>
    (await readdir(path.join(threadRoot, shard)))
      .filter((name) => /^fork-.*\.jsonl$/.test(name))
      .sort();
  const forksBeforeRetry = await forkFiles();
  const retriedPath = path.join(threadRoot, shard, "fork-" + op + ".jsonl");
  const retriedBefore = await readFile(retriedPath);
  const sourceBeforeRetry = await readFile(sourcePath);
  const modelRequestsBeforeRetry = f.seen.length;
  page = await launch();
  await row(first).click();
  const firstReply = page
    .locator("[data-transcript-entry]")
    .filter({ has: page.getByText(`Answer: ${first}`, { exact: true }) });
  await firstReply
    .getByRole("button", { name: "从此回复分叉", exact: true })
    .click();
  await page.getByTestId("fork-dialog").waitFor({ state: "detached" });
  await page.getByTestId("fork-origin").waitFor();
  await page
    .getByTestId("thread-fork-" + op)
    .and(page.locator("[aria-current=page]"))
    .waitFor();
  assert.equal(
    (await page.evaluate(() => window.clew.readUI())).pendingForks?.length || 0,
    0,
  );
  assert.deepEqual(await forkFiles(), forksBeforeRetry, "no duplicate fork");
  assert.deepEqual(
    await readFile(retriedPath),
    retriedBefore,
    "same fork bytes",
  );
  assert.deepEqual(
    await readFile(sourcePath),
    sourceBeforeRetry,
    "source unchanged",
  );
  assert.equal(
    f.seen.length,
    modelRequestsBeforeRetry,
    "retry does not sample",
  );
  console.log(
    "PASS cold lost-receipt recovery via the same reply and operation",
  );

  const header = JSON.parse(original.toString().split("\n")[0]);
  await seedSearchTranscript(f, shard, header);
  const navHistoryPath = path.join(threadRoot, shard, navHistoryId + ".jsonl");
  await writeFile(navHistoryPath + ".lock", "", { flag: "wx" });
  // A partially written tail still exposes 70 completed turns. Latest must
  // not guess whether the partial tail belongs to another committed turn.
  await appendFile(navHistoryPath, '{"sequence":');
  await page.reload();
  await page.getByTestId("thread-" + navHistoryId).waitFor();
  await page.getByTestId("thread-" + navHistoryId).click();
  await page.getByTestId("thread-history-more").waitFor();
  const hist = await page.evaluate(
    ({ projectId, id }) => window.clew.history(projectId, id, undefined, 60),
    { projectId, id: navHistoryId },
  );
  assert(hist.before !== null);
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(692, 800),
  );
  const toggle = page.getByRole("button", { name: "切换侧栏", exact: true });
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  const menuButton = page
    .getByTestId("thread-" + navHistoryId)
    .locator("..")
    .locator(".nav-thread-more");
  await menuButton.focus();
  await page.keyboard.press("Enter");
  const forkItem = page.getByRole("menuitem", {
    name: "分叉会话",
    exact: true,
  });
  await forkItem.focus();
  await page.keyboard.press("Enter");
  const chooseHistory = page
    .getByTestId("fork-dialog")
    .getByRole("button", { name: "选择历史轮", exact: true });
  await chooseHistory.focus();
  await page.keyboard.press("Enter");
  await page
    .getByTestId("fork-point")
    .locator("option")
    .nth(70)
    .waitFor({ state: "attached" });
  assert.equal(
    await page.getByTestId("fork-point").locator("option").count(),
    71,
  );
  assert.match(
    await page.getByTestId("fork-point").locator("option").last().textContent(),
    /^#1 ·/,
  );
  await page.getByTestId("fork-point").focus();
  assert(
    await page
      .getByTestId("fork-point")
      .evaluate((el) => el === document.activeElement),
  );
  // Native select key maps are OS-owned; the inclusive oldest boundary is
  // selected through Chromium's supported selectOption, not an invented End map.
  await page
    .getByTestId("fork-point")
    .selectOption(
      await page
        .getByTestId("fork-point")
        .locator("option")
        .last()
        .getAttribute("value"),
    );
  const selected = await page.getByTestId("fork-point").inputValue();
  assert.equal(
    selected,
    await page
      .getByTestId("fork-point")
      .locator("option")
      .last()
      .getAttribute("value"),
  );
  const rect = await page
    .getByTestId("fork-dialog")
    .evaluate((el) => ({ width: el.clientWidth, scroll: el.scrollWidth }));
  assert(rect.scroll <= rect.width + 1, "narrow dialog must not overflow");
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "fork-narrow-keyboard-history.png"),
    });
  await page.getByTestId("fork-submit").focus();
  await page.keyboard.press("Enter");
  await page.getByTestId("fork-dialog").waitFor({ state: "detached" });
  await page.getByTestId("fork-origin").waitFor();
  await page.getByText(navHistoryTitle, { exact: true }).last().waitFor();
  assert.equal(
    await page.getByText("Historic question 70", { exact: true }).count(),
    0,
  );
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "fork-narrow-origin.png"),
    });

  console.log("PASS narrow keyboard fork keeps all 70 completed choices");

  // The synthetic source is gone; the derivative remains readable and selected.
  const selectedBeforeMissing = await page.locator(".thread-head").innerText();
  await unlink(navHistoryPath);
  await page.getByRole("button", { name: "打开原会话", exact: true }).click();
  await page.getByTestId("fork-origin").getByRole("status").waitFor();
  assert.equal(
    await page.locator(".thread-head").innerText(),
    selectedBeforeMissing,
  );
  assert.match(await page.getByTestId("fork-origin").innerText(), /不可打开/);
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "fork-missing-source.png"),
    });
  console.log(
    JSON.stringify({
      passed: true,
      sourceId,
      historyFork,
      mac: process.platform === "darwin",
      realRust: true,
      controlledModel: true,
    }),
  );
} finally {
  release();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
