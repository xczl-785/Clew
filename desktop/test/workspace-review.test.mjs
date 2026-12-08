import assert from "node:assert/strict";
import { test } from "node:test";
import {
  mkdtemp,
  mkdir,
  writeFile,
  readFile,
  rm,
  symlink,
  lstat,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import {
  reviewFiles,
  reviewPatch,
  openReviewFile,
  editorCommands,
} from "../src/main/workspace-review.ts";
const git = (root, args) =>
  execFileSync(
    "git",
    [
      "-c",
      "user.name=Clew test",
      "-c",
      "user.email=fixture@invalid.test",
      "-c",
      "commit.gpgSign=false",
      ...args,
    ],
    { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] },
  );
async function fixture(t) {
  const scratch = await mkdtemp(join(tmpdir(), "cba-review-fixture-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  const repo = join(scratch, "project");
  await mkdir(repo);
  git(repo, ["init", "-q"]);
  await writeFile(join(repo, "base.txt"), "start\n");
  git(repo, ["add", "base.txt"]);
  git(repo, ["commit", "-qm", "start"]);
  return { scratch, repo };
}
test("real project diff covers staged, unstaged, untracked, binary, missing and path boundaries", async (t) => {
  const { repo, scratch } = await fixture(t);
  await writeFile(join(repo, "base.txt"), "staged\n");
  git(repo, ["add", "base.txt"]);
  await writeFile(join(repo, "base.txt"), "final\n");
  await writeFile(join(repo, "-[file].txt"), "fresh\n");
  await writeFile(join(repo, "data.bin"), Buffer.from([0, 200]));
  await writeFile(join(repo, "large.txt"), "abc\n".repeat(100000));
  let s = await reviewFiles(repo);
  assert.equal(s.kind, "git");
  assert.equal(s.truncated, false);
  assert.equal(s.files.find((x) => x.path === "base.txt").status, "MM");
  assert.equal(s.files.find((x) => x.path === "base.txt").staged, true);
  assert.match((await reviewPatch(repo, "base.txt")).patch, /^\+final$/m);
  assert.match((await reviewPatch(repo, "-[file].txt")).patch, /^\+fresh$/m);
  assert.equal((await reviewPatch(repo, "data.bin")).binary, true);
  assert.equal((await reviewPatch(repo, "large.txt")).truncated, true);
  await assert.rejects(reviewPatch(repo, "../outside"));
  await assert.rejects(reviewPatch(repo, ".git/config"));
  await assert.rejects(reviewPatch(repo, "gone"));
  await mkdir(join(repo, "sub"));
  assert.equal((await reviewFiles(join(repo, "sub"))).kind, "not-repo");
  assert.equal((await reviewFiles(scratch)).kind, "not-repo");
  if (process.platform !== "win32") {
    await symlink(join(scratch, "external"), join(repo, "link"));
    assert.match((await reviewPatch(repo, "link")).patch, /not followed/);
  }
});
test("existing independent worktree can be reviewed without changing the original; unsafe editor targets fail before launch", async (t) => {
  const { repo, scratch } = await fixture(t);
  const wt = join(scratch, "second");
  git(repo, ["worktree", "add", "--detach", wt, "HEAD"]);
  await writeFile(join(repo, "base.txt"), "original dirty\n");
  await writeFile(join(wt, "base.txt"), "isolated dirty\n");
  assert.match((await reviewPatch(wt, "base.txt")).patch, /isolated dirty/);
  assert.match((await reviewPatch(repo, "base.txt")).patch, /original dirty/);
  await writeFile(join(wt, "blob.bin"), Buffer.from([0, 1, 2]));
  await assert.rejects(openReviewFile(wt, "blob.bin"), /Binary/);
  await assert.rejects(openReviewFile(wt, "../base.txt"), /Invalid/);
});
test("reads do not execute repository's external diff or clean filter", async (t) => {
  if (process.platform === "win32") {
    t.skip("POSIX marker fixture");
    return;
  }
  const { repo } = await fixture(t);
  await writeFile(
    join(repo, ".gitattributes"),
    "base.txt filter=custom diff=custom\n",
  );
  const cmd = "printf ran > ran.txt; cat";
  git(repo, ["config", "filter.custom.clean", cmd]);
  git(repo, ["config", "diff.custom.command", cmd]);
  await writeFile(join(repo, "base.txt"), "working\n");
  await reviewFiles(repo);
  assert.match((await reviewPatch(repo, "base.txt")).patch, /\+working/);
  await assert.rejects(lstat(join(repo, "ran.txt")));
});

test("before the first commit review compares the working file, not just staged bytes", async (t) => {
  const { scratch } = await fixture(t);
  const root = join(scratch, "unborn");
  await mkdir(root);
  git(root, ["init", "-q"]);
  await writeFile(join(root, "file.txt"), "index\n");
  git(root, ["add", "file.txt"]);
  await writeFile(join(root, "file.txt"), "current\n");
  let entry = await reviewPatch(root, "file.txt");
  assert.match(entry.patch, /^\+current$/m);
  assert.doesNotMatch(entry.patch, /^\+index$/m);
  await rm(join(root, "file.txt"));
  entry = await reviewPatch(root, "file.txt");
  assert.match(entry.patch, /no net/);
});

test("editor fallback is an explicit text program, never an OS document association", () => {
  const f = "/tmp/fixture/test.command";
  const mac = editorCommands("darwin", f, {});
  assert.deepEqual(
    mac.map((x) => x.args),
    [
      ["-a", "Visual Studio Code", f],
      ["-a", "TextEdit", f],
    ],
  );
  const win = editorCommands("win32", String.raw`C:\repo\test.cmd`, {
    SystemRoot: String.raw`C:\Windows`,
  });
  assert.equal(win[0].exe, String.raw`C:\Windows\System32\notepad.exe`);
  assert.deepEqual(win[0].args, [String.raw`C:\repo\test.cmd`]);
});
