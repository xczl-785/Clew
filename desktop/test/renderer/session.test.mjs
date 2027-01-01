import test from "node:test";
import assert from "node:assert/strict";
import {
  fromWire,
  initial,
  historyItem,
  dispatchPolicy,
  failureHint,
} from "../../src/renderer/session.ts";
const ev = (seq, type, props = {}) => ({
  kind: "event",
  seq,
  event: { type, thread: "A", turn: 0, ...props },
});
test("zero IDs, duplicate and invalid approvals, cancellation and disconnect", () => {
  const s = fromWire(initial(), ev(1, "turn_started"));
  assert.equal(s.turn, 0);
  const ask = (id) => ({
    kind: "approval",
    request: { request_id: id, tool: "fixture" },
  });
  for (const id of [null, undefined, {}, "0", -2, 0.5, NaN, Infinity])
    assert.deepEqual(fromWire(s, ask(id)), s);
  const a = fromWire(s, ask(0));
  assert.equal(a.asks[0].request_id, 0);
  assert.strictEqual(fromWire(a, ask(0)), a);
  assert.equal(
    fromWire(a, { kind: "approval_failed", request_id: 0 }).asks.length,
    0,
  );
  assert.equal(
    fromWire(a, ev(2, "turn_result", { outcome: "cancelled" })).asks.length,
    0,
  );
  assert.equal(fromWire(a, { kind: "disconnected" }).asks.length, 0);
});
test("durable receipts deduplicate; lossy preview never resurrects a finished turn", () => {
  let s = fromWire(initial(), ev(1, "turn_started"));
  s = fromWire(s, ev(2, "input_recorded", { content: "你好" }));
  assert.equal(
    fromWire(s, ev(2, "input_recorded", { content: "你好" })).messages.length,
    1,
  );
  s = fromWire(s, ev(0, "preview", { text: "partial" }));
  assert.equal(s.preview, "partial");
  s = fromWire(s, ev(3, "assistant_committed", { content: "final" }));
  s = fromWire(s, ev(4, "turn_result", { outcome: "completed" }));
  assert.equal(s.preview, "");
  assert.strictEqual(fromWire(s, ev(0, "preview", { text: "stale" })), s);
});
test("queue follows real successful result, never trace, stale, cancelled, failed or disconnected", () => {
  for (const t of [
    "turn_completed",
    "turn_started",
    "turn_finishing",
    "assistant_committed",
  ])
    assert.equal(dispatchPolicy(ev(3, t), 2), "none");
  assert.equal(
    dispatchPolicy(ev(2, "turn_result", { outcome: "completed" }), 2),
    "none",
  );
  assert.equal(
    dispatchPolicy(ev(3, "turn_result", { outcome: "completed" }), 2),
    "next",
  );
  for (const outcome of ["cancelled", "failed", "unknown"])
    assert.equal(dispatchPolicy(ev(3, "turn_result", { outcome }), 2), "pause");
  assert.equal(dispatchPolicy({ kind: "disconnected" }, 2), "pause");
});
test("history drops routine transport markers, not genuine user text or failure; tool output collapsed", () => {
  const h = (kind, text) => historyItem({ id: "history:1", kind, text });
  assert.equal(h("status", "Turn started"), null);
  assert.ok(h("user", "Turn started"));
  assert.equal(h("status", "Turn failed: backend")?.kind, "status");
  assert.equal(h("status", "探索三个方向")?.kind, "process");
  const t = h("tool", 'patch · Completed\n{"file":"one"}');
  assert.match(t.text, /patch/);
  assert.doesNotMatch(t.text, /file/);
  assert.match(t.detail, /file/);
});

