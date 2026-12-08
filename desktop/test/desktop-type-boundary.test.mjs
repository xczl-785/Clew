import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import ts from "typescript";

test("desktop shared, main and preload type graphs never import renderer internals", () => {
  const src = fileURLToPath(new URL("../src/", import.meta.url));
  const program = ts.createProgram(
    [
      "shared.ts",
      "main/index.ts",
      "preload.ts",
      "credential-preload.ts",
      "confirmation-preload.ts",
    ].map((file) => path.join(src, file)),
    {
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      types: [],
      noLib: true,
    },
  );
  const rendererFiles = program
    .getSourceFiles()
    .map((file) => path.relative(src, file.fileName))
    .filter((file) => file.startsWith("renderer" + path.sep));
  assert.deepEqual(rendererFiles, []);
});
