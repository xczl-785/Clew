import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cycleFind,
  normalizeFind,
  retainFind,
} from "../../src/renderer/conversation-find-model.ts";

test("literal folding uses the same whitespace and case semantics across scripts", () => {
  assert.equal(normalizeFind(" \t Clew  \n 对话　"), "clew 对话");
  assert.equal(normalizeFind("ΤΈΛΟΣ"), normalizeFind("τέλοσ"));
  assert.equal(normalizeFind(" （ .*　? ）  "), "（ .* ? ）");
});

test("select valid results and wrap without jumping when earlier pages prepend", () => {
  assert.equal(retainFind(["A", "B", "C"], "B"), "B");
  assert.equal(retainFind(["Z", "A", "B", "C"], "B"), "B");
  assert.equal(retainFind(["A", "C"], "B"), "A");
  assert.equal(cycleFind(["A", "B", "C"], "C", 1), "A");
  assert.equal(cycleFind(["A", "B", "C"], "A", -1), "C");
  assert.equal(cycleFind(["A"], "A", 1), "A");
  assert.equal(cycleFind([], "A", -1), null);
});