test("child catalog invalidation follows matching collaboration outputs and one relevant terminal", () => {
  let s = fromWire(initial(), ev(1, "turn_started"));
  s = fromWire(
    s,
    ev(2, "tool_invocation", { step: 1, call: 1, tool: "read_file" }),
  );
  s = fromWire(s, ev(3, "tool_output", { step: 1, call: 1 }));
  s = fromWire(s, ev(4, "turn_result", { outcome: "completed" }));
  assert.equal(s.childCatalogRevision, 0);

  s = fromWire(s, ev(5, "turn_started"));
  s = fromWire(
    s,
    ev(6, "tool_invocation", { step: 1, call: 1, tool: "spawn_agent" }),
  );
  assert.equal(s.childCatalogRevision, 0, "calls are not proof of children");
  s = fromWire(s, ev(7, "tool_output", { step: 1, call: 1, is_error: true }));
  assert.equal(
    s.childCatalogRevision,
    7,
    "even failed calls may leave a real persisted record",
  );
  s = fromWire(s, ev(8, "turn_completed"));
  assert.equal(s.childCatalogRevision, 8);
  s = fromWire(s, ev(9, "turn_result", { outcome: "completed" }));
  assert.equal(s.childCatalogRevision, 8, "completion fallback only once");
  assert.equal(s.childCatalogTouched, false);
});

test("live context phase requires the matching reliable thread/session/turn", () => {
  const identity = { thread: "A", session: "main", turn: 0 };
  const start = ev(2, "compaction_started", identity);
  const opened = fromWire(initial(), ev(1, "turn_started", identity));
  assert.equal(fromWire(initial(), start).contextCompaction, null);
  assert.equal(
    fromWire(opened, { ...start, seq: 0 }).contextCompaction.active,
    false,
  );
  for (const wrong of [
    { thread: "sibling" },
    { session: "child" },
    { turn: 1 },
    { turn: undefined },
  ]) {
    const ignored = fromWire(
      opened,
      ev(2, "compaction_started", { ...identity, ...wrong }),
    );
    assert.equal(ignored.contextCompaction.active, false);
    assert.equal(ignored.thread, identity.thread);
  }
  const compacting = fromWire(opened, start);
  assert.equal(compacting.contextCompaction.active, true);
  assert.equal(fromWire(compacting, start), compacting);
  assert.deepEqual(compacting.messages, []);
  for (const type of ["compaction_succeeded", "compaction_failed"]) {
    const finished = fromWire(compacting, ev(3, type, identity));
    assert.equal(finished.contextCompaction.active, false);
    assert.equal(finished.status, "running");
    assert.deepEqual(
      finished.messages.map((item) => item.statusFact),
      type === "compaction_succeeded" ? ["context-compacted"] : [],
    );
  }
  assert.equal(
    fromWire(compacting, ev(3, "compaction_retry_started", identity))
      .contextCompaction.active,
    true,
  );
});

test("context phase clears on session end or new turn even without a compaction result", () => {
  const identity = { thread: "A", session: "main", turn: 0 };
  const compacting = fromWire(
    fromWire(initial(), ev(1, "turn_started", identity)),
    ev(2, "compaction_started", identity),
  );
  for (const type of [
    "turn_finishing",
    "turn_completed",
    "turn_cancelled",
    "turn_failed",
    "turn_result",
  ]) {
    const settled = fromWire(compacting, ev(3, type, identity));
    assert.equal(settled.contextCompaction, null);
    assert.equal(
      fromWire(settled, ev(4, "compaction_started", identity))
        .contextCompaction,
      null,
    );
  }
  assert.equal(
    fromWire(compacting, { kind: "disconnected" }).contextCompaction,
    null,
  );
  const newTurn = fromWire(
    compacting,
    ev(3, "turn_started", { ...identity, turn: 1 }),
  );
  assert.equal(newTurn.contextCompaction.active, false);
  assert.equal(
    fromWire(newTurn, ev(4, "compaction_started", identity)).contextCompaction
      .active,
    false,
  );
});

const contextIdentity = { thread: "A", session: "ctx-main", turn: 0 };
const modelInput = {
  tokens: 48_000,
  input_capacity_tokens: 100_000,
  auto_compact_limit_tokens: 80_000,
  source: "hybrid",
};
const measured = (seq, props = {}) =>
  ev(seq, "context_tokens_measured", {
    ...contextIdentity,
    context: modelInput,
    ...props,
  });

