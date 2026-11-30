// Isolated presentation integration acceptance. Does not bootstrap the real agent, read user data,
// install Chromium, or open a port. Cross-client evidence lives in desktop/test/e2e.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { posix as path } from "node:path";
import { mkdir } from "node:fs/promises";
const opts = {
  headless: true,
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--no-first-run",
  ],
};
const browser = await chromium.launch(opts);
const context = await browser.newContext({
  viewport: { width: 1180, height: 800 },
  colorScheme: "light",
  reducedMotion: "reduce",
});
const page = await context.newPage(),
  errors = [];
page.setDefaultTimeout(9000);
page.on("pageerror", (e) => errors.push(String(e)));
const artifacts = process.env.CBA_RENDERER_OUTPUT;
if (artifacts) await mkdir(artifacts, { recursive: true });
await page.addInitScript(() => {
  const projects = [
    { id: "orchard", name: "Orchard", path: "/fixtures/orchard" },
    { id: "tools", name: "Tools", path: "/fixtures/tools" },
  ];
  const threads = {
    orchard: [{ id: "thread-a", title: "审阅应用入口", updatedAt: 10 }],
    tools: [{ id: "thread-b", title: "Build CLI", updatedAt: 20 }],
  };
  const history = {
    "thread-a": [
      { id: "1", kind: "user", text: "核对仓库入口的错误处理。" },
      {
        id: "2",
        kind: "assistant",
        text: "## 入口检查\n\n配置加载失败时，应用会保留清晰的提示。\n\n- 核对异步状态\n- 保存修改并执行回归",
      },
    ],
    "thread-b": [{ id: "3", kind: "user", text: "Run tests" }],
  };
  const projectSettings = {
    profiles: [
      {
        id: "local",
        model: "CBA mock",
        service: "fixture",
        backend: "local",
        protocol: "responses",
        reasoning: "high",
      },
    ],
    defaultProfile: "local",
    permission: "ask",
    version: "v1",
  };
  let ui = { drafts: {}, theme: "system" },
    notify = () => {},
    seq = 0;
  const sent = [],
    opens = [],
    listings = [];
  let directoryRevision = "initial";
  let finishStartup;
  const startupGate = new Promise((done) => {
    finishStartup = done;
  });
  const emit = (id, body) =>
    notify({
      id,
      frame: {
        kind: "event",
        seq: ++seq,
        event: { thread: "thread-a", turn: 1, ...body },
      },
    });
  window.fixture = {
    emit,
    approval: (id, n) =>
      notify({
        id,
        frame: {
          kind: "approval",
          request: {
            request_id: n,
            tool: "update_file",
            reason: "需要确认文件更改",
            arguments: { path: "src/app.ts" },
          },
        },
      }),
    sent,
    opens,
    listings,
    finishStartup,
    discover: () => {
      projects.push({ id: "fresh", name: "Fresh", path: "/fixtures/fresh" });
      threads.fresh = [];
      directoryRevision = "changed";
      document.dispatchEvent(new Event("visibilitychange"));
    },
    appendToolSession: () => {
      threads.tools.push({
        id: "external-tool",
        title: "外部 Tools 会话",
        updatedAt: 40,
      });
      directoryRevision = "changed-again";
    },
    history,
    ui: () => ui,
  };
  window.cba = {
    projects: async () => {
      if (new URLSearchParams(location.search).has("holdStartup"))
        await startupGate;
      return new URLSearchParams(location.search).has("empty")
        ? []
        : projects.map((p) => ({ ...p }));
    },
    readUI: async () => ui,
    saveUI: async (o) => {
      ui = o;
    },
    onBeforeClose: () => () => {},
    fileCandidates: async () => ({ status: "empty", items: [] }),
    onFrame: (fn) => {
      notify = fn;
      return () => {};
    },
    chooseProject: async () => projects[0],
    threads: async (pid, _offset, _limit, archived) => {
      listings.push(pid);
      return {
        threads: archived ? [] : threads[pid].map((t) => ({ ...t })),
        nextOffset: null,
      };
    },
    catalogRevision: async () => ({
      catalog: directoryRevision,
      project: "unchanged",
    }),
    history: async (p, id) => ({ entries: history[id], before: null }),
    settings: async () => projectSettings,
    setProfile: async () => projectSettings,
    setPermission: async (p, mode) => ({
      ...projectSettings,
      permission: mode,
    }),
    renameThread: async (pid, id, title) => {
      const thread = threads[pid].find((t) => t.id === id);
      thread.title = title;
      return { id, title };
    },
    openSession: async (pid, tid) => {
      opens.push([pid, tid]);
      return {
        id: "live-" + (tid || "new"),
        projectId: pid,
        threadId: tid || "",
      };
    },
    send: async (id, text) => {
      sent.push({ id, text });
      emit(id, { type: "turn_started" });
      emit(id, { type: "input_recorded", content: text });
    },
    steer: async (id, turn, text) => sent.push({ id, text, steer: true }),
    interrupt: async (id) =>
      emit(id, { type: "turn_result", outcome: "cancelled" }),
    approve: async (id, n, d) => sent.push({ id, n, d }),
    release: async () => {},
    reviewFiles: async () => ({
      kind: "git",
      truncated: false,
      files: [
        { path: "src/app.ts", status: "M", staged: false, unstaged: true },
      ],
    }),
    reviewPatch: async () => ({
      path: "src/app.ts",
      binary: false,
      truncated: false,
      patch:
        "diff --git a/src/app.ts b/src/app.ts\n@@ -1,321 +1,322 @@\n import main\n+return ready\n" +
        Array.from({ length: 320 }, (_, i) => " unchanged " + i).join("\n"),
    }),
    openReviewFile: async () => {},
    skills: async () => ({ items: [], complete: true, diagnosticCount: 0 }),
    childAgents: async () => ({ items: [], truncated: false }),
    chooseReference: async () => "docs/notes.md",
  };
});
const by = (id) => page.getByTestId(id);
const h = (params = "") =>
  page.goto(
    new URL("../../dist/renderer/index.html" + params, import.meta.url).href,
  );
