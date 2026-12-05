import test from "node:test";
import assert from "node:assert/strict";
import { initial, fromWire, failureHint } from "../src/renderer/session.ts";
test("Google repair binds only terminal source service, never a current picker", () => {
  let s = initial();
  const scope = { thread: "thread-a", session: "session-a", turn: 1 };
  s = fromWire(s, {
    kind: "event",
    seq: 1,
    event: { type: "turn_started", ...scope },
  });
  s = fromWire(s, {
    kind: "event",
    seq: 2,
    event: {
      type: "turn_result",
      ...scope,
      outcome: "failed",
      failure_kind: "google_authentication",
      failure_service: "source-service",
    },
  });
  assert.equal(s.failureService, "source-service");
  assert.match(failureHint(s.failureKind), /ADC/);
  const absent = fromWire(initial(), {
    kind: "event",
    seq: 1,
    event: {
      type: "turn_result",
      ...scope,
      outcome: "failed",
      failure_kind: "google_authentication",
    },
  });
  assert.equal(absent.failureService, null);
  s = fromWire(s, {
    kind: "event",
    seq: 3,
    event: { type: "turn_started", ...scope, turn: 2 },
  });
  assert.equal(s.failureService, null);
});
