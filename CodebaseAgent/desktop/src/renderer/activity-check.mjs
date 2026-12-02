// Isolated real renderer entry. Fixtures supply wire/data only, never a provider.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { mkdir } from "node:fs/promises";
const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN,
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
    viewport: { width: 1180, height: 800 },
  });
  page.setDefaultTimeout(7000);
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    const project = {
      id: "fixture",
      name: "Activity fixture",
      path: "/fixture",
    };
    let receiver,
      seq = 0,
      childState = "running",
      childRequests = 0;
    const children = [
      {
        id: "child-alpha",
        name: "Audit",
        state: "running",
        model: "fixture",
        task: "Inspect entry validation",
      },
      { id: "child-beta", name: "Audit", state: "restorable", model: null },
    ];
    window.activityFixture = {
      emit: (type, data = {}) =>
        receiver?.({
          id: "fixture-session",
          frame: {
            kind: "event",
            seq: ++seq,
            event: {
              thread: "root",
              session: "runtime",
              turn: 1,
              step: 1,
              call: 1,
              type,
              ...data,
            },
          },
        }),
      done: () => {
        childState = "idle";
      },
      reads: () => childRequests,
    };
    window.cba = {
      projects: async () => [project],
      readUI: async () => ({ theme: "light", drafts: {} }),
      saveUI: async () => {},
      onBeforeClose: () => () => {},
      onFrame: (f) => {
        receiver = f;
        return () => {};
      },
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async () => ({ catalog: "same", project: "same" }),
      settings: async () => ({
        profiles: [
          { id: "fixture", model: "fixture", credentialStatus: "not_required" },
        ],
        defaultProfile: "fixture",
        permission: "ask",
        version: "1",
      }),
      openSession: async () => ({
        id: "fixture-session",
        projectId: "fixture",
      }),
      send: async () => {
        window.activityFixture.emit("turn_started");
        window.activityFixture.emit("input_recorded", {
          content: "Inspect fixture",
        });
      },
      childAgents: async () => ({ items: [], truncated: false }),
      collaborationView: async (sid, parent, id, before) => {
        if (sid !== "fixture-session" || parent !== "root")
          throw Error("scope");
        childRequests++;
        if (!id)
          return {
            items: children.map((c) => ({
              ...c,
              state: c.id === "child-alpha" ? childState : c.state,
            })),
            truncated: false,
            authority: "parent_runtime_view",
          };
        return {
          child: {
            ...children.find((c) => c.id === id),
            state: id === "child-alpha" ? childState : "restorable",
          },
          entries: [
            {
              id: "child-tool",
              kind: "tool",
              text: "read_file",
              detail: "checked",
              activity: { state: "success", arguments: '{"path":"README.md"}' },
            },
            {
              id: "child-answer",
              kind: "assistant",
              text:
                childState === "idle"
                  ? "Finished fixture audit"
                  : "Committed progress",
            },
          ],
          before: null,
          authority: "parent_runtime_view",
          sequence: 5,
        };
      },
      threadPermission: async () => ({
        mode: "ask",
        version: 0,
        autoAvailable: true,
      }),
      permissionState: async () => ({
        mode: "ask",
        version: 0,
        autoAvailable: true,
      }),
      reviewFiles: async () => ({
        kind: "not-repo",
        files: [],
        truncated: false,
      }),
    };
  });
  const by = (id) => page.getByTestId(id),
    emit = (type, data = {}) =>
      page.evaluate(
        ([t, d]) => window.activityFixture.emit(t, d),
        [type, data],
      );
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  await by("composer-input").fill("Inspect fixture");
  await by("send").click();
  await page
    .getByLabel("你", { exact: true })
    .getByText("Inspect fixture", { exact: true })
    .waitFor();
  await emit("tool_invocation", {
    tool: "apply_patch",
    arguments: '{"patch":"*** Update File: entry.md"}',
  });
  const tool = page
    .locator(".message-activity")
    .filter({ hasText: "apply_patch" });
  await tool.locator("summary").getByText("已排队", { exact: true }).waitFor();
  await emit("tool_review", { mode: "auto" });
  await tool.locator("summary").getByText("审查中", { exact: true }).waitFor();
  await emit("tool_started");
  await tool.locator("summary").getByText("执行中", { exact: true }).waitFor();
  await emit("tool_output", {
    content: JSON.stringify({
      operation: "apply_patch",
      paths: ["entry.md"],
      exact: true,
      diff: "+safe",
      turn_diff: "+net",
      turn_diff_exact: false,
      truncated: true,
    }),
    is_error: false,
    approval: {
      mode: "auto",
      version: 3,
      decision: "approved",
      start_admitted: true,
      source: "automatic",
      risk: "low",
      authorization: "explicit",
      rationale: "Bounded fixture edit",
    },
  });
  await tool.locator("summary").click();
  await tool.getByText("本轮净差异", { exact: true }).waitFor();
  await tool.getByText("差异不可用", { exact: true }).waitFor();
  assert.equal(
    await tool.getByText("+net", { exact: true }).count(),
    0,
    "inexact aggregate is not rendered as a diff",
  );
  await tool.getByText("自动审查", { exact: true }).waitFor();
  assert.match(await tool.innerText(), /部分差异不完整/);
  await emit("model_retry_scheduled", { failed_attempt: 1, delay_millis: 500 });
  await page.getByText(/准备重试/).waitFor();
  await emit("assistant_committed", { content: "Fixture complete." });
  await emit("turn_completed");
  await emit("turn_result", { outcome: "completed", elapsed_ms: 61000 });
  await page.getByText("耗时 1 分 1 秒").waitFor();
  await by("thread-agents").click();
  const dialog = page.getByRole("dialog", { name: "子代理" });
  await dialog.getByLabel("查找子代理").fill("validation");
  assert.equal(await dialog.locator(".ext-child").count(), 1);
  await dialog.locator(".ext-child").click();
  await dialog.getByText("Committed progress", { exact: true }).waitFor();
  await page.evaluate(() => window.activityFixture.done());
  await dialog.getByText("Finished fixture audit", { exact: true }).waitFor();
  await dialog.locator(".message-activity summary").click();
  await dialog.getByText("调用参数", { exact: true }).waitFor();
  const out = process.env.CBA_RENDERER_OUTPUT;
  if (out) {
    await mkdir(out, { recursive: true });
    await page.screenshot({ path: out + "/b-child-live.png" });
  }
  await page.keyboard.press("Escape");
  await dialog.getByLabel("查找子代理").fill("child-beta");
  assert.equal(await dialog.locator(".ext-child").count(), 1);
  await page.keyboard.press("Escape");
  const before = await page.evaluate(() => window.activityFixture.reads());
  await page.waitForTimeout(1500);
  assert.equal(
    await page.evaluate(() => window.activityFixture.reads()),
    before,
    "closed panel stops polling",
  );
  for (const width of [1180, 680]) {
    await page.setViewportSize({ width, height: 800 });
    await page.evaluate(
      () => (document.documentElement.dataset.theme = "dark"),
    );
    await page.waitForTimeout(300);
    if (width < 750 && (await page.locator("[data-nav-drawer]").count()))
      await page.getByRole("button", { name: "关闭侧栏", exact: true }).click();
    await by("composer-input").waitFor({ state: "visible" });
    await page
      .getByText("Fixture complete.", { exact: true })
      .waitFor({ state: "visible" });
    await page.waitForTimeout(200);
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    assert(
      await page.evaluate(
        () => document.documentElement.scrollHeight <= innerHeight,
      ),
    );
    if (out) await page.screenshot({ path: out + `/b-activity-${width}.png` });
  }
  assert.deepEqual(errors, []);
  console.log(
    "Activity real-renderer flow PASS: lifecycle/receipt/patch/elapsed, scoped child search + live committed refresh, closed polling, 1180/680 dark.",
  );
} finally {
  await browser.close();
}
