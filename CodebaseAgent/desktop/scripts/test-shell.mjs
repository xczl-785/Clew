import { build } from "esbuild";
import { spawnSync } from "node:child_process";
await build({
  entryPoints: {
    "shell.test": "test/transport.test.ts",
    "user-images-main.test": "test/user-images-main.test.ts",
    "image-drafts.test": "test/image-drafts.test.ts",
    "shell-ui-persistence.test": "test/shell-ui-persistence.test.mjs",
  },
  outdir: "dist/tests",
  outExtension: { ".js": ".cjs" },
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
      "dist/tests/user-images-main.test.cjs",
      "dist/tests/image-drafts.test.cjs",
      "test/desktop-type-boundary.test.mjs",
      "test/credential-input.test.mjs",
      "dist/tests/shell-ui-persistence.test.cjs",
    ],
    { stdio: "inherit" },
  ).status ?? 1,
);
