/** Desktop-only, explicit and bounded local Git reads. No renderer-supplied commands. */
import { spawn } from "node:child_process";
import { constants, promises as fs } from "node:fs";
import * as path from "node:path";

const DIFF_LIMIT = 192 * 1024;
const STATUS_LIMIT = 512 * 1024;
const MAX_FILES = 1200;
export type ChangedFile = {
  path: string;
  status: string;
  staged: boolean;
  unstaged: boolean;
};
export type Review = {
  kind: "git" | "not-repo";
  files: ChangedFile[];
  truncated: boolean;
};
type G = {
  code: number | null;
  bytes: Buffer;
  truncated: boolean;
  error: string;
};

function invoke(
  root: string,
  args: string[],
  cap: number,
  allowTruncate = false,
): Promise<G> {
  return new Promise((resolve, reject) => {
    const env = { ...process.env };
    for (const key of Object.keys(env)) if (/^GIT_/i.test(key)) delete env[key];
    env.GIT_TERMINAL_PROMPT = "0";
    env.GIT_LITERAL_PATHSPECS = "1";
    env.GIT_OPTIONAL_LOCKS = "0";
    env.GIT_ALLOW_PROTOCOL = "";
    env.LC_ALL = "C";
    const child = spawn(
      "git",
      [
        "--no-pager",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "submodule.recurse=false",
        "-c",
        "gc.auto=0",
        "-c",
        "maintenance.auto=false",
        ...args,
      ],
      {
        cwd: root,
        env,
        windowsHide: true,
        stdio: ["ignore", "pipe", "pipe"],
        shell: false,
      },
    );
    const out: Buffer[] = [],
      err: Buffer[] = [];
    let n = 0,
      m = 0,
      capped = false,
      timed = false;
    const timer = setTimeout(() => {
      timed = true;
      child.kill("SIGKILL");
    }, 30000);
    child.stdout.on("data", (b: Buffer) => {
      if (capped) return;
      const take = Math.min(b.length, cap - n);
      if (take > 0) {
        out.push(b.subarray(0, take));
        n += take;
      }
      if (take < b.length) {
        capped = true;
        child.kill("SIGKILL");
      }
    });
    child.stderr.on("data", (b: Buffer) => {
      if (m < 4096) {
        const part = b.subarray(0, 4096 - m);
        err.push(part);
        m += part.length;
      }
    });
    child.on("error", (e) => {
      clearTimeout(timer);
      reject(new Error("Git unavailable: " + e.message));
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      if (timed) {
        reject(new Error("Git timed out."));
        return;
      }
      if (capped && !allowTruncate) {
        reject(new Error("Git result exceeded work limit."));
        return;
      }
      resolve({
        code,
        bytes: Buffer.concat(out),
        truncated: capped,
        error: Buffer.concat(err).toString("utf8").trim(),
      });
    });
  });
}
function checked(result: G): G {
  if (result.code !== 0 && !result.truncated)
    throw new Error(result.error || "Git command failed.");
  return result;
}
function allowedFile(file: string) {
  return (
    typeof file === "string" &&
    file.length > 0 &&
    Buffer.byteLength(file) <= 8192 &&
    !file.includes("\0") &&
    !path.isAbsolute(file) &&
    !path.win32.isAbsolute(file) &&
    !file
      .split(/[\\/]/)
      .some(
        (p) =>
          p === ".." || p === "." || p.toLowerCase() === ".git" || p === "",
      )
  );
}
async function repoRoot(root: string) {
  const real = await fs.realpath(root);
  const top = await invoke(real, ["rev-parse", "--show-toplevel"], 32768);
  if (top.code !== 0) {
    if (/not a git repository|must be run in a work tree/.test(top.error))
      return null;
    throw new Error(top.error || "Unable to identify Git repository.");
  }
  if (
    path.relative(
      real,
      await fs.realpath(top.bytes.toString("utf8").replace(/\r?\n$/, "")),
    ) !== ""
  )
    return null;
  return real;
}

export async function isReviewWorktree(root: string) {
  return (await repoRoot(root)) !== null;
}

