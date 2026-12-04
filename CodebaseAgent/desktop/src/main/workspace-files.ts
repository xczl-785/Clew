import path from "node:path";
import { constants, type Stats } from "node:fs";
import { lstat, open, opendir, realpath } from "node:fs/promises";
import type {
  WorkspaceFileEntry,
  WorkspaceFileList,
  WorkspaceFilePreview,
} from "../shared.ts";
import { sameProject } from "./identity.ts";

const hidden = /^\.(?:git|svn|hg)$/i;
const searchSkip = /^(?:node_modules|\.venv|__pycache__)$/i;
const directoryLimit = 400;
const searchEntries = 6400;
const searchDirectories = 240;
const resultLimit = 24;
const maxText = 256 * 1024;
const maxImage = 5 * 1024 * 1024;
const textSuffix =
  /^(?:txt|md|markdown|mdx|rst|adoc|log|csv|tsv|json|jsonc|jsonl|ya?ml|toml|ini|cfg|conf|properties|env|xml|xsd|html?|css|scss|less|js|jsx|mjs|cjs|ts|tsx|mts|cts|vue|svelte|py|rb|go|rs|c|cpp|cc|h|hpp|cs|java|kt|swift|php|sh|bash|zsh|fish|ps1|bat|cmd|lua|sql|graphql|gql|gradle|dockerfile|gitignore|gitattributes|editorconfig|npmrc|lock|patch|diff|sln|csproj|cmake)$/i;
const textName =
  /^(?:readme|license|licence|copying|notice|makefile|dockerfile|containerfile|gemfile|rakefile|justfile)(?:\.[\w-]+)?$/i;
const imageSuffix = /^(?:png|jpe?g|gif|webp|bmp)$/i;
const error = (kind: "blocked" | "missing" | "unavailable") =>
  Error("workspace_files_" + kind);

function validSegment(part: string) {
  return (
    !!part &&
    part !== "." &&
    part !== ".." &&
    !hidden.test(part) &&
    !/[:\\\p{Cc}]/u.test(part) &&
    (process.platform !== "win32" ||
      !(
        /[. ]$/.test(part) ||
        /^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i.test(part)
      ))
  );
}
function segments(value: string, allowRoot: boolean) {
  if (value === "" && allowRoot) return [];
  const parts = value.split("/");
  if (value.length > 4096 || parts.length > 48 || !parts.every(validSegment))
    throw error("blocked");
  return parts;
}
async function checkedRoot(raw: string) {
  const resolved = await realpath(raw);
  if (!sameProject(resolved, raw) || !(await lstat(resolved)).isDirectory())
    throw error("blocked");
  return resolved;
}
async function checkedPath(root: string, relative: string, allowRoot = false) {
  const parts = segments(relative, allowRoot);
  let cursor = root;
  for (const [i, name] of parts.entries()) {
    cursor = path.join(cursor, name);
    const st = await lstat(cursor);
    if (st.isSymbolicLink() || (i < parts.length - 1 && !st.isDirectory()))
      throw error("blocked");
  }
  const resolved = await realpath(cursor);
  if (!sameProject(resolved, cursor)) throw error("blocked");
  const inner = path.relative(root, resolved);
  if (
    path.isAbsolute(inner) ||
    inner === ".." ||
    inner.startsWith(".." + path.sep)
  )
    throw error("blocked");
  return cursor;
}
async function sanitized<T>(fn: () => Promise<T>) {
  try {
    return await fn();
  } catch (e) {
    if (
      e instanceof Error &&
      /^workspace_files_(blocked|missing|unavailable)$/.test(e.message)
    )
      throw e;
    const code = (e as NodeJS.ErrnoException)?.code;
    throw error(
      code === "ENOENT" || code === "ENOTDIR" ? "missing" : "unavailable",
    );
  }
}
function qualified(parent: string, name: string) {
  return parent ? parent + "/" + name : name;
}
function compare(a: WorkspaceFileEntry, b: WorkspaceFileEntry) {
  return (
    (a.kind === b.kind ? 0 : a.kind === "directory" ? -1 : 1) ||
    a.path.localeCompare(b.path, undefined, { numeric: true })
  );
}
function fold(value: string) {
  return value.normalize("NFC").toLowerCase();
}

