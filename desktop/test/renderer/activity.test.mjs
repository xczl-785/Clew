import test from "node:test";
import assert from "node:assert/strict";
import { initial, fromWire, historyItem } from "../../src/renderer/session.ts";
import { patchView, toolStatusLabel, elapsedLabel } from "../../src/renderer/activity.ts";
const event = (seq, type, extra = {}) => ({
  kind: "event",
  seq,
  event: {
    type,
    thread: "root",
    session: "s",
    turn: 1,
    step: 1,
    call: 1,
    ...extra,
  },
});
test("tool acceptance, review, actual start and structured receipt remain distinct", () => {
  let s = fromWire(initial(), event(1, "turn_started"));
  s = fromWire(
    s,
    event(2, "tool_invocation", {
      tool: "read_file",
      arguments: '{"path":"README.md"}',
    }),
  );
  assert.equal(s.messages[0].activity.state, "queued");
  assert.equal(s.messages[0].activity.arguments, '{"path":"README.md"}');
  s = fromWire(s, event(3, "tool_review", { mode: "auto" }));
  assert.equal(toolStatusLabel(s.messages[0].activity), "审查中");
  s = fromWire(s, event(4, "tool_started"));
  assert.equal(s.messages[0].activity.state, "running");
  const receipt = {
    mode: "auto",
    version: 1,
    start_admitted: false,
    source: "automatic",
    decision: "review_failed",
    failure: "timed_out",
  };
  s = fromWire(
    s,
    event(5, "tool_output", {
      content: "not executed",
      error: true,
      approval: receipt,
    }),
  );
  assert.deepEqual(s.messages[0].activity.approval, receipt);
  assert.equal(toolStatusLabel(s.messages[0].activity), "审查超时");
  const before = s.messages;
  s = fromWire(s, event(6, "tool_started", { thread: "other" }));
  assert.deepEqual(s.messages, before);
});
test("success elapsed is metadata on last answer only; unknown history never invents it", () => {
  let s = fromWire(initial(), event(1, "turn_started"));
  s = fromWire(s, event(2, "assistant_committed", { content: "one" }));
  s = fromWire(s, event(3, "assistant_committed", { content: "two" }));
  s = fromWire(
    s,
    event(4, "turn_result", { outcome: "completed", elapsed_ms: 133000 }),
  );
  assert.equal(s.messages[0].elapsedMs, undefined);
  assert.equal(s.messages[1].elapsedMs, 133000);
  assert.equal(elapsedLabel(133000), "耗时 2 分 13 秒");
  assert.equal(
    historyItem({ id: "h", kind: "assistant", text: "old" }).elapsedMs,
    undefined,
  );
});
test("turn patch projection uses confirmed paths, bounded output and explicit scope", () => {
  const p = patchView(
    "apply_patch",
    '{"patch":"*** Add File: wrong.md"}',
    JSON.stringify({
      operation: "apply_patch",
      paths: [],
      diff: "a",
      exact: false,
      turn_diff: "net",
      turn_diff_exact: false,
      truncated: true,
    }),
  );
  assert.deepEqual(p.paths, []);
  assert.equal(p.turnDiff, "net");
  assert.equal(p.turnExact, false);
  assert.equal(p.truncated, true);
  assert.equal(patchView("read_file", "", "{}"), null);
});
test("wait/retry status is observed, clears on new accepted output and terminal", () => {
  let s = fromWire(initial(), event(1, "turn_started"));
  s = fromWire(s, event(2, "model_requested"));
  s = fromWire(
    s,
    event(3, "model_retry_scheduled", { failed_attempt: 1, delay_millis: 500 }),
  );
  assert.equal(s.activityHint.kind, "retry_wait");
  s = fromWire(s, event(4, "assistant_committed", { content: "ok" }));
  assert.equal(s.activityHint, null);
});

test("turn groups never merge a different scope or hide a delivered message", async () => {
  const { groupActivity } = await import("../../src/renderer/activity.ts");
  const rows = [
    { id: "1", kind: "process", text: "p", turnKey: "s:1" },
    { id: "2", kind: "tool", text: "read", turnKey: "s:1" },
    { id: "3", kind: "assistant", text: "answer", turnKey: "s:1" },
    { id: "4", kind: "tool", text: "read", turnKey: "s:2" },
    { id: "5", kind: "tool", text: "legacy" },
  ];
  const groups = groupActivity(rows);
  assert.deepEqual(
    groups.map((g) => g.items.map((r) => r.id)),
    [["1", "2"], ["3"], ["4"], ["5"]],
  );
  assert.deepEqual(
    groups.map((g) => g.activity),
    [true, false, true, false],
  );
});
test("malformed patch output never becomes a confirmed change", () => {
  for (const output of [
    "null",
    "[]",
    '{"operation":"apply_patch","future":true}',
    '{"operation":"apply_patch","exact":true,"diff":null,"turn_diff_exact":false,"turn_diff":false}',
  ]) {
    const p = patchView("apply_patch", "{}", output);
    assert.equal(p.confirmed, false);
  }
});

