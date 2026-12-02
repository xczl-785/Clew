import assert from "node:assert/strict";
import { test } from "node:test";
import { build } from "esbuild";
const { outputFiles } = await build({
  entryPoints: ["src/renderer/composer-paste.ts"],
  bundle: true,
  write: false,
  platform: "node",
  format: "esm",
});
const { pasteSummary, shouldFoldPaste } = await import(
  "data:text/javascript;base64," +
    Buffer.from(outputFiles[0].contents).toString("base64")
);
test("TUI-aligned paste threshold counts Unicode scalars, not UTF-16 units", () => {
  assert.equal(shouldFoldPaste("🙂".repeat(150)), false);
  assert.equal(shouldFoldPaste("🙂".repeat(151)), true);
  assert.deepEqual(pasteSummary("a\r\nb\rc"), { characters: 5, lines: 3 });
  assert.equal(shouldFoldPaste("a\nb"), false);
  assert.equal(shouldFoldPaste("a\nb\nc"), true);
});
