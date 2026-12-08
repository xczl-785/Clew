import assert from "node:assert/strict";
import {
  forkOperation,
  forkChoicesResult,
  forkResult,
} from "../../src/main/conversation-fork.ts";
assert.equal(
  forkOperation("51d67eb8-180a-42d1-84ee-4a628999a187"),
  "fork-51d67eb8-180a-42d1-84ee-4a628999a187",
);
for (const value of ["../thread", "arbitrary", "", null])
  assert.throws(() => forkOperation(value));
assert.deepEqual(
  forkChoicesResult({
    points: [{ sequence: 9, ordinal: 1, label: "First question" }],
    active: true,
    truncated: false,
  }),
  {
    points: [{ sequence: 9, ordinal: 1, label: "First question" }],
    active: true,
    truncated: false,
  },
);
assert.throws(() => forkChoicesResult({ points: [null], active: false }));
assert.throws(() =>
  forkChoicesResult({
    points: [{ sequence: 9, label: "missing ordinal" }],
    active: false,
  }),
);
assert.throws(() =>
  forkChoicesResult({
    points: [{ sequence: 0, ordinal: 1, label: "bad" }],
    active: false,
  }),
);
assert.deepEqual(forkResult({ threadId: "fork-one", cutoff: 9 }, "fork-one"), {
  threadId: "fork-one",
  cutoff: 9,
});
assert.throws(() => forkResult({ threadId: "another", cutoff: 9 }, "fork-one"));
assert.throws(() =>
  forkResult({ threadId: "fork-one", cutoff: 9 }, "fork-one", 8),
);
console.log("fork route boundary checks passed");