test("transcript work folding never owns follow-ups, approval, warnings or actual patches", async () => {
  const { groupActivity } = await import("../../src/renderer/activity.ts");
  const rows = [
    { id: "p", kind: "process", text: "Inspect", turnKey: "s:1" },
    {
      id: "c",
      kind: "tool",
      text: "read_file",
      turnKey: "s:1",
      activity: { state: "success" },
    },
    { id: "u", kind: "user", text: "Also check the error", turnKey: "s:1" },
    { id: "q", kind: "process", text: "Continuing", turnKey: "s:1" },
    {
      id: "a",
      kind: "tool",
      text: "run_command",
      turnKey: "s:1",
      activity: { state: "awaiting_approval" },
    },
    {
      id: "f",
      kind: "tool",
      text: "run_command",
      turnKey: "s:1",
      activity: { state: "failure" },
    },
    {
      id: "missing",
      kind: "tool",
      text: "result missing",
      turnKey: "s:1",
      activity: { state: "unknown" },
    },
    {
      id: "patch",
      kind: "tool",
      text: "apply_patch",
      turnKey: "s:1",
      detail: JSON.stringify({
        operation: "apply_patch",
        exact: true,
        diff: "+checked",
        turn_diff_exact: true,
        turn_diff: "+checked",
      }),
    },
    {
      id: "answer",
      kind: "assistant",
      text: "Done",
      turnKey: "s:1",
      elapsedMs: 51000,
    },
  ];
  const groups = groupActivity(rows);
  assert.deepEqual(
    groups.filter((g) => g.activity).map((g) => g.items.map((i) => i.id)),
    [["p", "c"], ["q"]],
  );
  assert.deepEqual(
    groups.flatMap((g) => g.items).map((i) => i.id),
    rows.map((i) => i.id),
  );
});

test("tool summaries keep searchable identity without exposing raw invocation arguments", async () => {
  const { toolPresentation } = await import("../../src/renderer/activity.ts");
  assert.deepEqual(toolPresentation({ text: "constructor" }), {
    label: "constructor",
    technical: "",
  });
  assert.deepEqual(
    toolPresentation({
      text: "run_command",
      activity: {
        state: "success",
        arguments: '{"command":"git status\\n--short"}',
      },
    }),
    {
      label: "运行命令",
      technical: "run_command",
    },
  );
  assert.deepEqual(
    toolPresentation({
      text: "read_file",
      activity: { state: "queued", arguments: '{"path":"src/index.ts"}' },
    }),
    {
      label: "读取文件",
      technical: "read_file",
    },
  );
  assert.deepEqual(
    toolPresentation({
      text: "run_command",
      activity: { state: "queued", arguments: '{"command":' },
    }),
    {
      label: "运行命令",
      technical: "run_command",
    },
  );
  assert.deepEqual(toolPresentation({ text: "unknown_tool" }), {
    label: "unknown_tool",
    technical: "",
  });
});

test("one turn heading counts all loaded operations across folds, failures and sources", async () => {
  const { projectTurnWork } = await import("../../src/renderer/activity.ts");
  const turnKey = '["fixed-session",3]';
  const r = (id, kind, extra = {}) => ({ id, kind, turnKey, ...extra });
  const rows = [
    r("history:commentary", "process"),
    r("history:ok", "tool", { activity: { state: "success" } }),
    r("history:failed", "tool", { activity: { state: "failure" } }),
    { id: "unscoped", kind: "user" },
    r("live:later", "tool", { activity: { state: "success" } }),
    r("live:answer", "assistant", { elapsedMs: 78000 }),
    r("next:ok", "tool", { turnKey: '["fixed-session",4]' }),
    { id: "legacy", kind: "tool" },
  ];
  for (const first of [0, 2, 3]) {
    const scopes = projectTurnWork(rows, first);
    const summaries = scopes.filter((g) => g.turnKey);
    assert.equal(summaries.length, 2);
    assert.equal(summaries[0].count, 3);
    assert.equal(summaries[0].elapsedMs, 78000);
    assert.deepEqual(
      scopes.flatMap((s) => s.groups.flatMap((p) => p.items.map((i) => i.id))),
      rows.slice(first).map((r) => r.id),
    );
    for (const id of ["history:failed", "unscoped", "legacy"]) {
      const group = scopes
        .flatMap((s) => s.groups)
        .find((p) => p.items.some((i) => i.id === id));
      if (group) assert.equal(group.activity, false);
    }
  }
});
