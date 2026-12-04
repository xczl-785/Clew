// Native Electron, matching Rust, two simultaneous auxiliary title jobs.
// No accounts, external addresses, or actual workspace data are used.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { openThreadMenu } from "./thread-menu.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const invalidTurn = "QA first ordinary attempt fails";
const taskA = "QA successful question A";
const taskB = "QA independent question B";
const taskC = "QA no useful generated title";
const generatedA = "核对自动标题 A";
const manualB = "人工标题 B";
const generatedB = "迟到自动标题 B";
const answer = (text) => "QA visible answer for " + text;
const pending = new Map();
const ready = new Map();
const result = new Map([
  [taskA, generatedA],
  [taskB, generatedB],
]);
for (const task of result.keys())
  pending.set(task, new Promise((resolve) => ready.set(task, resolve)));
const f = await newFixture({
  scriptTurn: ({ user, emit }) => {
    if (user === invalidTurn) {
      // A real invalid-response failure, not a successful empty reply.
      emit({ role: "assistant", content: "QA malformed stream" });
      return true;
    }
    emit({ role: "assistant", content: answer(user) }, "stop");
    return true;
  },
  scriptTitle: async ({ body, msgs, user, emit }) => {
    assert((body.tools ?? []).length === 0, "no tool schema in title request");
    const excerpt = JSON.parse(user);
    assert.deepEqual(Object.keys(excerpt).sort(), ["assistant", "user"]);
    assert.equal(excerpt.assistant, answer(excerpt.user));
    assert.equal(
      msgs.filter((m) => m.role !== "system" && m.role !== "developer").length,
      1,
    );
    await pending.get(excerpt.user);
    emit(
      {
        role: "assistant",
        content: result.has(excerpt.user)
          ? JSON.stringify({ title: result.get(excerpt.user) })
          : "QA invalid title payload",
      },
      "stop",
    );
    return true;
  },
});
let app, page;
const faults = [];
const shots = process.env.CBA_QA_TITLE_OUTPUT;
const by = (id) => page.getByTestId(id);
const thread = (row) => by("thread-" + row.id);
const timeline = () => page.getByLabel("会话记录", { exact: true });
const header = (title) =>
  page
    .locator(".thread-head")
    .getByRole("heading", { name: title, exact: true });
const countTitle = (prompt) =>
  f.titleSeen.filter(({ user }) => JSON.parse(user).user === prompt).length;
const read = () =>
  JSON.parse(
    execFileSync(
      path.join(desktop, "resources/bin/codebase-agent"),
      ["desktop-data"],
      {
        cwd: f.repo,
        env: f.env,
        input: JSON.stringify({ op: "list", repo: f.repo, limit: 60 }) + "\n",
        encoding: "utf8",
      },
    ),
  ).threads;
async function until(predicate, label, timeout = 10000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const value = await predicate();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 35));
  }
  throw Error(label);
}
async function open() {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [desktop, "--user-data-dir=" + f.userData],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => faults.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { root, profile }) => {
      if (app.getPath("userData") !== profile) throw Error("isolated QA only");
      BrowserWindow.getAllWindows()[0].setContentSize(1180, 780);
      dialog.showOpenDialog = async () => ({
        filePaths: [root],
        canceled: false,
      });
    },
    { root: f.repo, profile: f.userData },
  );
}
async function send(text) {
  await by("composer-input").fill(text);
  await by("send").click();
}
async function finished(text) {
  await timeline().getByText(answer(text), { exact: true }).waitFor();
  await by("stop").waitFor({ state: "hidden" });
}
async function rename(text) {
  await openThreadMenu(page);
  await page.getByRole("menuitem", { name: "重命名", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "重命名会话" });
  await dialog.getByRole("textbox").fill(text);
  await dialog.getByRole("button", { name: "保存名称", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
}
try {
  await open();
  await page.evaluate(() => {
    window.qaTitleEvents = [];
    window.cba.onFrame(({ frame }) => {
      if (frame.event)
        window.qaTitleEvents.push(
          frame.event.type === "turn_result"
            ? "turn_result:" + frame.event.outcome
            : frame.event.type,
        );
    });
  });
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await send(invalidTurn);
  await page.waitForFunction(() =>
    window.qaTitleEvents.includes("turn_result:failed"),
  );
  await by("stop").waitFor({ state: "hidden" });
  assert.equal(f.titleSeen.length, 0, "failed turns never request a title");
  const a = await until(
    () => read().find((row) => row.title === invalidTurn),
    "failed run was not recorded in thread A",
  );
  await send(taskA);
  await finished(taskA);
  await until(
    () => countTitle(taskA) === 1,
    "first successful GUI turn did not request a title",
    6000,
  );
  assert.notEqual(read().find((row) => row.id === a.id).title, generatedA);

  // Success is usable before auxiliary completion. Other user turns can run.
  await by("new-thread").click();
  await send(taskB);
  await finished(taskB);
  await until(
    () => countTitle(taskB) === 1,
    "independent thread B did not start its own title request",
  );
  const b = read().find((row) => row.title === taskB);
  assert(b);
  ready.get(taskA)();
  await until(
    () => read().some((row) => row.id === a.id && row.title === generatedA),
    "Rust did not commit title A",
  );
  await thread(a).getByText(generatedA, { exact: true }).waitFor();
  await header(taskB).waitFor();
  if (shots) {
    await mkdir(shots, { recursive: true });
    await page.screenshot({
      path: path.join(shots, "auto-title-background.png"),
    });
  }
  await thread(a).click();
  await header(generatedA).waitFor();
  const next = "QA second successful turn must not retitle";
  await send(next);
  await finished(next);
  assert.equal(countTitle(next), 0);
  assert.equal(countTitle(taskA), 1);
  await thread(b).click();
  await rename(manualB);
  await header(manualB).waitFor();
  ready.get(taskB)();
  console.log(
    "PASS first success after failure, independent jobs and manual rename supersession",
  );

  await by("new-thread").click();
  await send(taskC);
  await finished(taskC);
  await until(
    () => countTitle(taskC) === 1,
    "invalid-result fixture did not run",
  );
  await header(taskC).waitFor();
  const secondC = "QA secondary text after invalid auxiliary result";
  await send(secondC);
  await finished(secondC);
  assert.equal(countTitle(secondC), 0);
  assert.equal(countTitle(taskC), 1);
  assert.equal(f.titleSeen.length, 3);
  assert.equal(read().find((row) => row.id === b.id).title, manualB);

  await app.close();
  app = undefined;
  await open();
  await thread(a).getByText(generatedA, { exact: true }).waitFor();
  await thread(b).getByText(manualB, { exact: true }).waitFor();
  await thread(a).click();
  await header(generatedA).waitFor();
  assert.equal(f.titleSeen.length, 3);
  assert.deepEqual(faults, []);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS invalid result keeps fallback, no retry, cold reopen uses original IDs/title metadata",
  );
} catch (e) {
  console.error("Synthetic title test:", {
    events: await page?.evaluate(() => window.qaTitleEvents).catch(() => []),
    modelRequests: f.seen.map((request) => request.user),
    auxiliaryRequests: f.titleSeen.length,
    visible: (
      (await page
        ?.locator("body")
        .innerText()
        .catch(() => "")) ?? ""
    ).slice(-1800),
  });
  throw e;
} finally {
  for (const release of ready.values()) release();
  if (app) await app.close();
  await f.clean();
}