const snap = async (name) => {
  if (artifacts)
    await page.screenshot({ path: path.join(artifacts, name + ".png") });
};
try {
  await h("?holdStartup");
  await page
    .getByRole("status")
    .filter({ hasText: "正在打开本地工作区" })
    .waitFor();
  assert.equal(await by("project-open").count(), 0);
  await page.evaluate(() => window.fixture.finishStartup());
  await page.getByText("从哪里开始？").waitFor();
  assert.equal(await by("send").isEnabled(), false);
  const splitter = page.getByRole("separator", { name: "项目侧栏宽度" });
  await splitter.focus();
  const oldWidth = await page
    .locator(".sidebar")
    .evaluate((n) => n.clientWidth);
  await page.keyboard.press("ArrowRight");
  assert.ok(
    (await page.locator(".sidebar").evaluate((n) => n.clientWidth)) > oldWidth,
  );
  await page.keyboard.press("ArrowLeft");
  await by("composer-input").focus();
  await snap("01-start-light");
  await by("thread-thread-a").click();
  await page.getByText("入口检查", { exact: true }).waitFor();
  await by("composer-input").fill("需要保留的草稿");
  const disclose = (id) => by("project-disclosure-" + id);
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  const orchardHeading = page.getByRole("heading", { name: "审阅应用入口" });
  assert.equal(await disclose("orchard").getAttribute("aria-expanded"), "true");
  assert.equal(await disclose("tools").getAttribute("aria-expanded"), "false");
  assert.equal(
    await page.evaluate(() => window.fixture.listings.includes("tools")),
    false,
  );
  await disclose("tools").focus();
  await page.keyboard.press("Space");
  await by("thread-thread-b").waitFor();
  await orchardHeading.waitFor();
  assert.equal(await disclose("orchard").getAttribute("aria-expanded"), "true");
  assert.equal(await disclose("tools").getAttribute("aria-expanded"), "true");
  assert.equal(
    await by("project-orchard").getAttribute("aria-current"),
    "true",
  );
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  // Discovery is a real scheduled catalog listener in App, mocked only below
  // its API boundary. A refresh must not reinitialise the expansion set.
  await page.evaluate(() => window.fixture.discover());
  await by("project-fresh").waitFor();
  for (const id of ["orchard", "tools"])
    assert.equal(await disclose(id).getAttribute("aria-expanded"), "true");
  assert.equal(await disclose("fresh").getAttribute("aria-expanded"), "false");
  await disclose("tools").click();
  await by("thread-thread-b").waitFor({ state: "hidden" });
  await page.evaluate(() => window.fixture.appendToolSession());
  await disclose("tools").click();
  await by("thread-external-tool").waitFor();
  await by("project-menu-tools").click();
  await page.getByRole("menuitem", { name: "查看已归档会话" }).click();
  await nav.getByText("没有归档会话").waitFor();
  await orchardHeading.waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  await by("project-menu-tools").click();
  await page.getByRole("menuitem", { name: "返回会话列表" }).click();
  await by("thread-external-tool").waitFor();
  await disclose("orchard").click();
  await by("thread-thread-a").waitFor({ state: "hidden" });
  await orchardHeading.waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  await by("project-tools").click();
  await by("thread-thread-b").click();
  await by("project-orchard").click();
  await page.getByRole("heading", { name: "审阅应用入口" }).waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  const menu = page.getByRole("button", { name: "整理当前会话" });
  await menu.click();
  await page.getByRole("menuitem", { name: "重命名" }).click();
  const rename = page.getByRole("dialog", { name: "重命名会话" });
  await rename.waitFor();
  const renameField = rename.getByRole("textbox", { name: "会话标题" });
  assert.equal(await renameField.inputValue(), "审阅应用入口");
  await renameField.fill("不提交的新标题");
  await page.keyboard.press("Escape");
  await page.getByRole("heading", { name: "审阅应用入口" }).waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");

  assert.equal(
    await page.evaluate(() => window.fixture.opens.length),
    0,
    "browsing must not open a writer",
  );
  assert.equal(await by("resume-session").count(), 0);
  await by("composer-input").fill("检查工作区");
  await by("send").click();
  await by("stop").waitFor();
  await page.waitForFunction(
    () => document.querySelector('[data-testid="composer-input"]').value === "",
  );
  await by("composer-input").fill("下轮执行");
  await by("queue-add").click();
  await page.getByRole("region", { name: "待发消息" }).waitFor();
  await page.evaluate(() => window.fixture.approval("live-thread-a", 0));
  await by("approve-once").waitFor();
  await disclose("tools").click();
  await by("stop").waitFor();
  await by("approve-once").waitFor();
  assert.equal(
    await by("project-orchard").getAttribute("aria-current"),
    "true",
  );
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "preview",
      text: Array.from({ length: 90 }, (_, i) => "Reading sample " + i).join(
        "\n\n",
      ),
    }),
  );
  const timeline = page.getByLabel("会话记录", { exact: true });
  await page.waitForFunction(() => {
    const box = document.querySelector(".timeline");
    return box?.scrollHeight > box?.clientHeight + 200;
  });
  await timeline.evaluate((t) => (t.scrollTop = 48));
  await page.waitForFunction(
    () => document.querySelector(".timeline").scrollTop === 48,
  );
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "preview",
      text: Array.from({ length: 100 }, (_, i) => "Reading update " + i).join(
        "\n\n",
      ),
    }),
  );
  await page
    .getByText("Reading update 99", { exact: true })
    .waitFor({ state: "attached" });
  assert.ok(
    Math.abs((await timeline.evaluate((t) => t.scrollTop)) - 48) < 6,
    "stream growth must not displace an older reading position",
  );

  await by("review-toggle").click();
  await by("review-file").first().click();
  await page.getByRole("button", { name: "下页" }).click();
  await by("approve-once").click();
  assert.equal(
    await page.evaluate(() =>
      window.fixture.sent.some((c) => c.n === 0 && c.d === "once"),
    ),
    true,
  );
  await snap("02-review-light");
  await page
    .getByRole("button", { name: /给第 .*行写反馈/ })
    .first()
    .click();
  await page.getByRole("textbox", { name: /行的反馈/ }).fill("核对边界");
  await page.getByRole("button", { name: "加入对话草稿" }).click();
  assert.match(
    await by("composer-input").inputValue(),
    /src\/app\.ts.+核对边界/,
  );
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "turn_result",
      outcome: "completed",
    }),
  );
  await page.waitForFunction(() =>
    window.fixture.sent.some((x) => x.text === "下轮执行"),
  );
  // Deny pauses the existing queue even if the provider later reports a successful turn.
  await by("composer-input").fill("保留而不自动重试");
  await by("queue-add").click();
  await page.evaluate(() => window.fixture.approval("live-thread-a", 1));
  await by("approve-deny").click();
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "turn_result",
      outcome: "completed",
    }),
  );
  await by("queue-next").waitFor();
  assert.equal(
    await page.evaluate(() =>
      window.fixture.sent.some((x) => x.text === "保留而不自动重试"),
    ),
    false,
  );
  await by("queue-next").click();
  await by("stop").waitFor();
  await by("composer-input").fill("停止后待发");
  await by("queue-add").click();
  await by("stop").click();
  await by("queue-next").waitFor();
  assert.equal(
    await page.evaluate(() =>
      window.fixture.sent.some((x) => x.text === "停止后待发"),
    ),
    false,
  );
  await page.getByRole("button", { name: "移除第 1 条待发消息" }).click();
  await by("settings").click();
  await page.getByRole("button", { name: "深色" }).click();
  await page.keyboard.press("Escape");
  await page.waitForFunction(
    () => document.documentElement.dataset.theme === "dark",
  );
  await snap("03-review-dark");
  await by("release-session").click();
  await by("release-session").waitFor({ state: "detached" });
  await by("new-thread").click();
  await page.getByText("从哪里开始？").waitFor();
  assert.equal(
    await page.getByText("入口检查", { exact: true }).count(),
    0,
    "new must not resume released history",
  );
  await by("thread-thread-a").click();
  await page.getByText("入口检查", { exact: true }).waitFor();
  await page.getByRole("button", { name: "切换侧栏" }).click();
  await page.setViewportSize({ width: 640, height: 570 });
  await page.getByRole("button", { name: "切换侧栏" }).click();
  await nav.waitFor();
  const toolsWasOpen = await disclose("tools").getAttribute("aria-expanded");
  await disclose("tools").click();
  assert.notEqual(
    await disclose("tools").getAttribute("aria-expanded"),
    toolsWasOpen,
  );
  assert.equal(
    await nav.isVisible(),
    true,
    "the disclosure cannot close the narrow sidebar",
  );
  assert.equal(await disclose("orchard").getAttribute("aria-expanded"), "true");
  await page.getByRole("button", { name: "切换侧栏" }).click();
  await snap("04-compact-dark");
  await by("review-toggle").click();
  const regions = await page
    .locator(".review-panel,.conversation")
    .evaluateAll((els) =>
      els.map((el) => ({
        cls: el.className,
        y: el.getBoundingClientRect().y,
        b: el.getBoundingClientRect().bottom,
        h: el.getBoundingClientRect().height,
      })),
    );
  assert.ok(regions[0].h > 150 && regions[1].h > 135);
  assert.ok(
    await by("composer-input").evaluate(
      (t) => t.getBoundingClientRect().bottom <= innerHeight,
    ),
  );

  await by("review-file").first().click();
  await page.getByLabel("文件差异").waitFor();
  await page.getByRole("button", { name: /^文件/ }).click();
  assert.equal(await by("review-file").first().isVisible(), false);
  const wrap = page.getByRole("button", { name: "长行换行" });
  await wrap.click();
  assert.equal(await wrap.getAttribute("aria-pressed"), "true");
  await page
    .getByRole("button", { name: /给第 .*行写反馈/ })
    .first()
    .click();
  const note = page.getByRole("textbox", { name: /行的反馈/ });
  await note.fill("窄窗备注不发送");
  await page.keyboard.press("Escape");
  assert.equal(
    await note.isVisible(),
    false,
    "Escape must close the line draft, not the review pane",
  );
  assert.equal(
    await page.getByRole("complementary", { name: "改动审阅" }).isVisible(),
    true,
  );
  await snap("05-compact-review");
  await page.getByRole("button", { name: "关闭审阅" }).click();
  const bounded = await page.evaluate(
    () =>
      document.documentElement.scrollWidth <= innerWidth &&
      document.documentElement.scrollHeight <= innerHeight,
  );
  assert.ok(bounded, "document must not scroll horizontally or vertically");
  await page.keyboard.press("Control+k");
  await page.getByRole("dialog", { name: "查找会话" }).waitFor();
  await page.keyboard.press("Escape");
  await by("composer-input").focus();
  await by("composer-input").fill("第一行");
  await page.keyboard.press("Shift+Enter");
  assert.match(await by("composer-input").inputValue(), /\n/);
  await page.setViewportSize({ width: 1180, height: 800 });
  await h("?empty=1");
  await page.getByRole("heading", { name: "打开一个项目" }).waitFor();
  assert.equal(
    await by("composer-input").count(),
    0,
    "empty workbench must not display a disabled pretend composer",
  );
  await page
    .getByRole("main")
    .getByRole("button", { name: "打开文件夹" })
    .click();
  await by("composer-input").waitFor();
  const initialHeight = await by("composer-input").evaluate(
    (e) => e.getBoundingClientRect().height,
  );
  await by("composer-input").fill("第一行\n第二行\n第三行\n第四行");
  assert.ok(
    (await by("composer-input").evaluate(
      (e) => e.getBoundingClientRect().height,
    )) >=
      initialHeight + 30,
  );
  await snap("06-editor-expanded");
  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      passed: true,
      checks: [
        "light and dark",
        "compact document bounds",
        "private drafts across projects",
        "read-only history and natural send to existing thread",
        "durable input",
        "approval under paged diff",
        "per-session next turn, held on explicit deny and stop",
        "cold start navigation guard, release to true fresh thread",
        "keyboard panel resizing",
        "line draft",
        "dialog Escape, keyboard multiline",
        "selected thread and draft persist across projects",
        "independent keyboard expansion, inactive archived list, and live/approval continuity",
        "external discovery preserves multiple groups; reopening refreshes another group",
        "narrow viewport disclosure does not dismiss navigation",
        "rename labels original target and never switches content",
        "deferred streaming preserves an older read position",
        "compact review preserves dock, inline Escape, long-line layout",
        "no-project CTA and bounded auto-growing composer",
      ],
      artifacts,
    }),
  );
} catch (error) {
  if (errors.length) console.error(errors);
  throw error;
} finally {
  await context.close();
  await browser.close();
}
