// Actual Electron + same-build Rust with isolated model, repository and browser pages.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { writeFile } from "node:fs/promises";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
const desktop = fileURLToPath(new URL("../..", import.meta.url));
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
const guest = createServer(async (req, res) => {
  if (req.url === "/next") await delay(150);
  if (req.url === "/failed") {
    req.socket.destroy();
    return;
  }
  res.setHeader("Content-Type", "text/html");
  res.end(
    req.url === "/next"
      ? "<title>Next page</title><h1>Document B</h1><button>New document button</button>"
      : '<title>First page</title><h1>Document A</h1><a href="/next">Next document</a>',
  );
});
await new Promise((r) => guest.listen(0, "127.0.0.1", r));
const origin = `http://127.0.0.1:${guest.address().port}`;
const cases = new Map();
let app, page, failure;
const issues = [];
const open = (args) => ({ name: "open_in_cba", args });
const control = (args) => ({ name: "workspace_control", args });
const browser = (args) => ({ name: "browser_control", args });
const by = (id) => page.getByTestId(id);
const composer = () => by("composer-input");
function add(name, steps) {
  cases.set(name, { steps, outcomes: [], index: 0 });
  return name;
}
const file = add("QA V1 files and diff", [
  async () => {
    await composer().focus();
    return open({ kind: "file", path: "review.txt", line: 1 });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "opened");
    assert.equal(r.panel_visible, false);
    assert(r.tab_id);
    ctx.file = r.tab_id;
    return control({ action: "activate", tab_id: r.tab_id });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "activated");
    assert.equal(r.panel_visible, true);
    assert.equal(r.selected_tab_id, ctx.file);
    assert(await composer().evaluate((el) => el === document.activeElement));
    await delay(150);
    return control({ action: "query" });
  },
  (ctx) => {
    assert.equal(
      ctx.outcomes.at(-1).tabs.find((t) => t.tab_id === ctx.file).content_state,
      "ready",
    );
    return open({ kind: "changes" });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.selected_tab_id, ctx.file);
    ctx.diff = r.tab_id;
    return open({
      kind: "file",
      path: "review.txt",
      line: 2,
      presentation: "show",
    });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.reused, true);
    assert.equal(r.tab_id, ctx.file);
    await page.locator('[data-source-line="2"]').waitFor();
    assert.equal(
      await page.locator('[data-source-line="2"]').textContent(),
      "Second source line.",
    );
    return control({ action: "close", tab_id: ctx.diff });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "closed");
    return control({ action: "activate", tab_id: "not-a-real-tab" });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "unknown_tab");
    return control({ action: "query" });
  },
]);
const web = add("QA V1 browser " + origin, [
  () => open({ kind: "web", url: origin + "/first" }),
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "opened");
    ctx.web = r.tab_id;
    assert.equal(r.selected_tab_id, cases.get(file).file);
    await delay(300);
    return control({ action: "query" });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    const t = r.tabs.find((t) => t.tab_id === ctx.web);
    assert.equal(t.content_state, "ready");
    assert.equal(t.operable, true);
    return browser({ action: "observe", tab: ctx.web });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "observed");
    ctx.oldRef = r.controls.find((c) => c.label === "Next document").reference;
    return browser({ action: "click", reference: ctx.oldRef });
  },
  async (ctx) => {
    assert(
      ["action_issued", "action_outcome_unknown"].includes(
        ctx.outcomes.at(-1).status,
      ),
    );
    await delay(300);
    return control({ action: "query" });
  },
  (ctx) => {
    const t = ctx.outcomes.at(-1).tabs.find((t) => t.tab_id === ctx.web);
    assert(t);
    assert.equal(t.content_state, "ready");
    assert.equal(t.operable, true);
    return browser({ action: "list" });
  },
  (ctx) => {
    assert(ctx.outcomes.at(-1).tabs.some((t) => t.tab === ctx.web));
    return browser({ action: "observe", tab: ctx.web });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "observed");
    return browser({ action: "click", reference: ctx.oldRef });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "stale_reference");
    return open({
      kind: "web",
      url: origin + "/next",
      presentation: "background",
    });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.reused, true);
    assert.equal(r.selected_tab_id, cases.get(file).file);
    return open({ kind: "web", url: origin + "/next", presentation: "show" });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.reused, true);
    assert.equal(r.selected_tab_id, ctx.web);
    assert.equal(r.panel_visible, true);
    return browser({ action: "observe", tab: ctx.web });
  },
  async (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "observed");
    await by("right-workspace")
      .getByRole("button", { name: "刷新网页", exact: true })
      .click();
    await delay(300);
    return browser({ action: "list" });
  },
  (ctx) => {
    assert(ctx.outcomes.at(-1).tabs.some((t) => t.tab === ctx.web));
    return browser({ action: "observe", tab: ctx.web });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "observed");
    return control({ action: "close", tab_id: ctx.web });
  },
]);
const failed = add("QA V1 failed browser " + origin, [
  () => open({ kind: "web", url: origin + "/failed" }),
  async (ctx) => {
    ctx.web = ctx.outcomes.at(-1).tab_id;
    await delay(300);
    return control({ action: "query" });
  },
  (ctx) => {
    const t = ctx.outcomes.at(-1).tabs.find((t) => t.tab_id === ctx.web);
    assert(t);
    assert.equal(t.content_state, "failed");
    assert.equal(t.operable, false);
    return browser({ action: "list" });
  },
  (ctx) => {
    assert(!ctx.outcomes.at(-1).tabs.some((t) => t.tab === ctx.web));
    return control({ action: "close", tab_id: ctx.web });
  },
]);
const settingsCase = add("QA V1 settings blocker", [
  async () => {
    await by("settings").click();
    await by("settings-page").waitFor();
    return open({ kind: "changes", presentation: "show" });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    ctx.diff = r.tab_id;
    assert.equal(r.panel_visible, false);
    assert.equal(r.presentation_reason, "workbench_obscured");
    assert.equal(r.selected_tab_id, cases.get(file).file);
    return control({ action: "activate", tab_id: ctx.diff });
  },
  async (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "not_presented");
    await page.keyboard.press("Escape");
    await by("settings-page").waitFor({ state: "hidden" });
    return control({ action: "close", tab_id: ctx.diff });
  },
]);
const terminal = add("QA V1 terminal metadata only", [
  () => control({ action: "query" }),
  (ctx) => {
    const t = ctx.outcomes.at(-1).tabs.find((t) => t.kind === "terminal");
    assert(t);
    assert.equal(t.can_close, false);
    ctx.terminal = t.tab_id;
    return control({ action: "activate", tab_id: t.tab_id });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "unsupported_tab");
    return control({ action: "close", tab_id: ctx.terminal });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "unsupported_tab");
    return control({ action: "query" });
  },
]);
const background = add("QA V1 background source", [
  async () => {
    await by("new-thread").first().click();
    await composer().fill("KEEP BACKGROUND DRAFT");
    return open({ kind: "changes", presentation: "show" });
  },
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    ctx.diff = r.tab_id;
    assert.equal(r.panel_visible, false);
    assert.equal(r.presentation_reason, "background_conversation");
    assert.equal(r.selected_tab_id, cases.get(file).file);
    return control({ action: "query" });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).panel_visible, false);
    return control({ action: "close", tab_id: ctx.diff });
  },
  async () => {
    assert.equal(await composer().inputValue(), "KEEP BACKGROUND DRAFT");
    await page.locator(".thread-row").filter({ hasText: file }).first().click();
    return control({ action: "query" });
  },
]);
const narrow = add("QA V1 narrow show", [
  () => open({ kind: "file", path: "review.txt", presentation: "show" }),
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).panel_visible, false);
    assert.equal(ctx.outcomes.at(-1).reused, true);
    return control({ action: "query" });
  },
]);
const absent = add("QA V1 other conversation", [
  () => control({ action: "query" }),
  (ctx) => {
    assert.deepEqual(ctx.outcomes.at(-1).tabs, []);
    return control({ action: "activate", tab_id: cases.get(file).file });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "unknown_tab");
    return control({ action: "query" });
  },
]);
const last = add("QA V1 last close", [
  () => control({ action: "close", tab_id: cases.get(file).file }),
  (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "closed");
    assert.equal(r.panel_visible, false);
    assert.equal(r.selected_tab_id, null);
    assert.equal(r.tabs.length, 0);
    return open({ kind: "file", path: "review.txt" });
  },
  (ctx) => {
    ctx.newId = ctx.outcomes.at(-1).tab_id;
    assert.notEqual(ctx.newId, cases.get(file).file);
    return control({ action: "close", tab_id: cases.get(file).file });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "unknown_tab");
    assert(ctx.outcomes.at(-1).tabs.some((t) => t.tab_id === ctx.newId));
    return control({ action: "close", tab_id: ctx.newId });
  },
]);
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const ctx = cases.get(user);
    if (!ctx) return false;
    try {
      assert(
        (body.tools ?? []).some(
          (t) => t.function?.name === "workspace_control",
        ),
      );
      if (toolReply) {
        ctx.outcomes.push(JSON.parse(msgs.at(-1).content));
        console.log(
          "RECEIPT",
          user,
          ctx.index,
          JSON.stringify(ctx.outcomes.at(-1)),
        );
      }
      if (ctx.index >= ctx.steps.length) {
        emit({ content: "Completed " + user }, "stop");
        return true;
      }
      const step = ctx.steps[ctx.index++];
      const cmd = await step(ctx);
      emit(
        {
          tool_calls: [
            {
              index: 0,
              id: "v1-" + ctx.index,
              type: "function",
              function: { name: cmd.name, arguments: JSON.stringify(cmd.args) },
            },
          ],
        },
        "tool_calls",
      );
    } catch (e) {
      failure = e;
      console.error(e);
      emit({ content: "FAILED " + user + " " + e.message }, "stop");
    }
    return true;
  },
});
try {
  await writeFile(
    path.join(f.repo, "review.txt"),
    "First source line.\nSecond source line.\n",
  );
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  page.on("pageerror", (e) => issues.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      assertIsolated();
      function assertIsolated() {
        if (app.getPath("userData") !== f.userData) throw Error("Not isolated");
      }
      const w = BrowserWindow.getAllWindows()[0];
      w.setContentSize(1320, 840);
      w.show();
      w.focus();
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  if (process.env.CBA_QA_CONTROL_FOREGROUND === "1") {
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0].isFocused = () => true;
    });
    await page.evaluate(() =>
      Object.defineProperty(document, "hasFocus", { value: () => true }),
    );
    console.log(
      "QA controlled foreground signal; native OS activation not claimed",
    );
  }
  await page.bringToFront();
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  const run = async (name) => {
    await delay(200);
    await composer().fill(name);
    await by("send").click();
    await page.getByText("Completed " + name, { exact: true }).waitFor();
    if (failure) throw failure;
    console.log("PASS", name);
  };
  await run(file);
  await run(web);
  await run(failed);
  await run(settingsCase);
  await by("workspace-add-tab").click();
  await by("right-workspace")
    .getByRole("button", { name: "终端", exact: true })
    .click();
  await by("right-workspace")
    .getByRole("tab", { name: "终端 1", exact: true })
    .waitFor();
  await run(terminal);
  await by("right-workspace")
    .getByRole("button", { name: /关闭此标签页: 终端 1/ })
    .click();
  await by("right-workspace")
    .getByRole("button", { name: "关闭此标签页: 新标签页", exact: true })
    .click();
  await run(background);
  if (await by("right-workspace").isVisible())
    await by("right-workspace")
      .getByRole("button", { name: /^(关闭右侧工作区|关闭审阅)$/ })
      .click();
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(720, 840),
  );
  await page.keyboard.press("Escape");
  await run(narrow);
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1320, 840),
  );
  if (!(await by("new-thread").count()))
    await page.locator(".sidebar-toggle").click();
  await by("new-thread").first().click();
  await run(absent);
  await page.locator(".thread-row").filter({ hasText: file }).first().click();
  await run(last);
  assert.deepEqual(issues, []);
  if (failure) throw failure;
  console.log(
    "PASS V1 actual Electron/Rust lifecycle, navigation, focus and session isolation",
  );
} finally {
  await writeFile(
    path.join(desktop, "../local/qa-right-workspace-v1/electron-receipts.json"),
    JSON.stringify(
      Object.fromEntries([...cases].map(([k, v]) => [k, v.outcomes])),
      null,
      2,
    ),
  );
  if (page)
    await page
      .screenshot({
        path: path.join(desktop, "../local/qa-right-workspace-v1/final.png"),
      })
      .catch(() => {});
  if (app) await app.close();
  await new Promise((r) => guest.close(r));
  await f.clean();
}
