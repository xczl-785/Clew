import test from "node:test";
import assert from "node:assert/strict";
import { fromWire, initial } from "../../src/renderer/session.ts";
import {
  toolStatusLabel,
  toolPresentation,
  activityMustStayVisible,
} from "../../src/renderer/activity.ts";
import { commandHistory } from "../../src/renderer/command-activity.ts";
const ev = (seq, type, extra = {}) => ({
  kind: "event",
  seq,
  event: {
    type,
    thread: "A",
    session: "S",
    turn: 1,
    step: 1,
    call: 1,
    ...extra,
  },
});
const fact = (extra = {}) => ({
  thread: "A",
  session: "S",
  source_turn: 1,
  source_step: 1,
  source_call_id: 1,
  process_id: "p1",
  state: "running",
  exit_code: null,
  stop_reason: null,
  resources_reclaimed: false,
  continuation: "notify",
  ...extra,
});
function started() {
  let s = fromWire(initial(), ev(1, "turn_started"));
  return fromWire(
    s,
    ev(2, "tool_invocation", { tool: "run_command", arguments: "{}" }),
  );
}
test("running continuation is not a completed process and remains visible after normal final", () => {
  let s = started();
  s = fromWire(
    s,
    ev(3, "tool_output", {
      content: JSON.stringify({ status: "running", process_id: "p1" }),
      is_error: false,
    }),
  );
  s = fromWire(s, ev(4, "turn_completed"));
  assert.equal(s.messages[0].activity.state, "running");
  assert.equal(toolStatusLabel(s.messages[0].activity), "后台运行中");
  assert.ok(activityMustStayVisible(s.messages[0]));
});
test("fact changes original source card after another turn; no extra message, foreign generation ignored", () => {
  let s = started();
  s = fromWire(s, ev(3, "command_activity", fact({ continuation: "resume" })));
  assert.equal(
    toolStatusLabel(s.messages[0].activity),
    "后台运行中 · 完成后继续",
  );
  s = fromWire(s, ev(4, "turn_completed"));
  s = fromWire(
    s,
    ev(5, "turn_started", { turn: 2, trigger: "command_completion" }),
  );
  s = fromWire(
    s,
    ev(
      6,
      "command_activity",
      fact({
        state: "exited",
        stop_reason: "completed",
        resources_reclaimed: true,
        exit_code: 7,
      }),
    ),
  );
  assert.equal(s.messages.length, 1);
  assert.equal(s.messages[0].activity.state, "failure");
  assert.equal(toolStatusLabel(s.messages[0].activity), "失败 · 退出码 7");
  const old = s.messages;
  s = fromWire(
    s,
    ev(7, "command_activity", fact({ session: "other", state: "running" })),
  );
  assert.deepEqual(s.messages, old);
});
test("late tool output cannot overwrite confirmed terminal; wait is recognizable", () => {
  let s = started();
  s = fromWire(
    s,
    ev(
      3,
      "command_activity",
      fact({
        state: "exited",
        stop_reason: "completed",
        resources_reclaimed: true,
        exit_code: 0,
      }),
    ),
  );
  s = fromWire(
    s,
    ev(4, "tool_output", {
      content: JSON.stringify({ status: "running", process_id: "p1" }),
    }),
  );
  assert.equal(s.messages[0].activity.state, "success");
  assert.equal(
    toolPresentation({ text: "wait_command" }).label,
    "等待命令结束",
  );
});
test("cold facts merge original cards and are not duplicate visible status rows", () => {
  const original = {
    id: "row7",
    kind: "tool",
    text: "run_command",
    turnKey: '["S",1]',
    activity: { state: "running", command: fact() },
  };
  const terminal = {
    id: "row10",
    kind: "command_activity",
    text: "",
    activity: {
      state: "failure",
      command: fact({
        state: "exited",
        stop_reason: "completed",
        exit_code: 9,
        resources_reclaimed: true,
      }),
    },
  };
  const rows = commandHistory([original, terminal]);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].activity.state, "failure");
  assert.equal(rows[0].activity.command.exit_code, 9);
});
test("lost connection is unknown, not live or completed; unconfirmed exit is rejected", () => {
  let s = started();
  s = fromWire(s, ev(3, "command_activity", fact()));
  s = fromWire(
    s,
    ev(
      4,
      "command_activity",
      fact({ state: "exited", stop_reason: "completed", exit_code: 0 }),
    ),
  );
  assert.equal(s.messages[0].activity.state, "running");
  s = fromWire(s, { kind: "disconnected" });
  assert.equal(s.messages[0].activity.state, "unknown");
  assert.equal(s.messages[0].activity.command.continuation, "notify");
});
