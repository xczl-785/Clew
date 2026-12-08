import { test } from "node:test";
import assert from "node:assert/strict";
import {
  mkdtemp,
  mkdir,
  writeFile,
  rm,
  link,
  symlink,
  realpath,
} from "node:fs/promises";
import { join } from "node:path";
import {
  listWorkspaceFiles,
  searchWorkspaceFiles,
  previewWorkspaceFile,
  workspaceRevealPath,
} from "../src/main/workspace-files.ts";

async function fixture(t) {
  const base = process.env.CLEW_QA_TMPDIR;
  assert(base, "use an isolated CLEW_QA_TMPDIR");
  const temp = await mkdtemp(join(base, "fs-"));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const root = join(temp, "no-git");
  await mkdir(join(root, "子 目录"), { recursive: true });
  await mkdir(join(root, "second"));
  await mkdir(join(root, ".svn"));
  await writeFile(join(root, "README.md"), "## Test heading");
  await writeFile(join(root, "子 目录", "read me.txt"), "中文");
  await writeFile(join(root, "second", "read me.txt"), "second");
  await writeFile(join(root, "site.html"), "<script>never-run()</script>");
  await writeFile(join(root, "concealed.txt"), Buffer.from([0, 255]));
  await writeFile(join(root, ".svn", "ignored.txt"), "meta");
  await writeFile(join(root, "big.txt"), Buffer.alloc(1024 * 1024 + 3, 0x61));
  await writeFile(join(root, "report.pdf"), "%PDF-1.0");
  await writeFile(join(root, "fake.png"), "not a png");
  await writeFile(
    join(root, "picture.png"),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jMioAAAAASUVORK5CYII=",
      "base64",
    ),
  );
  return { root: await realpath(root), temp };
}
test("list/search ordinary directory by relative paths and names, with documented limits", async (t) => {
  const { root } = await fixture(t);
  assert.deepEqual(
    (await listWorkspaceFiles(root, "")).items.slice(0, 2).map((x) => x.kind),
    ["directory", "directory"],
  );
  assert.deepEqual((await listWorkspaceFiles(root, "子 目录")).items, [
    { path: "子 目录/read me.txt", kind: "file" },
  ]);
  assert.deepEqual(
    (await searchWorkspaceFiles(root, "read me")).items
      .map((x) => x.path)
      .sort(),
    ["second/read me.txt", "子 目录/read me.txt"].sort(),
  );
  assert.equal(
    (await searchWorkspaceFiles(root, "子 目录/read")).items[0].path,
    "子 目录/read me.txt",
  );
  assert.equal((await searchWorkspaceFiles(root, "ignored")).items.length, 0);
  await Promise.all(
    Array.from({ length: 550 }, (_, i) =>
      writeFile(join(root, "second", i + "-fixture.txt"), ""),
    ),
  );
  assert.equal((await listWorkspaceFiles(root, "second")).limited, true);
  const search = await searchWorkspaceFiles(root, "fixture");
  assert.equal(search.limited, true);
  assert(search.items.length <= 24);
});
test("bounded preview distinguishes Markdown and inert source from raster, oversized and unsupported", async (t) => {
  const { root } = await fixture(t);
  assert.equal(
    (await previewWorkspaceFile(root, "README.md")).kind,
    "markdown",
  );
  assert.deepEqual(await previewWorkspaceFile(root, "site.html"), {
    kind: "text",
    size: 28,
    text: "<script>never-run()</script>",
  });
  assert.equal(
    (await previewWorkspaceFile(root, "concealed.txt")).kind,
    "unsupported",
  );
  assert.equal(
    (await previewWorkspaceFile(root, "report.pdf")).kind,
    "unsupported",
  );
  assert.equal(
    (await previewWorkspaceFile(root, "fake.png")).kind,
    "unsupported",
  );
  assert.match(
    (await previewWorkspaceFile(root, "picture.png")).data,
    /^data:image\/png;base64,/,
  );
  assert.equal((await previewWorkspaceFile(root, "big.txt")).kind, "large");
  assert.match(await workspaceRevealPath(root, "report.pdf"), /report\.pdf$/);
});
test("native boundary rejects traversal, namespaced paths, streams, symlinks and an aliased root", async (t) => {
  const { root, temp } = await fixture(t);
  for (const path of [
    "/etc/passwd",
    "../outside",
    "second/../../outside",
    "C:secret",
    "\\\\server\\share",
    "README.md:stream",
    ".svn/ignored.txt",
    "second\\read me.txt",
  ]) {
    await assert.rejects(
      previewWorkspaceFile(root, path),
      /workspace_files_blocked/,
    );
    await assert.rejects(
      workspaceRevealPath(root, path),
      /workspace_files_blocked/,
    );
  }
  await assert.rejects(
    previewWorkspaceFile(root, "missing.txt"),
    /workspace_files_missing/,
  );
  if (process.platform !== "win32") {
    await writeFile(join(temp, "external.txt"), "not in project");
    await symlink(join(temp, "external.txt"), join(root, "external-link.txt"));
    await link(join(temp, "external.txt"), join(root, "shared-inode.txt"));
    await symlink(temp, join(root, "alias"));
    await symlink(root, join(temp, "alias-root"));
    await assert.rejects(
      previewWorkspaceFile(root, "external-link.txt"),
      /workspace_files_blocked/,
    );
    await assert.rejects(
      previewWorkspaceFile(root, "shared-inode.txt"),
      /workspace_files_blocked/,
    );
    await assert.rejects(
      listWorkspaceFiles(root, "alias"),
      /workspace_files_blocked/,
    );
    await assert.rejects(
      previewWorkspaceFile(root, "alias/external.txt"),
      /workspace_files_blocked/,
    );
    await assert.rejects(
      listWorkspaceFiles(join(temp, "alias-root"), ""),
      /workspace_files_blocked/,
    );
    assert.equal(
      (await searchWorkspaceFiles(root, "external-link")).items.length,
      0,
    );
  }
});
