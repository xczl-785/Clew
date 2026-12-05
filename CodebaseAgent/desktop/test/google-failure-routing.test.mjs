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

test("Vertex ADC failures separate repairable setup from transient and internal failures", () => {
  const scope = { thread: "thread-a", session: "session-a", turn: 1 };
  for (const [kind, repairable, message] of [
    [
      "vertex_adc_source_unavailable",
      true,
      /标准 Google ADC.*找不到|找不到.*标准 Google ADC/,
    ],
    ["vertex_adc_source_invalid", true, /格式/],
    ["vertex_adc_source_unsupported", true, /不受支持/],
    ["vertex_adc_token_unavailable", true, /令牌/],
    ["vertex_adc_token_temporarily_unavailable", false, /稍后/],
    ["vertex_adc_headers_invalid", false, /请求凭据/],
    ["vertex_adc_lease_unavailable", false, /本轮认证状态/],
  ]) {
    const state = fromWire(initial(), {
      kind: "event",
      seq: 1,
      event: {
        ...scope,
        type: "turn_result",
        outcome: "failed",
        failure_kind: kind,
        failure_service: "vertex-stable-id",
      },
    });
    assert.equal(state.failureKind, kind);
    assert.equal(state.failureService, repairable ? "vertex-stable-id" : null);
    assert.match(failureHint(state.failureKind), message);
    assert.doesNotMatch(failureHint(state.failureKind), /密钥无效|AIza/);
  }
});
