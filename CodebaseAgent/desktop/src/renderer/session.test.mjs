import test from "node:test";
import assert from "node:assert/strict";
import { fromWire, initial, historyItem, dispatchPolicy } from "./session.ts";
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
    assert.deepEqual(finished.messages, []);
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
