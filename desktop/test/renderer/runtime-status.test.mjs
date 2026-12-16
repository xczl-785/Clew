import test from "node:test";
import assert from "node:assert/strict";
import {
  initial,
  historyItem,
  fromWire,
  runtimeStatusLabel,
  stopAccepted,
} from "../../src/renderer/session.ts";
import { projectTurnWork } from "../../src/renderer/activity.ts";
const event = (seq, type, extra = {}) => ({
  kind: "event",
  seq,
  event: {
    type,
    thread: "root",
    session: "session",
    turn: 1,
    step: 1,
    ...extra,
  },
});
const start = () =>
  fromWire(initial(), event(1, "turn_started", { step: null }));

test("manual and automatic compaction replace the previous request/tool phase and expose attempts", () => {
  for (const preceding of ["model_requested", "model_returned_tool_calls"]) {
    let s = fromWire(start(), event(2, preceding));
    s = fromWire(s, event(3, "compaction_started", { step: null }));
    assert.equal(s.activityHint?.kind, "compacting");
    assert.equal(runtimeStatusLabel(s), "正在压缩上下文");
    s = fromWire(
      s,
      event(4, "compaction_retry_scheduled", {
        step: null,
        failed_attempt: 1,
        delay_millis: 1000,
      }),
    );
    assert.match(runtimeStatusLabel(s), /压缩.*准备重试.*1/);
    s = fromWire(s, event(5, "compaction_wait_threshold", { step: null }));
    assert.equal(
      s.activityHint.kind,
      "retry_wait",
      "threshold during backoff must not erase retry",
    );
    s = fromWire(
      s,
      event(6, "compaction_retry_started", { step: null, attempt: 2 }),
    );
    assert.match(runtimeStatusLabel(s), /压缩.*重试.*2/);
    s = fromWire(s, event(7, "compaction_succeeded", { step: null }));
    assert.equal(s.contextCompaction.active, false);
    assert.equal(
      runtimeStatusLabel(s),
      null,
      "checkpoint replaces the separate completion hint",
    );
    assert.equal(
      s.messages.filter((item) => item.statusFact === "context-compacted")
        .length,
      1,
    );
    s = fromWire(s, event(8, "model_requested", { step: 2 }));
    assert.equal(runtimeStatusLabel(s), "正在思考");
  }
});

test("slow compaction and failure are phases, not a fabricated turn terminal", () => {
  let s = fromWire(start(), event(2, "compaction_started", { step: null }));
  s = fromWire(s, event(3, "compaction_wait_threshold", { step: null }));
  assert.match(runtimeStatusLabel(s), /压缩.*仍在等待/);
  s = fromWire(s, event(4, "compaction_failed", { step: null }));
  assert.equal(s.status, "running");
  assert.match(runtimeStatusLabel(s), /压缩失败/);
  s = fromWire(s, event(5, "turn_failed"));
  assert.equal(runtimeStatusLabel(s), null);
});

test("old session, turn, request and post-terminal events cannot resurrect or replace live phases", () => {
  let s = fromWire(start(), event(2, "model_requested", { step: 2 }));
  for (const [i, type, extra] of [
    [3, "model_wait_threshold", { session: "old" }],
    [4, "model_retry_started", { turn: 0, attempt: 2 }],
    [5, "model_wait_threshold", { step: 1 }],
    [6, "model_requested", { step: 1 }],
    [7, "turn_finishing", { session: "old" }],
    [8, "turn_failed", { turn: 0 }],
  ]) {
    s = fromWire(s, event(i, type, extra));
    assert.equal(runtimeStatusLabel(s), "正在思考", type);
    assert.equal(s.turn, 1);
  }
  s = fromWire(s, event(9, "model_returned_tool_calls", { step: 2 }));
  s = fromWire(s, event(10, "model_wait_threshold", { step: 2 }));
  assert.equal(s.activityHint?.kind, "tools");
  assert.equal(
    runtimeStatusLabel(s),
    null,
    "tool cards already carry execution",
  );
  s = fromWire(s, event(11, "turn_completed"));
  for (const type of [
    "model_requested",
    "model_retry_started",
    "model_wait_threshold",
    "compaction_started",
  ]) {
    s = fromWire(s, event(s.lastSeq + 1, type));
    assert.equal(s.activityHint, null);
    assert.equal(runtimeStatusLabel(s), null);
  }
});

test("approval, finishing, disconnect and other conversation remain separate owners", () => {
  const other = start();
  let s = fromWire(start(), event(2, "model_requested"));
  s = fromWire(s, {
    kind: "approval",
    request: { request_id: 1, tool: "run_command" },
  });
  assert.equal(
    runtimeStatusLabel(s),
    null,
    "approval card already carries the ask",
  );
  s = fromWire(s, { kind: "approval_invalidated", request_id: 1 });
  assert.equal(runtimeStatusLabel(s), "正在思考");
  s = fromWire(s, event(3, "turn_finishing"));
  assert.equal(runtimeStatusLabel(s), "正在收尾");
  s = fromWire(s, { kind: "disconnected" });
  assert.equal(runtimeStatusLabel(s), null);
  assert.equal(other.status, "running");
  assert.equal(other.activityHint, null);
});

