import { strict as assert } from "node:assert";
import { test } from "node:test";
import { diffLines, visibleDiffLines } from "../src/renderer/review";

test("git header text cannot steal old/new line numbers from changed content", () => {
  const rows = diffLines(
    "diff --git a/work.ts b/work.ts\n--- a/work.ts\n+++ b/work.ts\n" +
      "@@ -4,3 +8,3 @@\n same\n--- literally deleted\n\\ No newline at end of file\n+++ literally added\n after\n",
  );
  assert.deepEqual(
    rows.map(({ old, now, kind }) => [old, now, kind]),
    [
      ["", "", "meta"],
      ["", "", "meta"],
      ["", "", "meta"],
      ["", "", "chunk"],
      ["4", "8", "context"],
      ["5", "", "del"],
      ["", "", "meta"],
      ["", "9", "add"],
      ["6", "10", "context"],
    ],
  );
});
test("new and deleted files, omitted counts, and an incomplete hunk remain honest", () => {
  const rows = diffLines(
    "@@ -0,0 +1 @@\n+new\n@@ -41 +0,0 @@\n-old\n@@ -45,5 +51,5 @@\n visible",
  );
  assert.deepEqual(
    rows.map(({ old, now, kind }) => [old, now, kind]),
    [
      ["", "", "chunk"],
      ["", "1", "add"],
      ["", "", "chunk"],
      ["41", "", "del"],
      ["", "", "chunk"],
      ["45", "51", "context"],
    ],
  );
  assert.deepEqual(diffLines(""), []);
});
test("redundant text-hunk headers are omitted; real lines and metadata are kept", () => {
  const meta =
    "diff --git a/renamed b/renamed\nold mode 100644\nnew mode 100755\nindex old..new\n--- a/file\n+++ b/file\n";
  const text =
    "@@ -4 +8 @@\n--- content\n\\ No newline at end of file\n+++ content\n";
  assert.deepEqual(
    visibleDiffLines(meta + text).map((x) => x.text),
    [
      "old mode 100644",
      "new mode 100755",
      "@@ -4 +8 @@",
      "--- content",
      "\\ No newline at end of file",
      "+++ content",
    ],
  );
  assert.deepEqual(visibleDiffLines(meta), diffLines(meta));
  assert.deepEqual(
    visibleDiffLines("rename from old\nrename to new\n"),
    diffLines("rename from old\nrename to new\n"),
  );
});
