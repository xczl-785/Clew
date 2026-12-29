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
    const steers = [];
    let acceptSecondSteer, rejectThirdSteer;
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
      steerInputs: () => steers,
      ackSecond: () => acceptSecondSteer?.({ accepted: true }),
      rejectThird: () => rejectThirdSteer?.(new Error("steer_rejected")),
    };
    window.clew = {
      projects: async () => [project],
      readUI: async () => ({ theme: "light", drafts: {} }),
      saveUI: async () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      fileCandidates: async () => ({ status: "empty", items: [] }),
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
      send: async (_id, text, _skills, _scope, inputId) => {
        window.activityFixture.emit("turn_started");
        window.activityFixture.emit("input_recorded", {
          content: text,
          input_id: inputId,
        });
      },
      steer: async (sid, turn, text, _skills, inputId) => {
        if (sid !== "fixture-session" || turn !== (steers.length < 2 ? 4 : 7))
          throw Error("wrong turn");
        steers.push({ inputId, text });
        if (steers.length === 2)
          return new Promise((resolve) => {
            acceptSecondSteer = resolve;
          });
        if (steers.length === 3)
          return new Promise((_, reject) => {
            rejectThirdSteer = reject;
          });
        return { accepted: true };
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
  await tool
    .locator("[data-ui=disclosure-trigger]")
    .getByText("已排队", { exact: true })
    .waitFor();
  await emit("tool_review", { mode: "auto" });
  await tool
    .locator("[data-ui=disclosure-trigger]")
    .getByText("审查中", { exact: true })
    .waitFor();
  await emit("tool_started");
  await tool
    .locator("[data-ui=disclosure-trigger]")
    .getByText("执行中", { exact: true })
    .waitFor();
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
  await tool.locator("[data-ui=disclosure-trigger]").click();
  await tool.getByText("本轮净差异", { exact: true }).waitFor();
  await tool.getByText("差异不可用", { exact: true }).waitFor();
  assert.equal(
    await tool.getByText("+net", { exact: true }).count(),
    0,
    "inexact aggregate is not rendered as a diff",
  );
  await tool.getByText("自动审查", { exact: true }).waitFor();
  assert.match(await tool.innerText(), /部分差异不完整/);
  await emit("assistant_process_committed", {
    content: "Checking fixture files.",
  });
  await emit("tool_invocation", {
    step: 2,
    tool: "read_file",
    arguments: '{"path":"PRIVATE_ARGUMENT_MARKER"}',
  });
  await emit("tool_output", {
    step: 2,
    content: "PRIVATE_OUTPUT_MARKER",
    is_error: false,
  });
  const work = page.locator(".turn-work").last();
  const workScope = work.locator("..");
  await workScope.locator(".message.process").waitFor();
  assert.equal(await work.evaluate((el) => el.dataset.state === "open"), true);
  assert.equal(
    await workScope
      .locator(".message.process [data-ui=disclosure-trigger]")
      .count(),
    0,
  );
  assert.equal(
    await workScope
      .locator(".message-activity > [data-ui=disclosure-trigger]")
      .filter({ hasText: "read_file" })
      .innerText()
      .then((text) => /PRIVATE_ARGUMENT|PRIVATE_OUTPUT/.test(text)),
    false,
  );
  await emit("model_requested", { step: 3 });
  await emit("model_retry_scheduled", {
    step: 3,
    failed_attempt: 1,
    delay_millis: 500,
  });
  await by("composer-input").focus();
  await page.getByText(/准备重试/).waitFor();
  await emit("assistant_committed", { content: "Fixture complete." });
  await emit("turn_completed");
  await emit("turn_result", { outcome: "completed", elapsed_ms: 61000 });
  await page.getByText("耗时 1 分 1 秒").waitFor();
  await page.waitForTimeout(120);
  assert.equal(
    await work.evaluate((el) => el.dataset.state === "open"),
    false,
    "completed work auto-folds, final remains outside",
  );
  assert.equal(
    await page.getByText("Fixture complete.", { exact: true }).isVisible(),
    true,
  );
  await page.keyboard.press("Control+KeyF");
  await by("thread-find-input").fill("read_file");
  await page.waitForTimeout(180);
  assert.equal(
    await work.evaluate((el) => el.dataset.state === "open"),
    true,
    "Find reveals an already-rendered folded tool title",
  );
  assert.equal(await by("thread-find-count").innerText(), "1 / 1 条");
  await by("thread-find-input").fill("PRIVATE_ARGUMENT_MARKER");
  await page.waitForTimeout(180);
  assert.equal(await by("thread-find-count").innerText(), "无匹配");
  await by("thread-find-close").click();
  // A deliberate expansion during a later live turn must survive completion.
  await emit("turn_started", { turn: 2 });
  await emit("input_recorded", { turn: 2, content: "Second fixture turn" });
  await emit("assistant_process_committed", {
    turn: 2,
    content: "Second progress",
  });
  await page.getByText("Second progress", { exact: true }).waitFor();
  const manual = page.locator(".turn-work").last();
  await manual.locator(":scope > [data-ui=disclosure-trigger]").click();
  assert.equal(
    await manual.evaluate((el) => el.dataset.state === "open"),
    false,
  );
  await emit("assistant_process_committed", {
    turn: 2,
    content: "More progress",
  });
  assert.equal(
    await manual.evaluate((el) => el.dataset.state === "open"),
    false,
    "live events do not undo explicit folding",
  );
  await manual.locator(":scope > [data-ui=disclosure-trigger]").click();
  await by("composer-input").focus();
  await emit("assistant_committed", { turn: 2, content: "Second complete." });
  await emit("turn_result", {
    turn: 2,
    outcome: "completed",
    elapsed_ms: 1000,
  });
  await page.getByText("Second complete.", { exact: true }).waitFor();
  await page.waitForTimeout(100);
  assert.equal(
    await manual.evaluate((el) => el.dataset.state === "open"),
    true,
    "explicit expansion survives completion",
  );

  // Tool-less success uses only the runtime's recorded duration, once above the answer.
  const beforeToollessGroups = await page.locator(".turn-work").count();
  await emit("turn_started", { turn: 3 });
  await emit("input_recorded", { turn: 3, content: "Answer without tools" });
  await emit("assistant_committed", {
    turn: 3,
    content: "Toolless fixture answer.",
  });
  await emit("turn_result", {
    turn: 3,
    outcome: "completed",
    elapsed_ms: 23000,
  });
  await page.getByText("Toolless fixture answer.", { exact: true }).waitFor();
  assert.equal(await page.locator(".turn-work").count(), beforeToollessGroups);
  assert.equal(await page.getByText("耗时 23 秒", { exact: true }).count(), 1);
  const toollessDuration = page
    .locator(".turn-duration")
    .filter({ hasText: "耗时 23 秒" });
  assert.equal(
    await toollessDuration.evaluate((el) => el.closest(".turn-work") === null),
    true,
  );

  // A recorded mid-turn follow-up is a user message, not part of either work fold.
  await emit("turn_started", { turn: 4 });
  await emit("input_recorded", {
    turn: 4,
    content: "Keep the follow-up visible",
  });
  await emit("assistant_process_committed", {
    turn: 4,
    content: "Before follow-up progress",
  });
  const sameText = "IDENTICAL_STEERING_TEXT";
  const pending = page.locator("[data-pending-steer]");
  const entered = page.getByText(sameText, { exact: true });
  await by("composer-input").fill(sameText);
  await by("send").click();
  await pending.first().waitFor();
  await by("composer-input").fill(sameText);
  await by("send").click();
  await pending.nth(1).waitFor();
  await page.waitForFunction(
    () => window.activityFixture.steerInputs().length === 2,
  );
  const [first, second] = await page.evaluate(() =>
    window.activityFixture.steerInputs(),
  );
  assert.notEqual(first.inputId, second.inputId);
  const row = (id) => page.locator(`[data-steer-row="live:steer:${id}"]`);
  await emit("input_recorded", {
    turn: 4,
    input_id: second.inputId,
    content: sameText,
  });
  await row(second.inputId)
    .locator("[data-pending-steer]")
    .waitFor({ state: "hidden" });
  assert.equal(await entered.count(), 2);
  assert.equal(
    await row(first.inputId).locator("[data-pending-steer]").count(),
    1,
  );
  assert.equal(
    await row(second.inputId).locator("[data-pending-steer]").count(),
    0,
  );
  await page.evaluate(() => window.activityFixture.ackSecond());
  await emit("input_recorded", {
    turn: 4,
    input_id: first.inputId,
    content: sameText,
  });
  await pending.first().waitFor({ state: "hidden" });
  assert.equal(await entered.count(), 2);
  assert.equal(await pending.count(), 0);

  const [firstRow, secondRow] = await page
    .locator("[data-steer-row]")
    .evaluateAll((rows) => rows.map((r) => r.getAttribute("data-steer-row")));
  assert.deepEqual(
    [firstRow, secondRow],
    ["live:steer:" + first.inputId, "live:steer:" + second.inputId],
  );

  await emit("input_recorded", {
    turn: 4,
    content: "VISIBLE_MIDTURN_FOLLOWUP",
  });
  await emit("assistant_process_committed", {
    turn: 4,
    content: "After follow-up progress",
  });
  await page.getByText("After follow-up progress", { exact: true }).waitFor();
  await page.locator(".timeline").evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  await emit("assistant_committed", {
    turn: 4,
    content: "Follow-up fixture complete.",
  });
  await emit("turn_result", {
    turn: 4,
    outcome: "completed",
    elapsed_ms: 42000,
  });
  await page
    .getByText("Follow-up fixture complete.", { exact: true })
    .waitFor();
  await page.waitForTimeout(100);
  const followup = page
    .getByLabel("你", { exact: true })
    .filter({ hasText: "VISIBLE_MIDTURN_FOLLOWUP" });
  assert.equal(await followup.isVisible(), true);
  assert.equal(
    await followup.evaluate((el) => el.closest(".turn-work") === null),
    true,
  );
  const segments = page.locator(".turn-work");
  assert.equal(await segments.count(), beforeToollessGroups + 1);
  assert.equal(
    await segments
      .nth(beforeToollessGroups)
      .evaluate((el) => el.dataset.state === "open"),
    false,
  );
  const following = page.getByText("After follow-up progress", { exact: true });
  assert.equal(await following.isVisible(), false);
  await segments
    .nth(beforeToollessGroups)
    .locator(":scope > [data-ui=disclosure-trigger]")
    .press("Enter");
  await following.waitFor();
  assert(
    await followup.evaluate((el) => {
      const tail = el
        .closest(".turn-work-scope")
        ?.querySelector(".turn-work-continuation");
      return !!(
        tail &&
        el.compareDocumentPosition(tail) & Node.DOCUMENT_POSITION_FOLLOWING
      );
    }),
  );
  assert.equal(await page.getByText("耗时 42 秒", { exact: true }).count(), 1);

  // Terminal warnings retain the existing renderer boundary and do not acquire
  // a successful-completion label merely because the result has elapsed_ms.
  await emit("turn_started", { turn: 5 });
  await emit("input_recorded", { turn: 5, content: "Failure fixture" });
  await emit("assistant_process_committed", {
    turn: 5,
    content: "Failed-turn progress",
  });
  await emit("turn_result", {
    turn: 5,
    outcome: "failed",
    failure_kind: "model_unavailable",
    elapsed_ms: 86000,
  });
  const failed = page.locator('.turn-status[data-state="failed"]');
  await failed.waitFor();
  assert.equal(
    await failed.evaluate((el) => el.closest(".turn-work") === null),
    true,
  );
  assert.match(await failed.innerText(), /未能连接模型服务|等待超时/);
  assert.equal(
    await page.getByText("耗时 1 分 26 秒", { exact: true }).count(),
    0,
  );
  await emit("turn_started", { turn: 6 });
  await emit("input_recorded", { turn: 6, content: "Stop fixture" });
  await emit("assistant_process_committed", {
    turn: 6,
    content: "Stopped-turn progress",
  });
  await emit("turn_result", {
    turn: 6,
    outcome: "cancelled",
    elapsed_ms: 97000,
  });
  const stopped = page.locator('.turn-status[data-state="stopped"]');
  await stopped.waitFor();
  assert.equal(
    await stopped.evaluate((el) => el.closest(".turn-work") === null),
    true,
  );
  assert.equal(await stopped.innerText(), "已停止");
  assert.equal(
    await page.getByText("耗时 1 分 37 秒", { exact: true }).count(),
    0,
  );

  await by("thread-agents").click();
  const dialog = page.getByRole("dialog", { name: "子代理" });
  await dialog.getByLabel("查找子代理").fill("validation");
  assert.equal(await dialog.locator(".ext-child").count(), 1);
  await dialog.locator(".ext-child").click();
  await dialog.getByText("Committed progress", { exact: true }).waitFor();
  await page.evaluate(() => window.activityFixture.done());
  await dialog.getByText("Finished fixture audit", { exact: true }).waitFor();
  await dialog
    .locator(".message-activity [data-ui=disclosure-trigger]")
    .click();
  await dialog.getByText("调用参数", { exact: true }).waitFor();
  const out = process.env.CLEW_RENDERER_OUTPUT;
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
  await emit("turn_started", { turn: 7 });
  await emit("input_recorded", {
    turn: 7,
    content: "Reject one follow-up fixture",
  });
  await page
    .getByText("Reject one follow-up fixture", { exact: true })
    .waitFor();
  const rejectedText = "Rejected steer stays a draft";
  await by("composer-input").fill(rejectedText);
  await by("send").click();
  await pending.first().waitFor();
  await page.waitForFunction(
    () => window.activityFixture.steerInputs().length === 3,
  );
  await page.evaluate(() => window.activityFixture.rejectThird());
  await pending.first().waitFor({ state: "hidden" });
  await page.waitForFunction(
    (t) => document.querySelector('[data-testid="composer-input"]').value === t,
    rejectedText,
  );
  await emit("turn_result", { turn: 7, outcome: "cancelled" });
  assert.deepEqual(errors, []);
  console.log(
    "Activity real-renderer flow PASS: live→finished folding/manual intent/find reveal and hidden raw fields, toolless duration/mid-turn follow-up/failure/stopped visibility, lifecycle/receipt/patch/elapsed, scoped child search + live committed refresh, closed polling, 1180/680 dark.",
  );
} finally {
  await browser.close();
}
