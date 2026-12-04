import assert from "node:assert/strict";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, symlink, link, writeFile } from "node:fs/promises";
import { test } from "node:test";
import * as workspace from "../src/main/workspace-files.ts";

const tmp = process.env.CBA_QA_TMPDIR;
assert(path.isAbsolute(tmp ?? ""));
async function fixture(t) {
  const base = await mkdtemp(path.join(tmp, "external-preview-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const root = path.join(base, "project");
  await mkdir(root);
  assert.equal(
    typeof workspace.previewPickedExternalFile,
    "function",
    "the trusted picker can make a bounded snapshot",
  );
  return {
    base,
    root,
    read: (file) => workspace.previewPickedExternalFile(root, file),
  };
}

test("picked text and raster snapshots are bounded data, not source authority", async (t) => {
  const { base, read } = await fixture(t);
  const report = path.join(base, "diagnostic.log");
  await writeFile(report, "First line\nSecond line\n");
  assert.deepEqual(await read(report), {
    name: "diagnostic.log",
    preview: { kind: "text", size: 23, text: "First line\nSecond line\n" },
  });
  const html = path.join(base, "report.html");
  await writeFile(html, "<script>alert(1)</script>");
  assert.equal((await read(html)).preview.kind, "text");
  const raster = path.join(base, "image.png");
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jXioAAAAASUVORK5CYII=",
    "base64",
  );
  await writeFile(raster, png);
  assert.equal(
    (await read(raster)).preview.data,
    "data:image/png;base64," + png.toString("base64"),
  );
  await writeFile(raster, "<svg></svg>");
  assert.equal((await read(raster)).preview.kind, "unsupported");
  await writeFile(report, Buffer.alloc(256 * 1024 + 1));
  assert.equal((await read(report)).preview.kind, "large");
});

test("picked preview rejects aliases, directories and project paths", async (t) => {
  const { base, root, read } = await fixture(t);
  const blocked = /workspace_files_blocked/;
  const report = path.join(base, "report.txt");
  const inside = path.join(root, "inside.txt");
  await writeFile(report, "scope");
  await writeFile(inside, "project file");
  await assert.rejects(read(inside), blocked);
  await assert.rejects(read(base), blocked);
  await assert.rejects(read("file://" + report), blocked);
  const dir = path.join(base, "real");
  await mkdir(dir);
  await writeFile(path.join(dir, "report.txt"), "selected parent");
  if (process.platform !== "win32") {
    await symlink(dir, path.join(base, "alias"));
    await assert.rejects(read(path.join(base, "alias", "report.txt")), blocked);
    await symlink(report, path.join(base, "symlink.txt"));
    await assert.rejects(read(path.join(base, "symlink.txt")), blocked);
    const pipe = path.join(base, "pipe.txt");
    execFileSync("mkfifo", [pipe]);
    await assert.rejects(read(pipe), blocked);
  }
  await link(report, path.join(base, "hardlink.txt"));
  await assert.rejects(read(report), blocked);
});
