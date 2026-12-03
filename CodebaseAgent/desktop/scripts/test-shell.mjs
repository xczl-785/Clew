import { build } from "esbuild";
import { spawnSync } from "node:child_process";
await build({
  entryPoints: ["test/transport.test.ts"],
  outfile: "dist/tests/shell.test.cjs",
  platform: "node",
  format: "cjs",
  bundle: true,
  target: "node22",
});
process.exit(
  spawnSync(
    process.execPath,
    [
      "--test",
      "dist/tests/shell.test.cjs",
      "test/desktop-type-boundary.test.mjs",
    ],
    { stdio: "inherit" },
  ).status ?? 1,
);
