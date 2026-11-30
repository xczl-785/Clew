import { build } from "esbuild";
import { spawnSync } from "node:child_process";
await build({
  entryPoints: ["test/rich.test.tsx", "test/review.test.ts"],
  outdir: "dist/tests",
  outExtension: { ".js": ".cjs" },
  platform: "node",
  format: "cjs",
  bundle: true,
  jsx: "automatic",
  target: "node22",
  loader: { ".css": "empty" },
});
process.exit(
  spawnSync(
    process.execPath,
    ["--test", "dist/tests/rich.test.cjs", "dist/tests/review.test.cjs"],
    { stdio: "inherit" },
  ).status ?? 1,
);
