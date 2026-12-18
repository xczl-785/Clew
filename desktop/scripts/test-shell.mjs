import { build } from "esbuild";
import { spawnSync } from "node:child_process";
await build({
  entryPoints: {
    "shell.test": "test/transport.test.ts",
    "peer-thread-bridge.test": "test/peer-thread-bridge.test.ts",
    "peer-transcript.test": "test/peer-transcript.test.ts",
    "background-notifications.test": "test/background-notifications.test.mjs",
    "user-images-main.test": "test/user-images-main.test.ts",
    "image-drafts.test": "test/image-drafts.test.ts",
    "shell-ui-persistence.test": "test/shell-ui-persistence.test.mjs",
    "delivery-coordinator.test": "test/delivery-coordinator.test.ts",
    "plugin-detail-copy.test": "test/plugin-detail-copy.test.mjs",
    "composer-delivery.test": "test/composer-delivery.test.ts",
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
      "dist/tests/peer-thread-bridge.test.cjs",
      "dist/tests/peer-transcript.test.cjs",
      "dist/tests/background-notifications.test.cjs",
      "dist/tests/user-images-main.test.cjs",
      "dist/tests/image-drafts.test.cjs",
      "test/desktop-type-boundary.test.mjs",
      "test/credential-input.test.mjs",
      "test/plugin-settings.test.mjs",
      "test/external-plugin-settings.test.mjs",
      "test/plugin-ux-surface.test.mjs",
      "test/builtin-plugin-skill-copy.test.mjs",
      "dist/tests/plugin-detail-copy.test.cjs",
      "dist/tests/shell-ui-persistence.test.cjs",
      "dist/tests/delivery-coordinator.test.cjs",
      "dist/tests/composer-delivery.test.cjs",
      "test/renderer/annotation-draft-owner.test.mjs",
      "test/browser-annotation-delivery.test.mjs",
    ],
    { stdio: "inherit" },
  ).status ?? 1,
);
