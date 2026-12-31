// Run with: node test/e2e/hooks-native-query-check.mjs /absolute/path/to/clew
// Uses the production desktop-data transport, not a mocked window.clew.
import assert from "node:assert/strict";
import { mkdtemp, mkdir, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const bin = process.argv[2];
assert.ok(bin && path.isAbsolute(bin), "pass the native sidecar path");
const dir = await mkdtemp(path.join(tmpdir(), "clew-hook-native-query-"));
try {
  const home = path.join(dir, "home");
  const repo = path.join(dir, "repo");
  await mkdir(path.join(home, ".clew"), { recursive: true });
  await mkdir(path.join(repo, ".clew"), { recursive: true });
  process.env.HOME = home;
  process.env.USERPROFILE = home;
  const config = path.join(repo, ".clew", "hooks.json");
  await writeFile(config, '{"hooks":{}}');
  const { outputFiles } = await build({
    entryPoints: [
      fileURLToPath(new URL("../../src/main/transport.ts", import.meta.url)),
    ],
    bundle: true,
    platform: "node",
    format: "esm",
    write: false,
  });
  const { query } = await import(
    "data:text/javascript;base64," +
      Buffer.from(outputFiles[0].contents).toString("base64")
  );
  async function sources(change) {
    const reply = await query(bin, { op: "hooks", repo, change });
    assert.ok(Array.isArray(reply.sources));
    assert.deepEqual(
      reply.sources.map((source) => source.layer),
      ["global", "project", "local"],
    );
    return reply.sources;
  }
  let view = await sources();
  assert.equal(view[1].trusted, false);
  view = await sources({
    action: "trust",
    layer: "project",
    hash: view[1].hash,
  });
  assert.equal(view[1].trusted, true);
  await writeFile(config, '{"hooks":{}}\n');
  view = await sources();
  assert.equal(view[1].trusted, false);
  await assert.rejects(
    sources({ action: "trust", layer: "project", hash: "stale" }),
    { message: "version_conflict" },
  );
  view = await sources({
    action: "trust",
    layer: "project",
    hash: view[1].hash,
  });
  assert.equal(view[1].trusted, true);
  view = await sources({ action: "revoke", layer: "project" });
  assert.equal(view[1].trusted, false);
  view = await sources({ action: "enable", layer: "project", enabled: false });
  assert.equal(view[1].enabled, false);
  console.log(
    "native Hook desktop-data query: trust, hash change, revoke, disable passed",
  );
} finally {
  await rm(dir, { recursive: true, force: true });
}
