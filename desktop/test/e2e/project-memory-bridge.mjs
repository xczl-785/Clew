// Real Desktop query() -> real Rust desktop-data. Isolated HOME, no credentials.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtemp, mkdir, rm, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { pathToFileURL, fileURLToPath } from "node:url";
const bin = process.env.CLEW_MEMORY_BIN;
if (!bin) throw Error("Set CLEW_MEMORY_BIN to an isolated built Clew binary");
const temp = await mkdtemp(path.join(tmpdir(), "clew-memory-bridge-"));
const oldHome = process.env.HOME,
  oldProfile = process.env.USERPROFILE;
try {
  await mkdir(path.join(temp, "repo"));
  await mkdir(path.join(temp, "home"));
  process.env.HOME = path.join(temp, "home");
  process.env.USERPROFILE = process.env.HOME;
  const bundle = path.join(temp, "transport.mjs");
  await build({
    entryPoints: [
      fileURLToPath(new URL("../../src/main/transport.ts", import.meta.url)),
    ],
    outfile: bundle,
    bundle: true,
    platform: "node",
    format: "esm",
  });
  const { query } = await import(pathToFileURL(bundle).href);
  const repo = path.join(temp, "repo");
  const content = 'quoted "line"\\path\n'.repeat(12000);
  assert.ok(Buffer.byteLength(content) > 65536);
  await query(bin, {
    op: "projectMemory",
    repo,
    request: { op: "write", name: "large.md", content },
  });
  let offset = 0,
    read = "";
  do {
    const page = await query(bin, {
      op: "projectMemory",
      repo,
      request: { op: "read", name: "large.md", offset },
    });
    read += page.content;
    offset = page.nextOffset;
  } while (offset != null);
  assert.equal(read, content);
  const preview = await query(bin, {
    op: "projectMemory",
    repo,
    request: { op: "preview_promote", name: "large.md" },
  });
  assert.ok(preview.content.includes(content.trim()));
  const list = await query(bin, {
    op: "projectMemory",
    repo,
    request: { op: "list" },
  });
  assert.equal(
    await readFile(path.join(list.directory, "large.md"), "utf8"),
    content,
  );
  console.log(
    "PASS real Desktop query bridge: >64KiB escaped save, paginated full read, large AGENTS preview",
  );
} finally {
  if (oldHome === undefined) delete process.env.HOME;
  else process.env.HOME = oldHome;
  if (oldProfile === undefined) delete process.env.USERPROFILE;
  else process.env.USERPROFILE = oldProfile;
  await rm(temp, { recursive: true, force: true });
}