export function listWorkspaceFiles(
  raw: string,
  relative: string,
): Promise<WorkspaceFileList> {
  return sanitized(async () => {
    const root = await checkedRoot(raw);
    const dir = await opendir(await checkedPath(root, relative, true));
    const items: WorkspaceFileEntry[] = [];
    let count = 0;
    try {
      await checkedPath(root, relative, true);
      for await (const info of dir) {
        if (++count > directoryLimit) break;
        const name = qualified(relative, info.name);
        if (name.length > 4096 || !validSegment(info.name)) continue;
        if (info.isDirectory()) items.push({ path: name, kind: "directory" });
        else if (info.isFile()) items.push({ path: name, kind: "file" });
      }
    } finally {
      await dir.close().catch(() => {});
    }
    return { items: items.sort(compare), limited: count > directoryLimit };
  });
}

export function searchWorkspaceFiles(
  raw: string,
  input: string,
  signal?: AbortSignal,
): Promise<WorkspaceFileList> {
  return sanitized(async () => {
    const query = fold(input.trim().replaceAll("\\", "/"));
    if (!query || query.length > 256 || /\p{Cc}/u.test(query))
      return { items: [], limited: false };
    const root = await checkedRoot(raw);
    const dirs = [""];
    const matches: { item: WorkspaceFileEntry; rank: number }[] = [];
    let scanned = 0;
    let limited = false;
    for (
      let i = 0;
      i < dirs.length && scanned < searchEntries && !signal?.aborted;
      i++
    ) {
      try {
        const relative = dirs[i];
        const dir = await opendir(await checkedPath(root, relative, true));
        try {
          await checkedPath(root, relative, true);
          for await (const info of dir) {
            if (signal?.aborted) break;
            if (++scanned > searchEntries) {
              limited = true;
              break;
            }
            if (!validSegment(info.name)) continue;
            const child = qualified(relative, info.name);
            if (child.length > 4096) continue;
            if (info.isDirectory()) {
              if (
                searchSkip.test(info.name) ||
                dirs.length >= searchDirectories ||
                child.split("/").length >= 48
              )
                limited = true;
              else dirs.push(child);
              continue;
            }
            if (!info.isFile()) continue;
            const name = fold(info.name),
              full = fold(child);
            const rank =
              full === query
                ? 0
                : name === query
                  ? 1
                  : name.startsWith(query)
                    ? 2
                    : name.includes(query)
                      ? 3
                      : full.includes(query)
                        ? 4
                        : -1;
            if (rank >= 0)
              matches.push({ item: { path: child, kind: "file" }, rank });
          }
        } finally {
          await dir.close().catch(() => {});
        }
      } catch (e) {
        if (i === 0) throw e;
        limited = true;
      }
    }
    matches.sort((a, b) => a.rank - b.rank || compare(a.item, b.item));
    return {
      items: matches.slice(0, resultLimit).map((m) => m.item),
      limited:
        limited || scanned >= searchEntries || matches.length > resultLimit,
    };
  });
}
function media(data: Buffer, ext: string) {
  if (
    ext === "png" &&
    data.subarray(0, 8).equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]))
  )
    return "image/png";
  if (
    /^jpe?g$/.test(ext) &&
    data.length >= 4 &&
    data[0] === 255 &&
    data[1] === 216 &&
    data[2] === 255
  )
    return "image/jpeg";
  if (ext === "gif" && /^GIF8[79]a$/.test(data.toString("ascii", 0, 6)))
    return "image/gif";
  if (
    ext === "bmp" &&
    data.length >= 14 &&
    data.toString("ascii", 0, 2) === "BM"
  )
    return "image/bmp";
  if (
    ext === "webp" &&
    data.toString("ascii", 0, 4) === "RIFF" &&
    data.toString("ascii", 8, 12) === "WEBP"
  )
    return "image/webp";
}
async function checkedFile(raw: string, relative: string) {
  const root = await checkedRoot(raw);
  const target = await checkedPath(root, relative);
  const metadata = await lstat(target);
  if (!metadata.isFile() || metadata.nlink > 1) throw error("blocked");
  return { root, target, metadata };
}

// Validate the same pathname boundary before accepting a tab request. The
// actual preview later opens and rechecks its descriptor exactly once.
export async function canPreviewWorkspaceFile(raw: string, relative: string) {
  await sanitized(() => checkedFile(raw, relative));
  return true;
}

function sameRevision(left: Stats, right: Stats) {
  return (
    right.isFile() &&
    right.nlink === 1 &&
    left.dev === right.dev &&
    left.ino === right.ino &&
    left.size === right.size &&
    left.mtimeMs === right.mtimeMs &&
    left.ctimeMs === right.ctimeMs
  );
}

