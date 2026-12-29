// Isolated UI regression for live wire facts; no real tokens or model service.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const chrome = process.env.CHROME_BIN;
assert(chrome, "Set CHROME_BIN to an isolated-use Chrome/Chromium executable");
const browser = await chromium.launch({
  executablePath: chrome,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
const errors = [];
try {
  const page = await browser.newPage({
    viewport: { width: 1330, height: 870 },
  });
  page.setDefaultTimeout(5000);
  page.on("pageerror", (error) => errors.push(error.stack || error.message));
  await page.addInitScript(() => {
    const project = { id: "fixture", path: "/fixture", name: "上下文夹具" };
    let receiver,
      sid = "",
      connection = 0,
      seq = 0;
    const sent = [];
    const emit = (type, value = {}) =>
      receiver?.({
        id: sid,
        frame: {
          kind: "event",
          seq: ++seq,
          event: {
            type,
            thread: "live-A",
            session: "active-session-" + connection,
            turn: 0,
            ...value,
          },
        },
      });
    window.contextFixture = {
      emit,
      sent,
      disconnect: () =>
        receiver?.({
          id: sid,
          frame: { kind: "disconnected", reason: "测试关闭" },
        }),
    };
    window.clew = {
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async () => {},
      projects: async () => [project],
      onBeforeClose: () => () => {},
      threads: async (_id, _offset, _size, archive) => ({
        threads: archive
          ? []
          : [{ id: "older", title: "保存的另一会话", updatedAt: 1 }],
        nextOffset: null,
      }),
      catalogRevision: async (id) => ({
        catalog: "a".repeat(64),
        project: id ? "b".repeat(64) : null,
      }),
      childAgents: async () => ({ items: [], truncated: false }),
      fileCandidates: async () => ({ status: "ready", items: [] }),
      archiveState: async () => "active",
      history: async () => ({
        entries: [{ id: "1", text: "历史无实时测量", kind: "assistant" }],
        before: null,
        archiveState: "active",
      }),
      settings: async () => ({
        diagnostic: "configured",
        profiles: [
          { id: "fixture", model: "fixture", credentialStatus: "not_required" },
        ],
        defaultProfile: "fixture",
        version: "1",
        permission: "ask",
      }),
      onFrame: (f) => {
        receiver = f;
        return () => {};
      },
      openSession: async (_project, threadId) => {
        sid = "running-fixture-" + ++connection;
        return { id: sid, projectId: project.id, threadId };
      },
      send: async (_sid, content) => {
        sent.push(content);
        emit("turn_started");
        emit("input_recorded", { content });
      },
      reviewFiles: async () => ({
        kind: "not-repo",
        files: [],
        truncated: false,
      }),
    };
  });
  const by = (id) => page.getByTestId(id);
  const input = by("composer-input");
  const trigger = by("composer-context");
  const tooltip = by("composer-context-tooltip");
  const detail = by("composer-context-measurement");
  const emit = (type, data = {}) =>
    page.evaluate(
      ([type, data]) => window.contextFixture.emit(type, data),
      [type, data],
    );
  const sample = (tokens, options = {}) =>
    emit("context_tokens_measured", {
      context: {
        tokens,
        input_capacity_tokens: 100_000,
        auto_compact_limit_tokens: 80_000,
        source: "hybrid",
        ...options,
      },
    });
  const text = (el) => el.innerText();
  const waitFocus = (id) =>
    page.waitForFunction(
      (id) => document.activeElement?.dataset.testid === id,
      id,
    );
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  await input.waitFor();
  assert.equal(
    await trigger.count(),
    0,
    "no model-name or default capacity guess",
  );
  await input.fill("当前上下文测试");
  await by("send").click();
  await page.waitForFunction(() => window.contextFixture.sent.length === 1);
  assert.equal(
    await trigger.count(),
    0,
    "even an established connection needs a measurement",
  );
  await sample(45_500);
  await trigger.waitFor();
  assert.match(await trigger.getAttribute("aria-label"), /46%/);
  await by("composer-model").focus();
  await page.keyboard.press("Shift+Tab");
  await waitFocus("composer-context");
  await tooltip.waitFor();
  assert.equal(await text(tooltip), "最近输入容量估计 46% · 45.5k / 100.0k");
  assert.match(await detail.textContent(), /不是会话累计用量/);
  assert.match(await detail.textContent(), /自动压缩阈值\s*80,000 token/);
  assert.match(await detail.textContent(), /估算输入 45,500 token/);
  assert.match(await detail.textContent(), /有效输入容量 100,000 token/);
  assert.match(await detail.textContent(), /混合估算/);
  await page.keyboard.press("Enter");
  assert.equal(
    await page.getByRole("dialog", { name: "上下文容量", exact: true }).count(),
    0,
  );
  await emit("compaction_started", { session: "unrelated-connection" });
  assert.equal(
    await trigger.count(),
    1,
    "foreign compaction must not affect the current sample",
  );
  await emit("compaction_started");
  await trigger.waitFor({ state: "hidden" });
  await tooltip.waitFor({ state: "hidden" });
  await waitFocus("composer-input");
  await sample(90_000);
  await emit("compaction_succeeded");
  assert.equal(
    await trigger.count(),
    0,
    "no old gauge during compaction or before next assembly",
  );
  await sample(12_000, {
    source: "estimated",
    auto_compact_limit_tokens: null,
  });
  await trigger.waitFor();
  assert(
    !(await tooltip.isVisible()),
    "replacement sample does not move hover or keyboard focus",
  );
  assert.match(await trigger.getAttribute("aria-label"), /12%/);
  await trigger.hover();
  await tooltip.waitFor();
  assert.match(await detail.textContent(), /输入 token 估算/);
  assert.doesNotMatch(await detail.textContent(), /自动压缩阈值/);
  await input.hover();
  await input.focus();
  for (const [width, height, theme] of [
    [820, 650, "light"],
    [680, 510, "dark"],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate((value) => {
      document.documentElement.dataset.theme = value;
    }, theme);
    const backdrop = page.getByRole("button", {
      name: "关闭侧栏",
      exact: true,
    });
    if (await backdrop.isVisible()) await backdrop.click();
    await sample(120_000);
    await trigger.hover();
    await tooltip.waitFor();
    assert.match(
      await trigger.getAttribute("aria-label"),
      /100% · 120.0k \/ 100.0k/,
    );
    assert.match(await detail.textContent(), /估算超出\s*20,000 token/);
    assert(
      await tooltip.evaluate((el) => {
        const r = el.getBoundingClientRect();
        return (
          r.top >= 0 &&
          r.left >= 0 &&
          r.right <= innerWidth &&
          r.bottom <= innerHeight &&
          document.documentElement.scrollWidth === innerWidth
        );
      }),
      "tooltip stays in viewport on narrow/dark",
    );
    await input.hover();
    await input.focus();
  }
  await page.setViewportSize({ width: 1330, height: 870 });
  if (!(await by("thread-older").isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("thread-older").click();
  await page.getByText("历史无实时测量").waitFor();
  assert.equal(
    await trigger.count(),
    0,
    "selection never reuses another session's meter",
  );
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .locator('button[title="当前上下文测试"]')
    .click();
  await trigger.waitFor();
  await page.evaluate(() => window.contextFixture.disconnect());
  await trigger.waitFor({ state: "hidden" });
  assert.deepEqual(await page.evaluate(() => window.contextFixture.sent), [
    "当前上下文测试",
  ]);
  assert.deepEqual(errors, []);
  await input.fill("重连后再测量");
  await by("send").click();
  await page.waitForFunction(() => window.contextFixture.sent.length === 2);
  assert.equal(
    await trigger.count(),
    0,
    "resume same thread through a new writer with no old gauge",
  );
  await sample(0);
  await trigger.waitFor();
  assert.match(await trigger.getAttribute("aria-label"), /0%/);
  assert.deepEqual(errors, []);
  console.log(
    "context-meter: sample, source, threshold, missing and stale state, compaction, over-cap, light/dark, focus, no accidental send pass",
  );
} catch (error) {
  console.error(errors);
  for (const page of browser.contexts().flatMap((context) => context.pages())) {
    console.error((await page.locator("body").innerText()).slice(-3000));
    console.error(await page.evaluate(() => window.contextFixture?.sent));
  }
  throw error;
} finally {
  await browser.close();
}