test("only reliable current thread, session and turn may publish an input measurement", () => {
  assert.equal(initial().contextMeasurement, null);
  assert.equal(fromWire(initial(), measured(1)).contextMeasurement, null);
  const started = fromWire(initial(), ev(1, "turn_started", contextIdentity));
  assert.equal(started.contextMeasurement, null);
  assert.equal(fromWire(started, measured(0)).contextMeasurement, null);
  for (const bad of [
    { thread: "other" },
    { session: "other" },
    { turn: 1 },
    { turn: "0" },
  ]) {
    const ignored = fromWire(started, measured(3, bad));
    assert.equal(ignored.contextMeasurement, null);
    assert.equal(ignored.thread, "A");
  }
  const valid = fromWire(started, measured(3));
  assert.deepEqual(valid.contextMeasurement, {
    ...contextIdentity,
    tokens: 48_000,
    capacity: 100_000,
    compactionLimit: 80_000,
    source: "hybrid",
  });
  assert.equal(valid.messages.length, 0);
  assert.equal(dispatchPolicy(measured(3), 1), "none");
  assert.equal(fromWire(valid, measured(2, { context: null })), valid);
  assert.equal(fromWire(valid, measured(3, { context: null })), valid);
  assert.equal(
    fromWire(valid, measured(4, { session: "other" })).contextMeasurement,
    valid.contextMeasurement,
  );
  const idle = fromWire(
    valid,
    ev(4, "turn_result", { ...contextIdentity, outcome: "completed" }),
  );
  assert.equal(idle.contextMeasurement, valid.contextMeasurement);
  assert.equal(
    fromWire(idle, measured(5, { context: null })).contextMeasurement,
    valid.contextMeasurement,
  );
  assert.equal(
    fromWire(idle, { kind: "disconnected" }).contextMeasurement,
    null,
  );
});

test("new turns, compaction attempts, and disconnect invalidate the old context sample", () => {
  const settled = fromWire(
    fromWire(initial(), ev(1, "turn_started", contextIdentity)),
    measured(2),
  );
  for (const eventType of ["compaction_succeeded", "compaction_failed"]) {
    const compacting = fromWire(
      settled,
      ev(3, "compaction_started", contextIdentity),
    );
    assert.equal(compacting.contextMeasurement, null);
    assert.equal(fromWire(compacting, measured(4)).contextMeasurement, null);
    const compacted = fromWire(compacting, ev(5, eventType, contextIdentity));
    assert.equal(compacted.contextMeasurement, null);
    assert.equal(fromWire(compacted, measured(4)).contextMeasurement, null);
    assert.equal(
      fromWire(
        compacted,
        measured(6, {
          context: { ...modelInput, tokens: 18_000, source: "estimated" },
        }),
      ).contextMeasurement.tokens,
      18_000,
    );
  }
  const nextTurn = fromWire(
    settled,
    ev(3, "turn_started", { ...contextIdentity, turn: 1 }),
  );
  assert.equal(nextTurn.contextMeasurement, null);
  assert.equal(fromWire(nextTurn, measured(4)).contextMeasurement, null);
  const reconnected = fromWire(
    fromWire(settled, { kind: "disconnected" }),
    ev(3, "turn_started", { ...contextIdentity, session: "new-session" }),
  );
  assert.equal(fromWire(reconnected, measured(4)).contextMeasurement, null);
});