async function readPreview(
  target: string,
  metadata: Stats,
  verify: () => Promise<Stats>,
  snapshot = false,
): Promise<WorkspaceFilePreview> {
  const name = path.basename(target);
  const ext = (
    name.startsWith(".") && !name.slice(1).includes(".")
      ? name
      : path.extname(name)
  )
    .slice(1)
    .toLowerCase();
  const image = imageSuffix.test(ext);
  if (!(image || textSuffix.test(ext) || textName.test(name)))
    return { kind: "unsupported", size: metadata.size };
  const limit = image ? maxImage : maxText;
  if (metadata.size > limit) return { kind: "large", size: metadata.size };
  const fd = await open(
    target,
    constants.O_RDONLY |
      (constants.O_NOFOLLOW ?? 0) |
      (constants.O_NONBLOCK ?? 0),
  );
  try {
    // Confirm that the opened descriptor still identifies the checked pathname.
    const actual = await fd.stat();
    const current = await verify();
    if (
      !actual.isFile() ||
      !current.isFile() ||
      actual.nlink > 1 ||
      current.nlink > 1 ||
      metadata.ino !== actual.ino ||
      metadata.dev !== actual.dev ||
      current.ino !== actual.ino ||
      current.dev !== actual.dev ||
      (snapshot &&
        (actual.ino <= 0 ||
          !Number.isSafeInteger(actual.ino) ||
          !sameRevision(metadata, actual) ||
          !sameRevision(current, actual)))
    )
      throw error("blocked");
    if (actual.size > limit) return { kind: "large", size: actual.size };
    const buffer = Buffer.alloc(Math.min(actual.size + 1, limit + 1));
    const { bytesRead } = await fd.read(buffer, 0, buffer.length, 0);
    if (snapshot) {
      const latest = await verify();
      if (
        bytesRead !== actual.size ||
        !sameRevision(actual, await fd.stat()) ||
        !sameRevision(actual, latest)
      )
        throw error("blocked");
    }
    if (bytesRead > actual.size) return { kind: "large", size: bytesRead };
    const data = buffer.subarray(0, bytesRead);
    if (image) {
      const mime = media(data, ext);
      return mime
        ? {
            kind: "image",
            size: bytesRead,
            data: "data:" + mime + ";base64," + data.toString("base64"),
          }
        : { kind: "unsupported", size: bytesRead };
    }
    try {
      const text = new TextDecoder("utf-8", { fatal: true }).decode(data);
      if (/[\u0000-\u0008\u000e-\u001f]/.test(text))
        return { kind: "unsupported", size: bytesRead };
      return {
        kind:
          !snapshot && /^(?:md|markdown|mdx)$/.test(ext) ? "markdown" : "text",
        size: bytesRead,
        text,
      };
    } catch {
      return { kind: "unsupported", size: bytesRead };
    }
  } finally {
    await fd.close();
  }
}

export function previewWorkspaceFile(
  raw: string,
  relative: string,
): Promise<WorkspaceFilePreview> {
  return sanitized(async () => {
    const { root, target, metadata } = await checkedFile(raw, relative);
    return readPreview(target, metadata, async () =>
      lstat(await checkedPath(root, relative)),
    );
  });
}

export const externalPreviewExtensions = [
  "txt",
  "log",
  "md",
  "markdown",
  "rst",
  "adoc",
  "csv",
  "tsv",
  "json",
  "jsonl",
  "html",
  "htm",
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
];

// Only the native picker supplies this path. There is no renderer or model
// path-to-external-preview API; the caller receives bounded snapshot data.
export function previewPickedExternalFile(projectRoot: string, picked: string) {
  return sanitized(async () => {
    const { root, ext, base } = path.parse(picked);
    if (
      !path.isAbsolute(picked) ||
      (process.platform === "win32" && !/^[a-z]:\\$/i.test(root))
    )
      throw error("blocked");
    const relative = picked.slice(root.length).split(path.sep).join("/");
    const project = await checkedRoot(projectRoot);
    const fromProject = path.relative(project, picked);
    if (
      !path.isAbsolute(fromProject) &&
      fromProject !== ".." &&
      !fromProject.startsWith(".." + path.sep)
    )
      throw error("blocked");
    const { target, metadata } = await checkedFile(root, relative);
    const name = base.replace(/\p{Cf}/gu, "�");
    if (!externalPreviewExtensions.includes(ext.slice(1).toLowerCase()))
      return {
        name,
        preview: { kind: "unsupported", size: metadata.size } as const,
      };
    const preview = await readPreview(
      target,
      metadata,
      async () => lstat(await checkedPath(root, relative)),
      true,
    );
    return { name, preview };
  });
}

export function workspaceRevealPath(raw: string, relative: string) {
  return sanitized(async () => {
    const target = await checkedPath(await checkedRoot(raw), relative);
    if (!(await lstat(target)).isFile()) throw error("blocked");
    return target;
  });
}
