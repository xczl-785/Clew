import assert from "node:assert/strict";
import { latestEditableInput } from "../../src/renderer/edit-input-target.ts";
import { checkedEditInputAnchor } from "../../src/edit-input-facts.ts";

const oldAnchor = {
  sequence: 4,
  inputId: "identical-text-a",
  sessionId: "s",
  turnId: 1,
};
const steerAnchor = {
  sequence: 8,
  inputId: "identical-text-b",
  sessionId: "s",
  turnId: 1,
};
const older = { id: "history:4", kind: "user", editInput: oldAnchor };
const steer = { id: "e8", kind: "user", editInput: steerAnchor };
const pending = {
  id: "steer:pending",
  kind: "user",
  pendingSteer: true,
  editInput: oldAnchor,
};
assert.deepEqual(latestEditableInput([older], [steer, pending]), {
  rowId: "e8",
  anchor: steerAnchor,
});
assert.deepEqual(latestEditableInput([older], [pending]), {
  rowId: "history:4",
  anchor: oldAnchor,
});
assert.equal(
  latestEditableInput([older], [steer, { id: "e9", kind: "user" }]),
  undefined,
);
assert.equal(
  latestEditableInput(
    [older],
    [{ ...steer, editInput: { ...steerAnchor, sequence: 1.1 } }],
  ),
  undefined,
);
assert.equal(
  checkedEditInputAnchor({ ...steerAnchor, sessionId: "" }),
  undefined,
);
console.log("edit input selects the last durable identity only");
