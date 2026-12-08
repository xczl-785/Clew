import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import {
  editAccepted,
  editDraft,
  editReceipt,
  editRequest,
  messageActions,
} from "../../src/main/edit-sent-input.ts";
import {
  fromWire,
  initial,
  mergeMessageActions,
} from "../../src/renderer/session.ts";

const operationId = randomUUID(),
  inputId = randomUUID();
const scope = { thread: "thread", session: "session", turn: 1 };
const anchor = { sequence: 9, sessionId: "session", turnId: 1, inputId };
const raw = { anchor, text: "source", attachments: [], unavailableIndexes: [] };
assert.deepEqual(editDraft(raw, anchor), raw);
assert.throws(
  () => editDraft(raw, { ...anchor, sequence: 10 }),
  /edit_target_changed/,
);
assert.deepEqual(
  editRequest({
    anchor,
    operationId,
    inputId,
    text: "new",
    retainedIndexes: [],
    imageKeys: [],
  }).anchor,
  anchor,
);
assert.throws(
  () =>
    editRequest({
      anchor,
      operationId,
      inputId,
      text: "",
      retainedIndexes: [],
      imageKeys: [],
    }),
  /edit_invalid_input/,
);
assert.throws(
  () =>
    editRequest({
      anchor,
      operationId,
      inputId,
      text: "new",
      retainedIndexes: [0, 0],
      imageKeys: [],
    }),
  /edit_invalid_input/,
);
assert.deepEqual(editAccepted({ accepted: true }, operationId, inputId), {});
assert.deepEqual(
  editReceipt(
    { status: "committed", sequence: 2, operationId, inputId },
    operationId,
    inputId,
  ),
  { status: "committed", sequence: 2 },
);
assert.deepEqual(
  editReceipt(
    { status: "committed", sequence: 2, operationId, inputId },
    operationId,
    "other",
  ),
  { status: "unknown" },
);
let s = initial();
const apply = (seq, type, data) => {
  s = fromWire(s, { kind: "event", seq, event: { type, ...scope, ...data } });
};
apply(1, "turn_started", {});
apply(2, "input_recorded", { input_id: inputId, content: "original" });
apply(3, "assistant_committed", { step: 1, content: "not final" });
apply(4, "assistant_committed", { step: 3, content: "real final" });
assert.equal(s.messages.filter((row) => row.forkCutoff).length, 0);
s = mergeMessageActions(
  s,
  messageActions({
    actions: [
      { sessionId: "session", turnId: 1, editInput: anchor },
      { sessionId: "session", turnId: 1, stepId: 3, forkCutoff: 14 },
    ],
  }),
);
assert.deepEqual(s.messages[0].editInput, anchor);
assert.equal(s.messages[1].forkCutoff, undefined);
assert.equal(s.messages[2].forkCutoff, 14);
apply(5, "edit_committed", { turn: 2, sequence: 16, operationId, inputId });
assert.equal(s.messages.length, 0);
assert.equal(s.editSequence, 16);
apply(6, "turn_started", { turn: 2 });
apply(7, "input_recorded", {
  turn: 2,
  input_id: inputId,
  content: "replacement",
});
apply(8, "assistant_committed", { turn: 2, step: 1, content: "new response" });
assert.deepEqual(
  s.messages.map((row) => row.text),
  ["replacement", "new response"],
);
console.log(
  "edit wire validates exact receipts and preserves only the replacement overlay",
);