async function repo(root: string) {
  const real = await repoRoot(root);
  if (!real) return null;
  // Ignore arbitrary external filter drivers when reading the working tree.
  const filters = await invoke(
    real,
    [
      "config",
      "--null",
      "--name-only",
      "--get-regexp",
      "^filter\\..*\\.(process|clean|smudge|required)$",
    ],
    32768,
  );
  if (filters.code !== 0 && filters.code !== 1) checked(filters);
  const override: string[] = [];
  const names = new Set(
    filters.bytes
      .toString("utf8")
      .split("\0")
      .filter(Boolean)
      .map((k) => k.slice(7, k.lastIndexOf("."))),
  );
  for (const name of names) {
    if (!/^[A-Za-z0-9_.-]+$/.test(name))
      throw new Error("Unsupported external Git filter name.");
    for (const key of ["process", "clean", "smudge", "required"])
      override.push(
        "-c",
        `filter.${name}.${key}=${key === "required" ? "false" : ""}`,
      );
  }
  return { root: real, override };
}
export async function reviewFiles(root: string): Promise<Review> {
  const r = await repo(root);
  if (!r) return { kind: "not-repo", files: [], truncated: false };
  const res = checked(
    await invoke(
      r.root,
      [
        ...r.override,
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignore-submodules=all",
      ],
      STATUS_LIMIT,
      true,
    ),
  );
  const records = res.bytes.toString("utf8").split("\0");
  records.pop();
  const files: ChangedFile[] = [];
  for (const row of records) {
    const file = row.slice(3),
      status = row.slice(0, 2);
    if (!allowedFile(file)) continue;
    files.push({
      path: file,
      status,
      staged: status[0] !== " " && status[0] !== "?",
      unstaged: status[1] !== " ",
    });
    if (files.length >= MAX_FILES) break;
  }
  return {
    kind: "git",
    files,
    truncated: res.truncated || records.length > MAX_FILES,
  };
}
export async function reviewPatch(
  root: string,
  file: string,
): Promise<{
  path: string;
  patch: string;
  truncated: boolean;
  binary: boolean;
}> {
  if (!allowedFile(file)) throw new Error("Invalid working-tree path.");
  const r = await repo(root);
  if (!r) throw new Error("Select a Git project root.");
  const one = checked(
    await invoke(
      r.root,
      [
        ...r.override,
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignore-submodules=all",
        "--",
        file,
      ],
      32768,
    ),
  );
  if (!one.bytes.length) throw new Error("This file no longer has a change.");
  // Directory arguments must not turn an IPC request into a bulk diff.
  const status = one.bytes.toString("utf8").split("\0").filter(Boolean);
  if (status.length !== 1 || status[0].slice(3) !== file)
    throw new Error("Select an individual changed file.");
  if (status[0].startsWith("??")) {
    const native = path.join(r.root, file);
    const physicalParent = await fs.realpath(path.dirname(native)),
      rel = path.relative(r.root, physicalParent);
    if (rel === ".." || rel.startsWith(".." + path.sep) || path.isAbsolute(rel))
      throw new Error("File is outside project.");
    const entry = await fs.lstat(native);
    if (entry.isSymbolicLink())
      return {
        path: file,
        patch: "(untracked symbolic link; target not followed)",
        truncated: false,
        binary: false,
      };
    if (!entry.isFile()) throw new Error("Not a regular file.");
    const handle = await fs.open(
      native,
      constants.O_RDONLY |
        (constants.O_NOFOLLOW ?? 0) |
        (constants.O_NONBLOCK ?? 0),
    );
    try {
      const st = await handle.stat();
      if (!st.isFile() || st.dev !== entry.dev || st.ino !== entry.ino)
        throw new Error("File changed; refresh review.");
      const buf = Buffer.alloc(DIFF_LIMIT + 1);
      const { bytesRead: n } = await handle.read(buf, 0, buf.length, 0);
      const b = buf.subarray(0, Math.min(n, DIFF_LIMIT));
      const truncated = n > DIFF_LIMIT || st.size > b.length;
      let content: string;
      try {
        if (b.includes(0)) throw new Error("binary");
        content = new TextDecoder("utf8", { fatal: true }).decode(b, {
          stream: truncated,
        });
      } catch {
        return { path: file, patch: "(binary file)", truncated, binary: true };
      }
      const lines = content.split("\n");
      if (lines.at(-1) === "") lines.pop();
      const prefix = "--- /dev/null\n+++ b/" + file + "\n";
      const hunk = lines.length
        ? "@@ -0,0 +1," +
          lines.length +
          " @@\n" +
          lines.map((l) => "+" + l).join("\n") +
          "\n"
        : "(empty file)\n";
      return { path: file, patch: prefix + hunk, truncated, binary: false };
    } finally {
      await handle.close();
    }
  }
  const head = await invoke(
    r.root,
    ["rev-parse", "--verify", "--quiet", "HEAD"],
    2048,
  );
  // Git knows its empty tree even before the first commit. Hash without -w: never write objects.
  // Unlike diff --cached, this comparison includes unstaged edits made after the first git add.
  const base =
    head.code === 0
      ? "HEAD"
      : checked(
          await invoke(r.root, ["hash-object", "-t", "tree", "--stdin"], 256),
        )
          .bytes.toString("ascii")
          .trim();
  if (base !== "HEAD" && !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(base))
    throw new Error("Could not identify the repository's empty tree.");
  const diff = checked(
    await invoke(
      r.root,
      [
        ...r.override,
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--ignore-submodules=all",
        base,
        "--",
        file,
      ],
      DIFF_LIMIT,
      true,
    ),
  );
  const patch = diff.bytes.toString("utf8");
  return {
    path: file,
    patch: patch || "(no net working-tree content change)",
    truncated: diff.truncated,
    binary: /^Binary files .* differ$/m.test(patch),
  };
}
/** Explicit editor, not an OS "open" on an untrusted document. No arbitrary executable or args from renderer. */
export async function openReviewFile(
  root: string,
  file: string,
): Promise<void> {
  const view = await reviewPatch(root, file);
  if (view.binary)
    throw new Error("Binary files are not opened in a text editor.");
  const r = await fs.realpath(root),
    native = path.join(r, file);
  const st = await fs.lstat(native);
  if (!st.isFile() || st.isSymbolicLink())
    throw new Error(
      "Only regular, existing text files can be opened in the editor.",
    );
  const resolved = await fs.realpath(native),
    rel = path.relative(r, resolved);
  if (
    rel === "" ||
    rel === ".." ||
    rel.startsWith(".." + path.sep) ||
    path.isAbsolute(rel)
  )
    throw new Error("File outside project.");
  const candidates = editorCommands(process.platform, resolved, process.env);
  for (const { exe, args } of candidates) {
    try {
      if (process.platform !== "darwin" && !(await fs.stat(exe)).isFile())
        continue;
      await new Promise<void>((resolve, reject) => {
        const child = spawn(exe, args, {
          shell: false,
          stdio: "ignore",
          windowsHide: true,
          detached: process.platform !== "darwin",
        });
        child.once("error", reject);
        if (process.platform === "darwin") {
          child.once("close", (code) =>
            code === 0 ? resolve() : reject(new Error("Editor unavailable.")),
          );
        } else {
          child.once("spawn", () => {
            child.unref();
            resolve();
          });
        }
      });
      return;
    } catch {
      /* A missing optional editor must not prevent use of the system text editor. */
    }
  }
  throw new Error("No supported text editor could open this file.");
}