test("context numbers validate and are not fabricated when the measured event lacks a valid projection", () => {
  const valid = fromWire(
    fromWire(initial(), ev(1, "turn_started", contextIdentity)),
    measured(2),
  );
  for (const context of [
    undefined,
    {},
    { ...modelInput, tokens: -1 },
    { ...modelInput, tokens: 2 ** 53 },
    { ...modelInput, tokens: "48000" },
    { ...modelInput, input_capacity_tokens: 0 },
    { ...modelInput, source: "total_usage" },
  ]) {
    assert.equal(
      fromWire(valid, measured(3, { context })).contextMeasurement,
      null,
    );
  }
  const over = fromWire(
    valid,
    measured(3, {
      context: {
        ...modelInput,
        tokens: 120_000,
        auto_compact_limit_tokens: 100_001,
      },
    }),
  );
  assert.equal(over.contextMeasurement.tokens, 120_000);
  assert.equal(over.contextMeasurement.compactionLimit, undefined);
  const empty = fromWire(
    valid,
    measured(3, {
      context: {
        ...modelInput,
        tokens: 0,
        auto_compact_limit_tokens: undefined,
      },
    }),
  );
  assert.equal(empty.contextMeasurement.tokens, 0);
});

test("failure recovery is scoped to the first accepted input and a safe terminal kind", () => {
  const started = fromWire(
    initial(),
    ev(1, "turn_started", { session: "main" }),
  );
  const other = fromWire(
    started,
    ev(2, "input_recorded", {
      session: "wrong-session",
      content: "not the first input",
    }),
  );
  assert.equal(other.initialInput, null);
  const input = fromWire(
    other,
    ev(3, "input_recorded", {
      session: "main",
      content: "real user input",
    }),
  );
  const steer = fromWire(
    input,
    ev(4, "input_recorded", {
      session: "main",
      content: "steer",
    }),
  );
  const trace = fromWire(steer, ev(5, "turn_failed", { session: "main" }));
  const ended = fromWire(
    trace,
    ev(6, "turn_result", {
      outcome: "failed",
      failure_kind: "model_auth",
      diagnostic: "never shown",
    }),
  );
  assert.equal(ended.initialInput, "real user input");
  assert.match(failureHint(ended.failureKind), /认证/);
  assert.equal(ended.notice, "");
  const quota = fromWire(
    trace,
    ev(6, "turn_result", {
      outcome: "failed",
      failure_kind: "siwc_usage_limit",
    }),
  );
  assert.equal(quota.failureKind, "siwc_usage_limit");
  assert.match(failureHint(quota.failureKind), /共享用量已达上限/);
  const local = fromWire(
    trace,
    ev(6, "turn_result", {
      outcome: "failed",
      failure_kind: "model_configuration_unavailable",
      diagnostic: "private configuration detail",
    }),
  );
  assert.equal(local.failureKind, "model_configuration_unavailable");
  assert.match(failureHint(local.failureKind), /本次未发送到模型服务/);
  assert(!JSON.stringify(local).includes("private configuration detail"));
  const staleEffort = fromWire(
    trace,
    ev(7, "turn_result", {
      outcome: "failed",
      failure_kind: "reasoning_selection_stale",
    }),
  );
  assert.equal(staleEffort.failureKind, "reasoning_selection_stale");
  assert.match(failureHint(staleEffort.failureKind), /请选择可用档位/);
  const rules = fromWire(
    initial(),
    ev(1, "turn_result", {
      outcome: "failed",
      failure_kind: "project_instructions",
      diagnostic: "private rule path",
    }),
  );
  assert.equal(rules.initialInput, null);
  assert.equal(rules.failureKind, "project_instructions");
  assert.match(failureHint(rules.failureKind), /未发送到模型/);
  assert(!JSON.stringify(rules).includes("private rule path"));
  const reset = fromWire(
    ended,
    ev(7, "turn_started", { session: "main", turn: 1 }),
  );
  assert.equal(reset.initialInput, null);
  assert.equal(reset.failureKind, null);
  const unknown = fromWire(
    initial(),
    ev(1, "turn_result", {
      outcome: "failed",
      failure_kind: "untrusted response or unknown new kind",
    }),
  );
  assert.equal(unknown.failureKind, null);
  assert.match(failureHint(unknown.failureKind), /未收到具体原因/);
  assert.equal(unknown.initialInput, null);
});

