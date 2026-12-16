import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";

const { outputFiles } = await build({
  entryPoints: [
    fileURLToPath(
      new URL("../../src/renderer/composer-delivery.ts", import.meta.url),
    ),
  ],
  bundle: true,
  write: false,
  platform: "node",
  format: "cjs",
  target: "node22",
});
const module = { exports: {} };
new Function("module", "exports", outputFiles[0].text)(module, module.exports);
const {
  assignQueueIds,
  claimQueueSteer,
  queueItems,
  withQueue,
  settleQueueSteer,
  queueSteerAfterRestart,
  recoverDelivery,
  cancelledSteer,
} = module.exports;

const initial = () =>
  assignQueueIds(
    {
      drafts: { k: "typed later" },
      queuedDrafts: { k: ["same", "same", "/compact", "last"] },
      queuedKinds: { k: ["text", "text", "compact", "text"] },
    },
    (() => {
      let next = 0;
      return () => "id-" + ++next;
    })(),
  );
const scope = {
  connection: "peer",
  thread: "thread",
  session: "runtime",
  turn: 3,
};
const ids = (state) => queueItems(state, "k").map((x) => x.id);

test("only exact scope and existing stable row identity commit a promotion; same text is not identity", () => {
  const state = initial();
  const claimed = claimQueueSteer(state, "k", "id-2", scope);
  assert.deepEqual(ids(claimed), ids(state));
  assert.equal(claimed.drafts.k, "typed later");
  assert.equal(claimQueueSteer(claimed, "k", "id-1", scope), claimed);
  assert.equal(claimQueueSteer(state, "k", "id-3", scope), state);
  for (const wrong of [
    { ...scope, connection: "other" },
    { ...scope, session: "other" },
    { ...scope, thread: "other" },
    { ...scope, turn: 4 },
  ])
    assert.equal(
      settleQueueSteer(claimed, "k", { ...wrong, id: "id-2" }, "recorded"),
      claimed,
    );
  assert.equal(
    settleQueueSteer(claimed, "k", { ...scope, id: "id-1" }, "recorded"),
    claimed,
  );
  const confirmed = settleQueueSteer(
    claimed,
    "k",
    { ...scope, id: "id-2" },
    "recorded",
  );
  assert.deepEqual(ids(confirmed), ["id-1", "id-3", "id-4"]);
  assert.equal(
    settleQueueSteer(confirmed, "k", { ...scope, id: "id-2" }, "recorded"),
    confirmed,
  );
});

test("unknown outcome survives restart, cannot enter ordinary salvage, and exact non-delivery restores the original slot", () => {
  const state = initial();
  const target = { ...scope, id: "id-2" };
  const claimed = claimQueueSteer(state, "k", target.id, scope);
  assert.equal(cancelledSteer(claimed, "peer", "new"), undefined);
  assert.deepEqual(ids(recoverDelivery(claimed, "peer", "k")), ids(state));
  const restarted = queueSteerAfterRestart(claimed);
  assert.equal(restarted.queuedSteers.k.uncertain, true);
  assert.deepEqual(ids(restarted), ids(state));
  const notRecorded = settleQueueSteer(restarted, "k", target, "not_recorded");
  assert.deepEqual(ids(notRecorded), ids(state));
  assert.equal(notRecorded.queuedSteers.k, undefined);
  assert.equal(notRecorded.drafts.k, "typed later");
});

test("other edits preserve selected identity and the order of unrelated rows", () => {
  const state = initial();
  const target = { ...scope, id: "id-2" };
  const claimed = claimQueueSteer(state, "k", target.id, scope);
  const edited = withQueue(claimed, "k", [
    ...queueItems(claimed, "k").slice(1),
    { id: "fresh", text: "typed while waiting", kind: "text" },
  ]);
  const confirmed = settleQueueSteer(edited, "k", target, "recorded");
  assert.deepEqual(ids(confirmed), ["id-3", "id-4", "fresh"]);
  assert.equal(confirmed.drafts.k, "typed later");
  assert.deepEqual(ids(recoverDelivery(state, "peer", "k")), ["id-3"]);
});
