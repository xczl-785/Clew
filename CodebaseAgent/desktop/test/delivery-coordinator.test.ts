import assert from "node:assert/strict";
import test from "node:test";
import type { Body, QueuedSteerClaim, ShellUI } from "../src/shared";
import { createDeliveryCoordinator } from "../src/renderer/delivery-coordinator";
import {
  queueItems,
  queueSteerAfterRestart,
  reserveInput,
  withQueue,
} from "../src/renderer/composer-delivery";

const claim: QueuedSteerClaim = {
  id: "selected",
  connection: "alpha",
  thread: "alpha-thread",
  session: "primary",
  turn: 3,
};
const scope = {
  thread: claim.thread,
  session: claim.session,
  turn: claim.turn,
};
function fixture(initial: ShellUI = { drafts: {} }) {
  let state = initial;
  const trace: unknown[] = [];
  const coordinator = createDeliveryCoordinator({
    read: () => state,
    update: (change) => (state = change(state)),
    persistReceipt: () => trace.push(["persist", state]),
    attachSteeredSkills: (connection, draft) =>
      trace.push(["skills", connection, draft.text]),
    recordImages: (connection, input) =>
      trace.push(["image-receipt", connection, input]),
    holdQueueOnTerminal: (connection) => trace.push(["hold", connection]),
  });
  return { coordinator, trace, read: () => state };
}
function withClaim() {
  return withQueue({ drafts: {}, queuedSteers: { a: claim } }, "a", [
    { id: "before", text: "Same words", kind: "text" },
    { id: "selected", text: "Same words", kind: "text" },
    { id: "after", text: "Same words", kind: "text" },
  ]);
}

test("live input and deferred terminal belong to one connection and clear only on their scoped facts", () => {
  const source = { id: "input", sessionId: "alpha", text: "Keep exact draft" };
  const { coordinator, read, trace } = fixture(
    reserveInput({ drafts: { a: source.text } }, "a", source),
  );
  coordinator.beginAttempt("alpha", source.id);
  coordinator.beginAttempt("beta", "beta-input");
  assert.equal(coordinator.isManualStart(source), true);
  assert.equal(coordinator.bufferTerminal("absent", false, true), false);
  assert.equal(coordinator.bufferTerminal("alpha", false, true), true);
  assert.equal(coordinator.isWaiting("alpha"), true);
  coordinator.acceptDurableEvent("beta", {
    type: "input_recorded",
    input_id: source.id,
  });
  assert.equal(coordinator.isManualStart(source), true);
  assert.equal(read().pendingInputs?.a?.[0].id, source.id);
  assert.equal(coordinator.finishAttempt("beta"), undefined);
  assert.deepEqual(coordinator.finishAttempt("alpha"), {
    success: false,
    cancelled: true,
  });
  assert.equal(coordinator.finishAttempt("alpha"), undefined);
  assert.equal(coordinator.isManualStart(source), true);
  coordinator.acceptDurableEvent("alpha", {
    type: "input_recorded",
    input_id: source.id,
  });
  assert.equal(coordinator.isManualStart(source), false);
  assert.equal(
    coordinator.isManualStart({ id: "beta-input", sessionId: "beta" }),
    true,
  );
  assert.equal(read().pendingInputs?.a, undefined);
  assert.deepEqual(trace.at(-2), ["image-receipt", "alpha", source.id]);
  assert.equal(trace.filter((item: any) => item[0] === "hold").length, 0);
});

test("ACK, other connections/turns and same text cannot settle a queued Steer", () => {
  const { coordinator, read, trace } = fixture(withClaim());
  const receipt: Body = {
    ...scope,
    type: "input_recorded",
    input_id: claim.id,
  };
  coordinator.acceptDurableEvent("alpha", { ...receipt, type: "ack" });
  coordinator.acceptDurableEvent("beta", receipt);
  coordinator.acceptDurableEvent("alpha", { ...receipt, turn: 4 });
  coordinator.acceptDurableEvent("alpha", { ...receipt, input_id: "before" });
  assert.deepEqual(
    queueItems(read(), "a").map((item) => item.id),
    ["before", "selected", "after"],
  );
  assert.deepEqual(read().queuedSteers?.a, claim);
  coordinator.acceptDurableEvent("alpha", receipt);
  coordinator.acceptDurableEvent("alpha", receipt); // late duplicate fact
  assert.deepEqual(
    queueItems(read(), "a").map((item) => item.id),
    ["before", "after"],
  );
  assert.equal(read().queuedSteers?.a, undefined);
  assert.equal(trace.filter((item: any) => item[0] === "hold").length, 0);
});

test("scoped terminal leaves a not-delivered row in place; restart remains unconfirmed", () => {
  const { coordinator, read, trace } = fixture(withClaim());
  coordinator.acceptDurableEvent("beta", { ...scope, type: "turn_failed" });
  coordinator.acceptDurableEvent("alpha", { ...scope, type: "turn_result" });
  assert.deepEqual(read().queuedSteers?.a, claim);
  const reloaded = queueSteerAfterRestart(read());
  assert.equal(reloaded.queuedSteers?.a.uncertain, true);
  assert.deepEqual(queueItems(reloaded, "a"), queueItems(read(), "a"));
  assert.deepEqual(trace, []);
  coordinator.acceptDurableEvent("alpha", { ...scope, type: "turn_cancelled" });
  assert.deepEqual(trace[0], ["hold", "alpha"]);
  assert.equal(trace.length, 2);
  assert.equal(read().queuedSteers?.a, undefined);
  assert.deepEqual(
    queueItems(read(), "a").map((item) => item.id),
    ["before", "selected", "after"],
  );
});