test("live model projection tracks only reliable new turns of the same session", () => {
  const first = {
    thread: "A",
    session: "connected",
    turn: 4,
    model: {
      model: "actual-id",
      name: "Actual Model",
      reasoning: { mode: "enabled", effort: "high" },
      endpoint: "ignored",
    },
  };
  const started = fromWire(initial(), ev(1, "turn_started", first));
  const expected = {
    model: "actual-id",
    name: "Actual Model",
    reasoning: { mode: "enabled", effort: "high" },
  };
  assert.deepEqual(started.observedModel.value, expected);
  const ended = fromWire(
    started,
    ev(2, "turn_result", { turn: 4, outcome: "completed" }),
  );
  assert.deepEqual(ended.observedModel.value, expected);
  for (const data of [
    { thread: "B", turn: 5 },
    { session: "someone-else", turn: 5 },
    { turn: 4 },
    { turn: 3 },
  ]) {
    const foreign = fromWire(
      ended,
      ev(3, "turn_started", {
        ...first,
        ...data,
        model: { model: "not-this-run" },
      }),
    );
    assert.deepEqual(foreign.observedModel.value, expected);
    assert.equal(foreign.status, "idle");
    assert.equal(foreign.thread, "A");
  }
  assert.deepEqual(
    fromWire(ended, ev(0, "turn_started", { ...first, turn: 5 })).observedModel
      .value,
    expected,
  );
  const newer = fromWire(
    ended,
    ev(3, "turn_started", {
      ...first,
      turn: 5,
      model: {
        model: "next",
        reasoning: { mode: "service_default", effort: "not-a-real-level" },
      },
    }),
  );
  assert.deepEqual(newer.observedModel.value, {
    model: "next",
    name: "next",
    reasoning: { mode: "service_default" },
  });
  const absent = fromWire(
    newer,
    ev(4, "turn_started", { ...first, turn: 6, model: undefined }),
  );
  assert.equal(absent.observedModel.value, null);
  assert.equal(fromWire(newer, { kind: "disconnected" }).observedModel, null);
});
test("policy changes remove just the invalidated approval without a failure notice", () => {
  const pending = {
    ...initial(),
    asks: [{ request_id: 7 }, { request_id: 8 }],
  };
  const next = fromWire(pending, {
    kind: "approval_invalidated",
    request_id: 7,
  });
  assert.deepEqual(next.asks, [{ request_id: 8 }]);
  assert.equal(next.notice, pending.notice);
});

test("identical steers reconcile by active session, turn and ID without changing local slots", async () => {
  const { liveTranscript, previewSteer, removePendingSteer } =
    await import("../../src/renderer/session.ts");
  const wire = (seq, type, extras = {}) => ({
    kind: "event",
    seq,
    event: {
      type,
      thread: "qa-thread",
      session: "qa-session",
      turn: 1,
      ...extras,
    },
  });
  let s = fromWire(initial(), wire(1, "turn_started"));
  s = fromWire(s, wire(2, "input_recorded", { content: "original" }));
  s = previewSteer(s, 1, "first", "repeat text");
  s = previewSteer(s, 1, "second", "repeat text");
  assert.equal(s.messages.length, 1);
  s = fromWire(
    s,
    wire(3, "assistant_process_committed", { content: "intervening" }),
  );
  assert.deepEqual(
    liveTranscript(s).map((r) => r.id),
    ["e2", "steer:first", "steer:second", "e3"],
  );
  s = fromWire(
    s,
    wire(4, "input_recorded", {
      input_id: "second",
      content: "repeat text",
      session: "foreign-session",
    }),
  );
  assert.equal(s.steerPlacements.filter((p) => p.recordedId).length, 0);
  s = fromWire(
    s,
    wire(5, "input_recorded", { input_id: "second", content: "repeat text" }),
  );
  assert.deepEqual(
    liveTranscript(s)
      .filter((r) => r.id.startsWith("steer:"))
      .map((r) => [r.id, !!r.pendingSteer]),
    [
      ["steer:first", true],
      ["steer:second", false],
    ],
  );
  // The original RPC can resolve or reject late; the receipt is authoritative.
  s = removePendingSteer(s, "second");
  s = fromWire(s, wire(6, "turn_finishing"));
  s = fromWire(
    s,
    wire(7, "input_recorded", { input_id: "first", content: "repeat text" }),
  );
  assert.deepEqual(
    liveTranscript(s)
      .slice(0, 4)
      .map((r) => [r.id, !!r.pendingSteer]),
    [
      ["e2", false],
      ["steer:first", false],
      ["steer:second", false],
      ["e3", false],
    ],
  );
  assert.equal(liveTranscript(initial()).length, 0);

  s = fromWire(s, wire(8, "turn_completed"));
  s = fromWire(s, wire(9, "turn_started", { turn: 2 }));
  s = previewSteer(s, 2, "cancelled", "must not appear confirmed");
  s = fromWire(s, wire(10, "turn_result", { turn: 2, outcome: "cancelled" }));
  assert(!liveTranscript(s).some((r) => r.id === "steer:cancelled"));
});

