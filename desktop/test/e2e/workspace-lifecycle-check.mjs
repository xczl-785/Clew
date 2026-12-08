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
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
const networkOpens = [];
let resumeFirst;
const holdFirst = new Promise((resume) => {
  resumeFirst = resume;
});
const guest = createServer(async (req, res) => {
  if (req.url?.startsWith("/budget-")) networkOpens.push(req.url);
  if (req.url === "/budget-0") await holdFirst;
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
const open = (args) => ({ name: "open_in_clew", args });
const control = (args) => ({ name: "workspace_control", args });
const browser = (args) => ({ name: "browser_control", args });
const by = (id) => page.getByTestId(id);
const composer = () => by("composer-input");
const evidence = path.join(desktop, "../local/qa-right-workspace-v1");
const windowState = () =>
  app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows()[0];
    return {
      nativeFocused: window.isFocused(),
      visible: window.isVisible(),
      minimized: window.isMinimized(),
    };
  });
const logVisibility = async (step) => {
  console.log(
    "NATIVE",
    step,
    JSON.stringify({
      ...(await windowState()),
      ...(await page.evaluate(() => ({
        domFocused: document.hasFocus(),
        visibility: document.visibilityState,
        composerFocused:
          document.activeElement?.getAttribute("data-testid") ===
          "composer-input",
      }))),
    }),
  );
};
function add(name, steps) {
  cases.set(name, { steps, outcomes: [], index: 0 });
  return name;
}
const file = add("QA V1 files and diff", [
  async () => {
    await composer().focus();
    return open({ kind: "file", path: "review.txt", line: 1 });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "opened");
    assert.equal(r.panel_visible, false);
    assert(r.tab_id);
    assert.equal(await by("right-workspace").isVisible(), false);
    ctx.file = r.tab_id;
    return control({ action: "activate", tab_id: r.tab_id });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    await logVisibility("first explicit activate");
    assert.equal(r.status, "activated", JSON.stringify(r));
    assert.equal(r.panel_visible, true);
    assert.equal(await by("right-workspace").isVisible(), true);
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
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.selected_tab_id, ctx.file);
    ctx.diff = r.tab_id;
    // Start out of view of line 10; a painted marker alone is not a jump.
    const viewport = by("right-workspace").locator(".workspace-file-scroll");
    const scrolled = await viewport.evaluate((el) => {
      el.scrollTop = el.scrollHeight;
      return el.scrollTop;
    });
    assert(scrolled > 0);
    return open({
      kind: "file",
      path: "review.txt",
      line: 10,
      presentation: "show",
    });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.reused, true);
    assert.equal(r.tab_id, ctx.file);
    assert.equal(r.panel_visible, true);
    assert.equal(r.selected_tab_id, ctx.file);
    const marker = page.locator('[data-source-line="10"]');
    await marker.waitFor();
    assert.equal(await marker.textContent(), "Source line 10.");
    assert(
      await marker.evaluate((el) => {
        const frame = el.closest(".workspace-file-scroll");
        if (!frame) throw Error("Missing file viewport");
        const line = el.getBoundingClientRect();
        const visible = frame.getBoundingClientRect();
        return line.top >= visible.top && line.bottom <= visible.bottom;
      }),
    );
    assert(await composer().evaluate((el) => el === document.activeElement));
    await logVisibility("reused file, line 10");
    await page.screenshot({
      path: path.join(evidence, "explicit-show-line10.png"),
    });
    return open({ kind: "file", path: "review.txt", line: 12 });
  },
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.status, "opened");
    assert.equal(r.tab_id, ctx.file);
    assert.equal(r.selected_tab_id, ctx.file);
    assert.equal(r.panel_visible, true);
    assert.equal(await page.locator('[data-source-line="10"]').count(), 1);
    assert.equal(await page.locator('[data-source-line="12"]').count(), 0);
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
  async (ctx) => {
    const r = ctx.outcomes.at(-1);
    assert.equal(r.reused, true);
    assert.equal(r.selected_tab_id, cases.get(file).file);
    await composer().focus();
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
    assert(await composer().evaluate((el) => el === document.activeElement));
    await logVisibility("reused web");
    await page.screenshot({
      path: path.join(evidence, "explicit-show-browser.png"),
    });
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
  async (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "observed");
    await by("browser-control-stop").filter({ visible: true }).click();
    return browser({ action: "list" });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "browser_stopped");
    return open({ kind: "web", url: origin + "/next", presentation: "show" });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).code, "browser_stopped");
    return control({ action: "query" });
  },
  (ctx) => {
    const tab = ctx.outcomes.at(-1).tabs.find((tab) => tab.tab_id === ctx.web);
    assert.equal(tab.content_state, "ready");
    assert.equal(tab.operable, false);
    return control({ action: "activate", tab_id: cases.get(file).file });
  },
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).status, "activated");
    assert.equal(ctx.outcomes.at(-1).selected_tab_id, cases.get(file).file);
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
function windowUnavailable(transition) {
  const remainsUnavailable = async () => {
    const state = await windowState();
    if (transition === "hidden") assert.equal(state.visible, false);
    else assert.equal(state.minimized, true);
  };
  return add("QA V1 " + transition + " workbench", [
    () => open({ kind: "changes" }),
    async (ctx) => {
      ctx.diff = ctx.outcomes.at(-1).tab_id;
      assert.equal(ctx.outcomes.at(-1).selected_tab_id, cases.get(file).file);
      const minimizedNatively = await app.evaluate(
        async ({ BrowserWindow }, transition) => {
          const window = BrowserWindow.getAllWindows()[0];
          if (transition === "hidden") {
            window.hide();
            return false;
          }
          if (window.isMinimized()) throw Error("Fixture already minimized");
          await new Promise((resolve) => {
            const done = () => {
              clearTimeout(timer);
              window.off("minimize", done);
              resolve();
            };
            const timer = setTimeout(done, 2000);
            window.once("minimize", done);
            window.minimize();
          });
          if (window.isMinimized()) return true;
          // Remote macOS can decline native minimization of our unfocused
          // fixture. Exercise that separate host input without mocking focus.
          window.isMinimized = () => true;
          return false;
        },
        transition,
      );
      if (transition === "minimized")
        console.log(
          "MINIMIZE",
          minimizedNatively
            ? "native"
            : "native request declined; controlled isMinimized only",
        );
      await remainsUnavailable();
      return control({ action: "activate", tab_id: ctx.diff });
    },
    async (ctx) => {
      const r = ctx.outcomes.at(-1);
      assert.equal(r.status, "not_presented");
      assert.equal(r.presentation_reason, "window_not_visible");
      assert.equal(r.panel_visible, false);
      assert.equal(r.selected_tab_id, cases.get(file).file);
      await remainsUnavailable();
      return open({ kind: "changes", presentation: "show" });
    },
    async (ctx) => {
      const r = ctx.outcomes.at(-1);
      assert.equal(r.status, "opened");
      assert.equal(r.tab_id, ctx.diff);
      assert.equal(r.reused, true);
      assert.equal(r.presentation_reason, "window_not_visible");
      assert.equal(r.panel_visible, false);
      assert.equal(r.selected_tab_id, cases.get(file).file);
      await remainsUnavailable();
      return control({ action: "query" });
    },
    async (ctx) => {
      const r = ctx.outcomes.at(-1);
      assert.equal(r.panel_visible, false);
      assert.equal(r.selected_tab_id, cases.get(file).file);
      await logVisibility(transition + " after activate, show and query");
      await remainsUnavailable();
      // Restoration here is a separate fixture/user action, not by a tool.
      await app.evaluate(({ BrowserWindow }) => {
        const window = BrowserWindow.getAllWindows()[0];
        if (Object.hasOwn(window, "isMinimized")) delete window.isMinimized;
        if (window.isMinimized()) window.restore();
        if (!window.isVisible()) window.showInactive();
      });
      return control({ action: "close", tab_id: ctx.diff });
    },
  ]);
}
const minimized = windowUnavailable("minimized");
const hidden = windowUnavailable("hidden");
const narrow = add("QA V1 narrow show", [
  () => open({ kind: "file", path: "review.txt", presentation: "show" }),
  (ctx) => {
    assert.equal(ctx.outcomes.at(-1).panel_visible, false);
    assert.equal(ctx.outcomes.at(-1).reused, true);
    return control({ action: "query" });
  },
]);
function switchInVisiblePanel(layout) {
  return add("QA existing " + layout + " workspace switch", [
    () => open({ kind: "file", path: "review.txt", presentation: "show" }),
    (ctx) => {
      assert.equal(ctx.outcomes.at(-1).panel_visible, true);
      return open({ kind: "changes" });
    },
    async (ctx) => {
      const prepared = ctx.outcomes.at(-1);
      assert.notEqual(prepared.selected_tab_id, prepared.tab_id);
      ctx.expected = prepared.tab_id;
      if (layout === "narrow") {
        await app.evaluate(({ BrowserWindow }) =>
          BrowserWindow.getAllWindows()[0].setContentSize(720, 840),
        );
        await by("right-workspace").waitFor({ state: "hidden" });
        await by("right-workspace-toggle").click();
      } else {
        await by("right-workspace")
          .getByRole("button", { name: "扩大工作区" })
          .click();
      }
      await by("right-workspace").waitFor({ state: "visible" });
      await by("workspace-add-tab").focus();
      return control({ action: "activate", tab_id: ctx.expected });
    },
    async (ctx) => {
      const result = ctx.outcomes.at(-1);
      assert.equal(result.status, "activated", JSON.stringify(result));
      assert.equal(result.panel_visible, true);
      assert.equal(result.selected_tab_id, ctx.expected);
      assert.equal(
        await by("right-workspace")
          .getByRole("tab", { name: "更改", exact: true })
          .getAttribute("aria-selected"),
        "true",
      );
      assert(
        await by("workspace-add-tab").evaluate(
          (el) => el === document.activeElement,
        ),
      );
      await by("right-workspace")
        .getByRole("tabpanel")
        .getByText("review.txt", { exact: true })
        .waitFor();
      await page.screenshot({
        path: path.join(evidence, layout + "-same-pane-switch.png"),
      });
      if (layout === "narrow") {
        await by("right-workspace")
          .getByRole("button", { name: "关闭审阅" })
          .click();
        await app.evaluate(({ BrowserWindow }) =>
          BrowserWindow.getAllWindows()[0].setContentSize(1320, 840),
        );
      } else {
        await by("right-workspace")
          .getByRole("button", { name: "退出全屏视图" })
          .click();
      }
      return control({ action: "close", tab_id: ctx.expected });
    },
  ]);
}
const alreadyExpanded = switchInVisiblePanel("expanded");
const alreadyNarrow = switchInVisiblePanel("narrow");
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
const budgetPaths = Array.from({ length: 5 }, (_, i) => "/budget-" + i);
const budgetOpen = (n) => open({ kind: "web", url: origin + budgetPaths[n] });
async function waitBudgetReady(n) {
  const url = origin + budgetPaths[n];
  for (let retry = 0; retry < 150; retry++) {
    const loaded = await app.evaluate(
      ({ webContents }, url) =>
        webContents
          .getAllWebContents()
          .some((guest) => guest.getURL() === url && !guest.isLoading()),
      url,
    );
    if (loaded) return;
    await delay(30);
  }
  throw Error("Budget Guest did not settle: " + n);
}
const budget = add(
  "QA separate reused tabs from actual new requests " + origin,
  [
    () => budgetOpen(0),
    (ctx) => {
      const first = ctx.outcomes.at(-1);
      assert.equal(first.status, "opened");
      ctx.budgetId = first.tab_id;
      ctx.selected = first.selected_tab_id;
      return budgetOpen(0);
    },
    async (ctx) => {
      const again = ctx.outcomes.at(-1);
      assert.equal(again.status, "opened");
      assert.equal(again.tab_id, ctx.budgetId);
      assert.equal(again.reused, true);
      assert.equal(
        again.tabs.find((tab) => tab.tab_id === ctx.budgetId)?.content_state,
        "loading",
      );
      resumeFirst();
      await waitBudgetReady(0);
      return budgetOpen(1);
    },
    async () => {
      await waitBudgetReady(1);
      return budgetOpen(2);
    },
    async () => {
      await waitBudgetReady(2);
      return budgetOpen(3);
    },
    async (ctx) => {
      assert(ctx.outcomes.every((value) => value.status === "opened"));
      await waitBudgetReady(3);
      return budgetOpen(4);
    },
    (ctx) => {
      assert.equal(ctx.outcomes.at(-1).code, "browser_open_limit");
      assert(!ctx.outcomes.at(-1).tab_id);
      return budgetOpen(0);
    },
    (ctx) => {
      const again = ctx.outcomes.at(-1);
      assert.equal(again.status, "opened");
      assert.equal(again.tab_id, ctx.budgetId);
      assert.equal(again.selected_tab_id, ctx.selected);
      assert.equal(again.reused, true);
      return control({ action: "query" });
    },
    (ctx) => {
      assert.equal(ctx.outcomes.at(-1).status, "queried");
      assert.deepEqual(networkOpens, budgetPaths.slice(0, 4));
    },
  ],
);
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
      if (!cmd) {
        assert.equal(
          ctx.index,
          ctx.steps.length,
          "only the final check can omit a tool",
        );
        emit({ content: "Completed " + user }, "stop");
        return true;
      }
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
    Array.from({ length: 60 }, (_, i) => `Source line ${i + 1}.\n`).join(""),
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
  await page.bringToFront();
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  const run = async (name) => {
    await delay(200);
    await composer().fill(name);
    await by("send").click();
    await page
      .getByText("Completed " + name, { exact: true })
      .or(page.getByText("FAILED " + name + " ", { exact: false }))
      .first()
      .waitFor();
    if (failure) throw failure;
    console.log("PASS", name);
  };
  await run(file);
  await run(web);
  await run(failed);
  await run(settingsCase);
  await run(minimized);
  await run(hidden);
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
  await run(alreadyExpanded);
  await run(alreadyNarrow);
  if (!(await by("new-thread").count()))
    await page.locator(".sidebar-toggle").click();
  await by("new-thread").first().click();
  await run(absent);
  await page.locator(".thread-row").filter({ hasText: file }).first().click();
  await run(last);
  await run(budget);
  assert.deepEqual(issues, []);
  if (failure) throw failure;
  console.log(
    "PASS V1 actual Electron/Rust lifecycle, navigation, focus and session isolation",
  );
} finally {
  resumeFirst();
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
