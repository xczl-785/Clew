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
  page.on(
    "pageerror",
    (e) => (console.error("PAGEERROR", e.message), errors.push(e.message)),
  );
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
    let holdQueuedSave, releaseQueuedSave;
    window.collaborationClaims = [];
    window.queuedStarts = [];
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
      emit: (type, data = {}) => {
        if (type === "turn_started") window.lastTurn = data.turn ?? 1;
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
        });
      },
      done: () => {
        childState = "idle";
      },
      reads: () => childRequests,
      steerInputs: () => steers,
      ackSecond: () => acceptSecondSteer?.({ accepted: true }),
      rejectThird: () => rejectThirdSteer?.(new Error("steer_rejected")),
      holdQueueWrite: () => {
        holdQueuedSave = true;
      },
      releaseQueueWrite: () => releaseQueuedSave?.(),
    };
    window.clew = {
      projects: async () => [project],
      readUI: async () => ({ theme: "light", drafts: {}, followUp: "queue" }),
      saveUI: async (state) => {
        const pending = Object.values(state.pendingInputs ?? {})
          .flat()
          .find((item) => item.text === "queue-save-first");
        if (!holdQueuedSave || !pending) return;
        holdQueuedSave = false;
        window.heldQueueId = pending.id;
        await new Promise((resolve) => {
          releaseQueuedSave = resolve;
        });
      },
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      onFrame: (f) => {
        receiver = f;
        return () => {};
      },
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async () => ({ catalog: "same", project: "same" }),
      fileCandidates: async () => ({ status: "empty", items: [] }),
      messageActions: async () => [],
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
      resumeCommandCompletion: async () => {
        window.commandClaims = (window.commandClaims || 0) + 1;
        return { accepted: false };
      },
      resumeCollaborationResult: async (id, session, resultId) => {
        window.collaborationClaims.push({ id, session, resultId });
        return { accepted: false };
      },
      send: async (_id, text, _skills, _scope, inputId) => {
        window.queuedStarts.push({ inputId, text });
        window.sentInputs = [...(window.sentInputs || []), text];
        const turn = (window.lastTurn || 0) + 1;
        window.activityFixture.emit("turn_started", { turn });
        window.activityFixture.emit("input_recorded", {
          content: text,
          turn,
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

  const fact = (more = {}) => ({
    source_turn: 1,
    source_step: 1,
    source_call_id: 1,
    process_id: "p1",
    state: "running",
    exit_code: null,
    stop_reason: null,
    resources_reclaimed: false,
    continuation: "resume",
    ...more,
  });
  await emit("tool_invocation", {
    tool: "run_command",
    arguments: '{"command":"sleep 1; exit 7"}',
  });
  await emit("tool_output", {
    content: JSON.stringify({ status: "running", process_id: "p1" }),
    is_error: false,
  });
  const card = page
    .locator(".message-activity")
    .filter({ hasText: "run_command" });
  await card.getByText("后台运行中", { exact: true }).waitFor();
  await emit("command_activity", fact());
  await card.getByText("后台运行中 · 完成后继续", { exact: true }).waitFor();
  await emit("tool_invocation", {
    call: 2,
    tool: "wait_command",
    arguments: '{"process_id":"p1"}',
  });
  await emit("tool_started", { call: 2 });
  await page.getByText("等待命令结束", { exact: true }).waitFor();
  await emit("tool_output", {
    call: 2,
    content: '{"status":"running","wait_timed_out":true}',
  });
  await emit("assistant_committed", {
    content: "后台任务继续，稍后处理结果。",
  });
  await emit("turn_completed");
  await emit("turn_result", { outcome: "completed" });
  await card.getByText("后台运行中 · 完成后继续", { exact: true }).waitFor();
  await by("new-thread").click();

  await by("composer-input").fill("Unrelated conversation draft");
  await emit(
    "command_activity",
    fact({
      state: "exited",
      resources_reclaimed: true,
      exit_code: 7,
      continuation: "notify",
    }),
  );
  assert.equal(
    await by("composer-input").inputValue(),
    "Unrelated conversation draft",
  );
  assert.equal(await card.count(), 0, "background result does not navigate");
  await by("thread-root").click();
  await card.getByText("失败 · 退出码 7", { exact: true }).waitFor();
  assert.equal(
    await page.evaluate(() => window.commandClaims || 0),
    0,
    "notify must not request continuation",
  );
  await page.screenshot({
    path: process.env.PROOF_DIR + "/terminal-original-card.png",
  });
  await emit("turn_started", { turn: 2 });
  await emit("tool_invocation", {
    turn: 2,
    tool: "run_command",
    arguments: "{}",
  });
  await emit(
    "command_activity",
    fact({ turn: 2, source_turn: 2, process_id: "p2" }),
  );
  await by("composer-input").fill("User queued work first");
  await by("send").click();
  await page.getByRole("region", { name: "待发消息" }).waitFor();
  await emit(
    "command_activity",
    fact({
      turn: 2,
      source_turn: 2,
      process_id: "p2",
      state: "exited",
      exit_code: 0,
      resources_reclaimed: true,
    }),
  );
  assert.equal(await page.evaluate(() => window.commandClaims || 0), 0);
  await emit("turn_completed", { turn: 2 });
  await emit("turn_result", { turn: 2, outcome: "completed" });
  await page.waitForFunction(() =>
    window.sentInputs?.includes("User queued work first"),
  );
  assert.equal(
    await page.evaluate(() => window.commandClaims || 0),
    0,
    "staged Queue gets the next user turn before auto claim",
  );
  await emit("turn_completed", { turn: 3 });
  await emit("turn_result", { turn: 3, outcome: "completed" });
  await page.waitForFunction(() => window.commandClaims === 1);
  await page
    .getByLabel("你", { exact: true })
    .getByText("User queued work first", { exact: true })
    .waitFor();
  assert.equal(
    await page.getByLabel("你", { exact: true }).count(),
    2,
    "claim does not synthesize a user message",
  );
  await emit("turn_started", { turn: 4 });
  for (const text of ["queue-save-first", "queue-save-second"]) {
    await by("composer-input").fill(text);
    await by("send").click();
  }
  const fifo = page.getByRole("region", { name: "待发消息" });
  await fifo.getByText("queue-save-second", { exact: true }).waitFor();
  await page.evaluate(() => window.activityFixture.holdQueueWrite());
  await emit("turn_completed", { turn: 4 });
  await emit("turn_result", { turn: 4, outcome: "completed" });
  await page.waitForFunction(() => !!window.heldQueueId);
  await emit("collaboration_result_offer", { result_id: "child-result-one" });
  assert.deepEqual(await page.evaluate(() => window.collaborationClaims), []);
  assert.equal(
    await page.evaluate(
      () =>
        window.queuedStarts.filter((x) => x.text === "queue-save-first").length,
    ),
    0,
  );
  await page.evaluate(() => window.activityFixture.releaseQueueWrite());
  await page.waitForFunction(() =>
    window.queuedStarts.some(
      (x) => x.inputId === window.heldQueueId && x.text === "queue-save-first",
    ),
  );
  // The first normal queued turn can sample the child result itself; no second claim.
  await emit("collaboration_result_offer", { result_id: null, session: null });
  await emit("turn_completed", { turn: 5 });
  await emit("turn_result", { turn: 5, outcome: "completed" });
  await page.waitForFunction(() =>
    window.sentInputs.includes("queue-save-second"),
  );
  await emit("turn_completed", { turn: 6 });
  await emit("turn_result", { turn: 6, outcome: "completed" });
  assert.deepEqual(await page.evaluate(() => window.collaborationClaims), []);
  assert.deepEqual(
    await page.evaluate(() =>
      window.queuedStarts
        .filter((x) => x.text.startsWith("queue-save-"))
        .map((x) => x.text),
    ),
    ["queue-save-first", "queue-save-second"],
  );
  await emit("collaboration_result_offer", { result_id: "child-result-two" });
  await page.waitForFunction(() => window.collaborationClaims.length === 1);
  assert.deepEqual(await page.evaluate(() => window.collaborationClaims), [
    { id: "fixture-session", session: "runtime", resultId: "child-result-two" },
  ]);
  assert.deepEqual(errors, []);
  console.log(
    "PASS real renderer: child Result cannot claim during FIFO persistence, same input ID and FIFO order, freshest idle offer explicitly claimed",
  );
  console.log(
    "PASS real renderer: continuation stays running beyond final; wait title; original nonzero terminal; notify zero resume IPC",
  );
} finally {
  await browser.close();
}