/** A fixed text-editor allowlist; never launch the file itself via its OS association. */
export function editorCommands(
  platform: string,
  file: string,
  env: Record<string, string | undefined>,
): Array<{ exe: string; args: string[] }> {
  if (platform === "darwin")
    return ["Visual Studio Code", "TextEdit"].map((app) => ({
      exe: "/usr/bin/open",
      args: ["-a", app, file],
    }));
  if (platform === "win32") {
    const code = [
      env.LOCALAPPDATA &&
        path.win32.join(
          env.LOCALAPPDATA,
          "Programs",
          "Microsoft VS Code",
          "Code.exe",
        ),
      env.ProgramFiles &&
        path.win32.join(env.ProgramFiles, "Microsoft VS Code", "Code.exe"),
    ];
    const commands = code
      .filter((p): p is string => !!p && path.win32.isAbsolute(p))
      .map((exe) => ({ exe, args: ["--reuse-window", file] }));
    const sys = env.SystemRoot || env.SYSTEMROOT || "C:\\Windows";
    if (path.win32.isAbsolute(sys))
      commands.push({
        exe: path.win32.join(sys, "System32", "notepad.exe"),
        args: [file],
      });
    return commands;
  }
  return [{ exe: "/usr/bin/code", args: ["--reuse-window", file] }];
}