test("ordinary backoff survives threshold and labels never infer model text or child execution", () => {
  let s = fromWire(start(), event(2, "model_requested"));
  s = fromWire(s, event(3, "model_retry_scheduled", { failed_attempt: 1 }));
  s = fromWire(s, event(4, "model_wait_threshold"));
  assert.equal(s.activityHint.kind, "retry_wait");
  s = fromWire(s, event(5, "model_retry_started", { attempt: 2 }));
  assert.match(
    runtimeStatusLabel(s, (_zh, en) => en),
    /Retrying.*2/,
  );
  s = fromWire(s, event(6, "model_returned_final_answer"));
  assert.match(runtimeStatusLabel(s), /保存回复/);
});

test("stop acceptance is not a cancellation terminal and a late ack cannot mark the next turn", () => {
  let s = stopAccepted(start(), 1);
  assert.equal(runtimeStatusLabel(s), "正在停止");
  assert.equal(s.status, "running");
  s = fromWire(s, event(2, "model_requested"));
  assert.equal(runtimeStatusLabel(s), "正在停止");
  s = fromWire(s, event(3, "turn_cancelled"));
  assert.equal(runtimeStatusLabel(stopAccepted(s, 1)), null);
  s = fromWire(s, event(4, "turn_started", { turn: 2 }));
  assert.equal(stopAccepted(s, 1).stopping, false);
});

test("only a matched durable compaction success becomes a saved presentation fact in wire order", () => {
  let s = fromWire(start(), event(2, "compaction_started", { step: null }));
  s = fromWire(s, event(3, "compaction_succeeded", { session: "stale" }));
  s = fromWire(s, event(4, "compaction_failed", { step: null }));
  assert.equal(s.messages.length, 0);
  s = fromWire(s, event(5, "compaction_started", { step: null }));
  const success = event(6, "compaction_succeeded", { step: null });
  s = fromWire(s, success);
  s = fromWire(s, success);
  s = fromWire(
    s,
    event(7, "input_recorded", {
      input_id: "first",
      content: "first persisted input",
    }),
  );
  s = fromWire(s, event(8, "turn_completed"));
  s = fromWire(s, event(9, "compaction_succeeded"));
  const saved = historyItem({
    id: "history:17",
    kind: "status",
    text: "Context compacted",
  });
  assert.equal(saved?.statusFact, "context-compacted");
  assert.equal(s.messages.length, 2);
  assert.equal(s.messages[0].statusFact, saved.statusFact);
  assert.equal(s.messages[1].text, "first persisted input");
  assert.equal(runtimeStatusLabel(s), null);
  const noOp = fromWire(
    start(),
    event(2, "turn_result", {
      outcome: "completed",
      task_kind: "compact",
      compacted: false,
    }),
  );
  assert.equal(noOp.outcome, "当前没有可压缩的内容");
  assert.deepEqual(noOp.messages, []);
});

test("checkpoint and intervening user/assistant replies stay outside the single work disclosure in event order", () => {
  let s = start();
  for (const [i, kind, fields] of [
    [2, "input_recorded", { input_id: "first", content: "Initial" }],
    [3, "assistant_process_committed", { content: "Work one" }],
    [4, "assistant_committed", { content: "Intermediate" }],
    [5, "input_recorded", { input_id: "follow-up", content: "Follow-up" }],
    [6, "compaction_started", { step: null }],
    [7, "compaction_succeeded", { step: null }],
    [8, "assistant_process_committed", { content: "Work two" }],
    [9, "assistant_committed", { content: "Final" }],
    [10, "turn_completed", {}],
  ])
    s = fromWire(s, event(i, kind, fields));
  const rows = projectTurnWork(s.messages, 0);
  assert.equal(rows.filter((row) => row.turnKey).length, 1);
  assert.deepEqual(
    rows.flatMap((row) =>
      row.groups.flatMap((group) =>
        group.activity ? [] : group.items.map((item) => item.text),
      ),
    ),
    ["Initial", "Intermediate", "Follow-up", "上下文已压缩", "Final"],
  );
});

test("real preview withdraws ordinary waiting but not compaction, saving or stopping", () => {
  let s = fromWire(start(), event(2, "model_requested"));
  s = fromWire(s, event(3, "model_wait_threshold"));
  assert.match(runtimeStatusLabel(s), /仍在等待/);
  s = fromWire(s, event(0, "preview", { text: "First streamed content" }));
  assert.equal(s.activityHint?.kind, "wait");
  assert.equal(runtimeStatusLabel(s), null);
  const process = fromWire(
    { ...s, preview: "" },
    event(0, "process_preview", { items: [{ content: "Streamed work" }] }),
  );
  assert.equal(runtimeStatusLabel(process), null);
  assert.equal(runtimeStatusLabel(stopAccepted(s, 1)), "正在停止");
  s = fromWire(s, event(4, "model_returned_final_answer"));
  assert.equal(runtimeStatusLabel(s), "正在保存回复");
  s = fromWire(s, event(5, "compaction_started", { step: null }));
  assert.equal(runtimeStatusLabel(s), "正在压缩上下文");
  s = fromWire(s, event(6, "compaction_wait_threshold", { step: null }));
  assert.match(runtimeStatusLabel(s), /压缩.*仍在等待/);
  s = fromWire(s, event(7, "turn_finishing", { step: null }));
  assert.equal(runtimeStatusLabel(s), "正在收尾");
});