test("GUI phase follows actual sampling, handoff to tools, new sampling and terminal", async () => {
  const wire = (seq, type) => ({
    kind: "event",
    seq,
    event: { type, thread: "qa-thread", session: "qa-session", turn: 1 },
  });
  let s = fromWire(initial(), wire(1, "turn_started"));
  assert.equal(s.activityHint, null);
  for (const [n, type, hint] of [
    [2, "model_requested", "thinking"],
    [3, "model_wait_threshold", "wait"],
    [4, "model_returned_tool_calls", "tools"],
    [5, "model_requested", "thinking"],
    [6, "model_wait_threshold", "wait"],
    [7, "tool_started", "tools"],
    [8, "model_requested", "thinking"],
    [9, "model_returned_final_answer", "committing"],
    [10, "turn_finishing", undefined],
  ]) {
    s = fromWire(s, wire(n, type));
    assert.equal(s.activityHint?.kind, hint);
  }
});

test("model failure reasons survive the wire without exposing provider diagnostics", () => {
  for (const [kind, message] of [
    ["model_empty_response", /正文或工具调用/],
    ["model_missing_terminal_event", /缺少完成事件/],
    ["model_incomplete_tool_identity", /标识或名称/],
    ["model_malformed_tool_arguments", /工具参数格式/],
    ["model_duplicate_tool_call_id", /重复使用/],
    ["model_provider_response_parse", /当前协议解析/],
    ["model_output_limit_reached", /输出达到上限.*截断.*继续/],
    ["model_context_window_exceeded", /上下文窗口上限/],
    ["model_refusal", /明确拒绝/],
    ["model_provider_paused", /服务明确暂停/],
    ["model_malformed_function_call", /服务报告函数调用格式有误/],
    ["model_history_projection_invalid", /会话历史/],
    ["model_stream_rate_limited", /响应流中报告了限流/],
    ["model_quota_exhausted", /额度已耗尽/],
    ["model_service_failed", /具体原因尚未识别/],
    ["model_invalid_response", /具体原因未明.*model_attempt_failure/],
  ]) {
    const ended = fromWire(
      initial(),
      ev(1, "turn_result", {
        outcome: "failed",
        failure_kind: kind,
        diagnostic: "never shown",
      }),
    );
    assert.equal(ended.failureKind, kind);
    assert.match(failureHint(ended.failureKind), message);
    assert.doesNotMatch(JSON.stringify(ended), /never shown/);
  }
});

test("optional session warnings stay visible without disabling submission", () => {
  const before = initial();
  const after = fromWire(before, ev(1, "session_notice", {message:"MCP unavailable; conversation can continue"}));
  assert.ok(after.messages.some((item) => item.kind === "status" && item.text.includes("MCP unavailable")));
  assert.equal(after.running, before.running);
  assert.equal(after.failed, before.failed);
  assert.deepEqual(fromWire(after, ev(1, "session_notice", {message:"duplicate"})), after);
});
