import { strict as assert } from "node:assert";
import test from "node:test";
import { peerTranscriptLinks } from "../src/renderer/peer-transcript.ts";
import type { Item } from "../src/renderer/session.ts";

const target = { threadId: "target", repo: "/fixture" };
const answer: Item = {
  id: "final",
  kind: "assistant",
  text: "I sent it",
  turnKey: "turn",
};
const tool = (dispatchId: string): Item => ({
  id: "tool:" + dispatchId,
  kind: "tool",
  text: "create_thread",
  turnKey: "turn",
  peerTarget: { ...target, dispatchId },
});
const read = (detail: object): Item => ({
  id: "explicit-read",
  kind: "tool",
  text: "read_thread",
  detail: JSON.stringify(detail),
});

test("source links move below their exact assistant answer even before results exist", () => {
  const first = tool("peer-first");
  assert.equal(peerTranscriptLinks([first]).moved.has(first.id), false);
  const result = peerTranscriptLinks([first, answer]);
  assert(result.moved.has(first.id));
  assert.deepEqual(result.links.get(answer.id), [
    { target: first.peerTarget, reply: undefined },
  ]);
});

test("a typed receipt for one dispatch does not complete another to the same thread", () => {
  const first = tool("peer-first"),
    second = tool("peer-second");
  const receipt: Item = {
    id: "history:peer:peer-result-peer-second",
    kind: "peer_thread",
    source_thread_id: target.threadId,
    text: "Peer task failed.\nSynthetic failure",
    is_result: true,
  };
  const nonReceipt: Item = {
    ...receipt,
    id: "live:peer:peer-result-peer-first",
    is_result: false,
  };
  const links = peerTranscriptLinks([
    first,
    second,
    answer,
    receipt,
    nonReceipt,
  ]).links.get(answer.id)!;
  assert.equal(links[0].reply, undefined);
  assert.deepEqual(links[1].reply, {
    state: "failed",
    text: "Synthetic failure",
  });
});

test("already-read excerpts can preview without pretending the pending dispatch finished", () => {
  const first = tool("peer-first");
  const result = peerTranscriptLinks([
    first,
    answer,
    read({
      thread_id: target.threadId,
      status: "running",
      dispatch: { dispatch_id: "peer-first", status: "queued", result: null },
      recent_replies: [{ text: "Previously delivered" }],
    }),
  ]);
  assert.deepEqual(result.links.get(answer.id)?.[0].reply, {
    state: "recent",
    text: "Previously delivered",
  });
  const wrong = peerTranscriptLinks([
    first,
    answer,
    read({
      thread_id: "different",
      recent_replies: [{ text: "wrong target" }],
    }),
  ]);
  assert.equal(wrong.links.get(answer.id)?.[0].reply, undefined);
});
