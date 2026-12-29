// Isolated presentation integration acceptance. Does not bootstrap the real agent, read user data,
// install Chromium, or open a port. Cross-client evidence lives in desktop/test/e2e.
import {
  openThreadMenu,
  releaseSession,
  releaseState,
} from "../e2e/thread-menu.mjs";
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
const artifacts = process.env.CLEW_RENDERER_OUTPUT;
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
  const readingFixture = new URLSearchParams(location.search).has("reading");
  const readingEntries = (label, length) =>
    Array.from({ length }, (_, i) => ({
      id: label + "-" + i,
      kind: i % 2 === 0 ? "user" : "assistant",
      text: label + " " + (i + 1),
    }));
  if (readingFixture) history["thread-a"] = readingEntries("历史锚点", 26);
  let finishOlderHistory;
  const projectSettings = {
    profiles: [
      {
        id: "local",
        model: "Clew mock",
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
    listings = [],
    childReads = [],
    childHistoryReads = [];
  const firstSibling = "fixture-child-0000000a",
    secondSibling = "fixture-child-0000000b";
  let oldChildResponse;
  let delayFirstA = true;
  let toolChildren = [];
  const readChild = (id, name) => ({
    id,
    name,
    state: "restorable",
    model: "fixture",
  });
  const sampleSkill = (name, description, enabled = true) => ({
    name,
    description,
    enabled,
    implicit: false,
    source: "project",
  });
  const skillRows = [
    sampleSkill("qa-workflow", "A uniquely named allowed skill"),
    sampleSkill("review-copy", "duplicate first result"),
    sampleSkill(
      "review-copy",
      "duplicate second result that can be filtered off",
    ),
    sampleSkill("qa-disabled", "Disabled", false),
    sampleSkill("1invalid", "Not an ASCII mention"),
    sampleSkill("x".repeat(180), "May have been truncated"),
  ];
  let completeSkills;
  let directoryRevision = "initial";
  let finishStartup;
  const startupGate = new Promise((done) => {
    finishStartup = done;
  });
  const fixtureTurns = new Map();
  const emit = (id, body) =>
    notify({
      id,
      frame: {
        kind: "event",
        seq: ++seq,
        event: {
          thread: id === "live-thread-b" ? "thread-b" : "thread-a",
          session: "fixture-session",
          turn: fixtureTurns.get(id) ?? 1,
          ...body,
        },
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
    childReads,
    childHistoryReads,
    incompleteSkills: false,
    deferSkills: false,
    skillReadInFlight: () => !!completeSkills,
    releaseSkills: () => completeSkills(),
    releaseOldChild: () =>
      oldChildResponse({
        items: [readChild("obsolete", "不应显示的迟到子记录")],
        truncated: false,
      }),
    spawnChild: () => {
      toolChildren = [readChild("child-b", "CLI 审计")];
      emit("live-thread-b", {
        thread: "thread-b",
        type: "tool_invocation",
        step: 1,
        call: 1,
        tool: "spawn_agent",
      });
      emit("live-thread-b", {
        thread: "thread-b",
        type: "tool_output",
        step: 1,
        call: 1,
        content: "saved",
        is_error: false,
      });
    },
    failChildren: false,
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
    olderHistoryPending: () => !!finishOlderHistory,
    resolveOlderHistory: () => finishOlderHistory?.(),
    ui: () => ui,
  };
  window.clew = {
    onBrowserPreview: () => () => {},
    messageActions: async () => [],
    peerInbox: async () => ({ items: [], hasMore: false }),

    projects: async () => {
      if (new URLSearchParams(location.search).has("holdStartup"))
        await startupGate;
      return new URLSearchParams(location.search).has("empty")
        ? []
        : projects.map((p) => ({ ...p }));
    },
    readUI: async () => ({ ...ui, followUp: ui.followUp ?? "queue" }),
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
    searchThreads: async (pid, query) => {
      const needle = query.trim().toLowerCase();
      const results = (threads[pid] ?? []).flatMap((t) => {
        const first = history[t.id]?.find((entry) => entry.kind === "user");
        if (
          !needle ||
          t.title.toLowerCase().includes(needle) ||
          first?.text.toLowerCase().includes(needle)
        ) {
          return [
            { ...t, ...(needle && first ? { firstPrompt: first.text } : {}) },
          ];
        }
        return [];
      });
      return { threads: results, nextOffset: null, complete: true };
    },
    desktopSources: async () => ({
      platform: "darwin",
      sharedConfig: "/isolated/.clew/config.json",
      desktopState: "/isolated/desktop-state-v1.json",
    }),
    language: async () => ({
      preference: "zh-Hans",
      locale: "zh-Hans",
      source: "UserSettings",
      version: "fixture-v1",
      writable: true,
    }),
    catalogRevision: async () => ({
      catalog: directoryRevision,
      project: "unchanged",
    }),
    history: async (p, id, before) => {
      if (readingFixture && id === "thread-a") {
        if (before != null) {
          await new Promise((done) => {
            finishOlderHistory = done;
          });
          return { entries: readingEntries("更早记录", 20), before: null };
        }
        return { entries: history[id], before: 26 };
      }
      return { entries: history[id], before: null };
    },
    settings: async () => projectSettings,
    modelSettings: async () => ({
      ...projectSettings,
      status: "configured",
      diagnostic: "configured",
      services: [],
      providers: [],
    }),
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
    send: async (id, text, skills, permission, input_id) => {
      sent.push({ id, text });
      fixtureTurns.set(id, (fixtureTurns.get(id) ?? 0) + 1);
      const thread = id === "live-thread-b" ? "thread-b" : "thread-a";
      emit(id, { thread, type: "turn_started" });
      emit(id, { thread, type: "input_recorded", input_id, content: text });
    },
    steer: async (id, turn, text, skills, input_id) => {
      sent.push({ id, text, steer: true });
      emit(id, { type: "input_recorded", turn, input_id, content: text });
    },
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
    skills: async () => {
      if (window.fixture.deferSkills)
        await new Promise((done) => {
          completeSkills = done;
        });
      return {
        items: skillRows,
        complete: !window.fixture.incompleteSkills,
        diagnosticCount: 0,
      };
    },
    collaborationView: async (sid, parent, child, before) =>
      child
        ? window.clew.childHistory(
            parent === "thread-b" ? "tools" : "orchard",
            parent,
            child,
            before,
            16,
          )
        : window.clew.childAgents(
            parent === "thread-b" ? "tools" : "orchard",
            parent,
          ),
    childAgents: async (pid, id) => {
      childReads.push([pid, id]);
      if (id === "thread-a" && delayFirstA) {
        delayFirstA = false;
        return new Promise((done) => {
          oldChildResponse = done;
        });
      }
      if (window.fixture.failChildren) throw Error("history_unavailable");
      if (pid === "orchard" && id === "thread-a")
        return {
          items: [firstSibling, secondSibling].map((child) =>
            readChild(child, "入口复核"),
          ),
          truncated: false,
        };
      return {
        items: pid === "tools" && id === "thread-b" ? toolChildren : [],
        truncated: false,
      };
    },
    childHistory: async (pid, parent, child, before, limit) => {
      childHistoryReads.push([pid, parent, child, before ?? null, limit]);
      const entryText = {
        [firstSibling]: "第一位同名子代理：审查路由。",
        [secondSibling]: "第二位同名子代理：审查测试。",
        "child-b": "CLI 审计只属于 Tools 父会话。",
      }[child];
      if (
        !entryText ||
        (child === "child-b"
          ? pid !== "tools" || parent !== "thread-b"
          : pid !== "orchard" || parent !== "thread-a")
      )
        throw Error("thread_not_found");
      return {
        entries: [{ id: "child-entry", kind: "assistant", text: entryText }],
        before: null,
      };
    },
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
  assert.equal(
    await by("skills").count(),
    0,
    "Skills must not occupy the global sidebar",
  );
  assert.equal(
    await by("child-agents").count(),
    0,
    "agents must not occupy the global sidebar",
  );
  assert.equal(await by("thread-agents").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.fixture.childReads), []);
  const skillsDialog = page.getByRole("dialog", { name: "技能" });
  const showSkills = async () => {
    await by("composer-add").click();
    await by("composer-skills").click();
    await skillsDialog.waitFor();
  };
  const input = by("composer-input");
  await input.fill("甲乙");
  await input.evaluate((t) => t.setSelectionRange(1, 1));
  await showSkills();
  const insertSkill = skillsDialog.getByRole("button", {
    name: "插入 $qa-workflow",
    exact: true,
  });
  await insertSkill.waitFor();
  const insertChoices = () =>
    skillsDialog.getByRole("button", { name: /^插入 \$/ });
  assert.equal(
    await insertChoices().count(),
    1,
    "duplicate, disabled, invalid and possibly truncated names cannot insert",
  );
  await skillsDialog
    .getByRole("textbox", { name: "查找技能" })
    .fill("duplicate first");
  await skillsDialog
    .getByText("duplicate first result", { exact: true })
    .waitFor();
  assert.equal(
    await skillsDialog
      .getByText("duplicate second result that can be filtered off", {
        exact: true,
      })
      .count(),
    0,
  );
  assert.equal(
    await insertChoices().count(),
    0,
    "filtering cannot turn a duplicate into a unique name",
  );
  await skillsDialog.getByRole("textbox", { name: "查找技能" }).fill("");
  await insertSkill.click();
  await skillsDialog.waitFor({ state: "hidden" });
  assert.equal(await input.inputValue(), "甲 $qa-workflow 乙");
  assert.deepEqual(
    await page.evaluate(() => [window.fixture.opens, window.fixture.sent]),
    [[], []],
    "inserting is equivalent to literal typing, not starting or steering",
  );
  await input.fill("");

  await page.evaluate(() => {
    window.fixture.incompleteSkills = true;
  });
  await showSkills();
  await skillsDialog.getByText("部分技能无法读取", { exact: false }).waitFor();
  assert.equal(await insertChoices().count(), 0);
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    window.fixture.incompleteSkills = false;
  });
  await skillsDialog.waitFor({ state: "hidden" });
  // Let the closing overlay finish its queued focus restoration before
  // starting a separate keyboard-resize interaction.
  await page.evaluate(
    () =>
      new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
  );
  const splitter = page.getByRole("separator", { name: "项目侧栏宽度" });
  await splitter.focus();
  const oldWidth = await page
    .locator(".sidebar")
    .evaluate((n) => n.clientWidth);
  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(
    (width) => document.querySelector(".sidebar").clientWidth > width,
    oldWidth,
  );
  assert.ok(
    (await page.locator(".sidebar").evaluate((n) => n.clientWidth)) > oldWidth,
  );
  await page.keyboard.press("ArrowLeft");
  await by("composer-input").focus();
  await snap("01-start-light");
  await by("thread-thread-a").click();
  await page.getByText("入口检查", { exact: true }).waitFor();
  await by("composer-input").fill("需要保留的草稿");
  const disclose = (id) => by("project-" + id);
  const revealProject = async (id) => {
    if ((await disclose(id).getAttribute("aria-expanded")) === "false")
      await disclose(id).click();
  };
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
  assert.equal(
    await page.getByRole("menuitem", { name: "查看已归档会话" }).count(),
    0,
  );
  await page.keyboard.press("Escape");
  await by("thread-external-tool").waitFor();
  await orchardHeading.waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  await disclose("orchard").click();
  await by("thread-thread-a").waitFor({ state: "hidden" });
  await orchardHeading.waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  await page.evaluate(() => {
    window.fixture.deferSkills = true;
  });
  await showSkills();
  await page.waitForFunction(() => window.fixture.skillReadInFlight());
  await page.keyboard.press("Control+k");
  const search = page.getByRole("dialog", { name: "查找会话" });
  await search.getByRole("button", { name: /Build CLI/ }).click();
  await page.getByRole("heading", { name: "Build CLI" }).waitFor();
  await input.fill("另一个会话的草稿");
  await page.evaluate(async () => {
    window.fixture.deferSkills = false;
    window.fixture.releaseSkills();
    await new Promise((done) =>
      requestAnimationFrame(() => requestAnimationFrame(done)),
    );
  });
  assert.equal(await input.inputValue(), "另一个会话的草稿");
  assert.equal(
    await skillsDialog.isVisible(),
    false,
    "late skill directory does not resurrect its old editor",
  );
  await input.fill("");
  await page.waitForFunction(() =>
    window.fixture.childReads.some(([, id]) => id === "thread-b"),
  );
  await page.evaluate(async () => {
    window.fixture.releaseOldChild();
    await new Promise((done) =>
      requestAnimationFrame(() => requestAnimationFrame(done)),
    );
  });
  assert.equal(
    await by("thread-agents").count(),
    0,
    "an empty parent must not receive a late sibling result",
  );
  assert.equal(await page.getByText("此会话没有保存子代理记录。").count(), 0);
  await revealProject("orchard");
  await by("thread-thread-a").click();
  await page.getByRole("heading", { name: "审阅应用入口" }).waitFor();
  assert.equal(await by("composer-input").inputValue(), "需要保留的草稿");
  await by("thread-agents").click();
  const agentsDialog = page.getByRole("dialog", { name: "子代理" });
  const firstSibling = agentsDialog.getByRole("button", {
    name: /入口复核.*0000000a/,
  });
  const secondSibling = agentsDialog.getByRole("button", {
    name: /入口复核.*0000000b/,
  });
  assert.equal(
    await agentsDialog.getByRole("button", { name: /入口复核/ }).count(),
    2,
  );
  await firstSibling.click();
  await agentsDialog
    .getByText("第一位同名子代理：审查路由。", { exact: true })
    .waitFor();
  assert.equal(
    await agentsDialog
      .getByText("第二位同名子代理：审查测试。", { exact: true })
      .count(),
    0,
  );
  await page.keyboard.press("Escape");
  await firstSibling.waitFor();
  assert.ok(
    await firstSibling.evaluate((row) => row === document.activeElement),
  );
  await secondSibling.click();
  await agentsDialog
    .getByText("第二位同名子代理：审查测试。", { exact: true })
    .waitFor();
  assert.deepEqual(
    await page.evaluate(() => window.fixture.childHistoryReads),
    [
      ["orchard", "thread-a", "fixture-child-0000000a", null, 16],
      ["orchard", "thread-a", "fixture-child-0000000b", null, 16],
    ],
    "duplicate labels cannot substitute for the exact child ID",
  );
  await page.keyboard.press("Escape");
  await secondSibling.waitFor();
  await page.evaluate(() => {
    window.fixture.failChildren = true;
  });
  await agentsDialog.getByRole("button", { name: "刷新" }).click();
  await agentsDialog.getByText("无法读取子代理记录。").waitFor();
  assert.equal(
    await agentsDialog.getByText("此会话没有保存子代理记录。").count(),
    0,
  );
  await agentsDialog
    .getByText("列出的是上次成功读取的记录。", { exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  await by("thread-agents").click();
  await firstSibling.click();
  await agentsDialog
    .getByText("第一位同名子代理：审查路由。", { exact: true })
    .waitFor();
  assert.deepEqual(
    await page.evaluate(() => window.fixture.childHistoryReads.at(-1)),
    ["orchard", "thread-a", "fixture-child-0000000a", null, 16],
    "stale catalog still opens the specific child via the usual read-only history route",
  );
  await page.keyboard.press("Escape");
  await agentsDialog
    .getByText("列出的是上次成功读取的记录。", { exact: true })
    .waitFor();
  await page.evaluate(() => {
    window.fixture.failChildren = false;
  });
  await agentsDialog.getByRole("button", { name: "重试" }).click();
  await agentsDialog
    .getByText("无法读取子代理记录。")
    .waitFor({ state: "hidden" });
  await page.keyboard.press("Escape");
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "thread-agents",
  );
  await page.setViewportSize({ width: 820, height: 650 });
  await by("review-toggle").click();
  assert.equal(
    await by("thread-agents").getByText("子代理", { exact: true }).isVisible(),
    false,
    "compact three-pane header must not grow by the text width",
  );
  assert.deepEqual(
    await by("thread-agents").evaluate((button) => {
      const action = button.getBoundingClientRect();
      const header = button.closest(".thread-head").getBoundingClientRect();
      const title = button
        .closest(".thread-head")
        .querySelector("h1")
        .getBoundingClientRect();
      return { inside: action.right <= header.right, title: title.width > 32 };
    }),
    { inside: true, title: true },
  );
  await by("review-toggle").click();
  await page.setViewportSize({ width: 1180, height: 800 });
  await openThreadMenu(page);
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
  await by("send").click();
  await page.getByRole("region", { name: "待发消息" }).waitFor();
  await page.evaluate(() => window.fixture.approval("live-thread-a", 0));
  await by("approve-once").waitFor();
  const approvalRoute = by("settings-page");
  const workBeforeSettings = await page.evaluate(() => ({
    sent: window.fixture.sent.length,
    opens: window.fixture.opens.length,
  }));
  await by("settings").click();
  await approvalRoute.waitFor();
  assert.equal(
    await page
      .getByRole("group", { name: "待审批的操作", exact: true })
      .count(),
    0,
    "an approval cannot be acted on behind Settings",
  );
  await page.keyboard.press("Escape");
  await approvalRoute.waitFor({ state: "hidden" });
  await by("approve-once").waitFor();
  await page.getByRole("region", { name: "待发消息" }).waitFor();
  assert.deepEqual(
    await page.evaluate(() => ({
      sent: window.fixture.sent.length,
      opens: window.fixture.opens.length,
    })),
    workBeforeSettings,
    "Settings must not alter a live approval or consume its queued draft",
  );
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
  // Await the queued Start's receipt/UI boundary, not merely the mock IPC invocation.
  await page.getByText("下轮执行", { exact: true }).waitFor();
  await by("stop").waitFor();
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  // Deny restores the ordinary queue even if the provider later reports a successful turn.
  await by("composer-input").fill("保留而不自动重试");
  await page.waitForFunction(() =>
    Object.values(window.fixture.ui().drafts).includes("保留而不自动重试"),
  );
  await by("send").click();
  await page
    .getByLabel("待发消息", { exact: true })
    .getByText("保留而不自动重试", { exact: true })
    .waitFor();
  await page.evaluate(() => window.fixture.approval("live-thread-a", 1));
  await by("approve-deny").click();
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "turn_result",
      outcome: "completed",
    }),
  );
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]').value ===
      "保留而不自动重试",
  );
  assert.equal(
    await page.evaluate(() =>
      window.fixture.sent.some((x) => x.text === "保留而不自动重试"),
    ),
    false,
  );
  await by("send").click();
  await by("stop").waitFor();
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  await by("composer-input").fill("停止后待发");
  await page.waitForFunction(() =>
    Object.values(window.fixture.ui().drafts).includes("停止后待发"),
  );
  await by("send").click();
  await page
    .getByLabel("待发消息", { exact: true })
    .getByText("停止后待发", { exact: true })
    .waitFor();
  await by("stop").click();
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]').value ===
      "停止后待发",
  );
  assert.equal(
    await page.evaluate(() =>
      window.fixture.sent.some((x) => x.text === "停止后待发"),
    ),
    false,
  );
  await by("composer-input").fill("");
  await by("settings").click();
  const settingsPage = by("settings-page");
  await settingsPage.getByRole("tab", { name: "外观", exact: true }).click();
  await settingsPage.getByRole("button", { name: "深色", exact: true }).click();
  await page.keyboard.press("Escape");
  await settingsPage.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.documentElement.dataset.theme === "dark",
  );
  await snap("03-review-dark");
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "detached" });
  // An initial error must be retriable without a pretend empty or a read-only
  // entry for unconfirmed children. The selected saved parent owns its result.
  await page.evaluate(() => {
    window.fixture.failChildren = true;
  });
  await revealProject("tools");
  await by("thread-thread-b").click();
  await page.getByText("无法读取子代理记录。").waitFor();
  assert.equal(await by("thread-agents").count(), 0);
  assert.equal(await page.getByText("此会话没有保存子代理记录。").count(), 0);
  await page.evaluate(() => {
    window.fixture.failChildren = false;
  });
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await page.getByText("无法读取子代理记录。").waitFor({ state: "hidden" });
  assert.equal(
    await by("thread-agents").count(),
    0,
    "confirmed empty has no entry or read error",
  );
  assert.equal(
    await page.getByRole("button", { name: "重试", exact: true }).count(),
    0,
  );
  await by("composer-input").fill("让子代理复核");
  await by("send").click();
  await by("stop").waitFor();
  await showSkills();
  await skillsDialog.getByText("qa-workflow", { exact: true }).waitFor();
  assert.equal(
    await insertChoices().count(),
    0,
    "active turn can browse without offering a draft shortcut",
  );
  await page.keyboard.press("Escape");

  const listReads = () =>
    page.evaluate(
      () =>
        window.fixture.childReads.filter(
          ([p, id]) => p === "tools" && id === "thread-b",
        ).length,
    );
  const beforeLongStream = await listReads();
  await page.evaluate(() => {
    for (let i = 0; i < 45; i++)
      window.fixture.emit("live-thread-b", {
        thread: "thread-b",
        type: "preview",
        text: "持续输出 " + i,
      });
  });
  await page.getByText("持续输出 44", { exact: true }).waitFor();
  assert.equal(
    await listReads(),
    beforeLongStream,
    "preview deltas do not rescan the catalog",
  );
  await page.evaluate(() => window.fixture.spawnChild());
  await by("thread-agents").waitFor();
  assert.equal(await listReads(), beforeLongStream + 1);
  await by("stop").waitFor();
  await by("thread-agents").click();
  await agentsDialog.getByRole("button", { name: /CLI 审计/ }).click();
  await agentsDialog
    .getByText("CLI 审计只属于 Tools 父会话。", { exact: true })
    .waitFor();
  assert.equal(
    await agentsDialog
      .getByText("第一位同名子代理：审查路由。", { exact: true })
      .count(),
    0,
  );
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await by("stop").click();
  await by("stop").waitFor({ state: "detached" });
  await releaseSession(page);
  await revealProject("orchard");
  await by("thread-thread-a").click();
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
  // Match a paused stream and a real native text selection, not an inactive
  // timeline polling assertion. In this renderer-only fixture the wire and
  // history cursor are synthetic; the rendered DOM, selection and scroll are not.
  await h("?reading=1");
  await by("thread-thread-a").click();
  const reading = page.getByLabel("会话记录", { exact: true });
  const olderButton = by("thread-history-more");
  await olderButton.waitFor();
  await by("composer-input").fill("开始阅读回归");
  await by("send").click();
  await by("stop").waitFor();
  await reading.getByText("历史锚点 26", { exact: true }).waitFor();
  await reading.evaluate((box) => (box.scrollTop = 0));
  await page.waitForFunction(
    () => document.querySelector(".timeline").scrollTop === 0,
  );
  const firstRow = reading.getByText("历史锚点 1", { exact: true });
  const readingY = (row) =>
    row.evaluate(
      (el) =>
        el.getBoundingClientRect().top -
        el.closest(".timeline").getBoundingClientRect().top,
    );
  const yBefore = await readingY(firstRow);
  await olderButton.click();
  await page.waitForFunction(() => window.fixture.olderHistoryPending());
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "preview",
      text: Array.from({ length: 45 }, (_, i) => "Competing append " + i).join(
        "\n\n",
      ),
    }),
  );
  await reading
    .getByText("Competing append 44", { exact: true })
    .waitFor({ state: "attached" });
  await page.evaluate(() => window.fixture.resolveOlderHistory());
  await reading
    .getByText("更早记录 20", { exact: true })
    .waitFor({ state: "attached" });
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  const displacedAnchor = Math.abs((await readingY(firstRow)) - yBefore);

  // Replace the transient preview with a committed target near the bottom,
  // select it as a reader would, then deliver another long preview.
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "assistant_committed",
      content: "Select this committed reply without jumping.",
    }),
  );
  const selectedReply = reading.getByText(
    "Select this committed reply without jumping.",
    { exact: true },
  );
  await selectedReply.waitFor();
  await reading.evaluate((box) => (box.scrollTop = box.scrollHeight));
  await page.waitForFunction(() => {
    const box = document.querySelector(".timeline");
    return box.scrollHeight - box.scrollTop - box.clientHeight < 3;
  });
  await selectedReply.evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    const selection = document.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
  });
  const selectedY = await readingY(selectedReply);
  const selectionText = (
    await page.evaluate(() => document.getSelection().toString())
  ).trim();
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "preview",
      text: Array.from({ length: 45 }, (_, i) => "While selecting " + i).join(
        "\n\n",
      ),
    }),
  );
  await reading
    .getByText("While selecting 44", { exact: true })
    .waitFor({ state: "attached" });
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  const displacedSelection = Math.abs(
    (await readingY(selectedReply)) - selectedY,
  );
  const actualSelection = (
    await page.evaluate(() => document.getSelection().toString())
  ).trim();

  await page.evaluate(() => document.getSelection().removeAllRanges());
  await by("thread-find-toggle").click();
  await by("thread-jump-latest").click();
  await page.waitForFunction(() => {
    const box = document.querySelector(".timeline");
    return box.scrollHeight - box.scrollTop - box.clientHeight < 3;
  });
  assert.equal(await page.evaluate(() => window.fixture.sent.length), 1);
  assert.ok(
    displacedAnchor < 3 &&
      displacedSelection < 3 &&
      actualSelection === selectionText &&
      selectionText.length > 0,
    "reading must preserve earlier-page anchor and selected text during live growth: " +
      JSON.stringify({
        displacedAnchor,
        displacedSelection,
        actualSelection,
        selectionText,
      }),
  );

  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "preview",
      text: Array.from({ length: 52 }, (_, i) => "Resumed follow " + i).join(
        "\n\n",
      ),
    }),
  );
  await reading.getByText("Resumed follow 51", { exact: true }).waitFor();
  await page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return t.scrollHeight - t.scrollTop - t.clientHeight < 3;
  });
  const phase = reading.getByTestId("runtime-status");
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", {
      type: "compaction_started",
      session: "other-fixture-session",
    }),
  );
  assert.equal(await phase.count(), 0, "ordinary execution needs only Stop");
  assert.ok(await by("stop").isVisible());
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", { type: "compaction_started" }),
  );
  await phase.getByText("正在压缩上下文", { exact: true }).waitFor();
  await page.evaluate(() => window.fixture.approval("live-thread-a", 9));
  await by("approve-once").waitFor();
  await phase.waitFor({ state: "hidden" });
  await page.evaluate(() =>
    window.fixture.emit("live-thread-a", { type: "turn_finishing" }),
  );
  assert.equal(
    await phase.count(),
    0,
    "the pending approval card is not duplicated",
  );
  await by("approve-once").click();
  await phase.getByText("正在收尾", { exact: true }).waitFor();
  assert.equal(
    await reading.getByText("正在压缩上下文", { exact: true }).count(),
    0,
  );
  await disclose("tools").click();
  await by("thread-thread-b").click();
  await page.getByText("Run tests", { exact: true }).waitFor();
  assert.equal(await page.getByText("更早记录 20", { exact: true }).count(), 0);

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
        "Skills only from the composer; safe ASCII tokens insert text without sending, and stale results never edit a different draft",
        "child discovery matches a saved parent and discards stale replies",
        "unknown child records are retriable; actual tool output reveals current-session records without polling during a long stream",
        "same-name child details each read their exact parent and child ID; failed list refresh preserves an identified browsable snapshot",
        "child dialog Escape returns in order to focused entry",
        "deferred streaming preserves an older read position",
        "precise read anchor through concurrent history load and stream; native selection holds, jump to latest resumes, and switching views cannot reuse the anchor",
        "compaction is a transient running label only for the current event identity; actual approval takes priority and finishing clears it",
        "compact review preserves dock, inline Escape, long-line layout",
        "no-project CTA and bounded auto-growing composer",
      ],
      reading: { displacedAnchor, displacedSelection },
      artifacts,
    }),
  );
} catch (error) {
  if (errors.length) console.error(errors);
  console.error(
    "fixture delivery state",
    await page.evaluate(() =>
      JSON.stringify({
        ui: window.fixture.ui(),
        sent: window.fixture.sent,
        draft: document.querySelector('[data-testid="composer-input"]')?.value,
      }),
    ),
  );
  throw error;
} finally {
  await context.close();
  await browser.close();
}
