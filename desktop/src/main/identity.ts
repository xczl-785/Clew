import { windowsPathSpelling } from "../path-spelling.ts";
import path from "node:path";

/** Canonical key for comparing resolved directory identities, not a path to open.
 * Node and Rust can spell the same Windows path with or without its long-path prefix.
 * Reject device namespaces and keep case-sensitive directory components distinct.
 */
export function projectPathIdentity(
  raw: string,
  platform = process.platform,
): string | null {
  if (!raw || raw.includes("\0")) return null;
  if (platform !== "win32")
    return path.posix.isAbsolute(raw) ? path.posix.normalize(raw) : null;
  let s = raw.replaceAll("/", "\\");
  s = windowsPathSpelling(s);
  if (/^\\\\[?.]\\/.test(s) || !/^([a-z]:\\|\\\\[^\\]+\\[^\\]+)/i.test(s))
    return null;
  s = path.win32.normalize(s);
  // Drive letters and UNC server/share are case-insensitive; retain path components.
  s = s
    .replace(/^[a-z]:/i, (m) => m.toUpperCase())
    .replace(/^\\\\[^\\]+\\[^\\]+/, (m) => m.toLowerCase());
  return s.replace(/\\+$/, "");
}
export function sameProject(
  a: string,
  b: string,
  platform = process.platform,
): boolean {
  const x = projectPathIdentity(a, platform);
  return x !== null && x === projectPathIdentity(b, platform);
}

// Both values have already been resolved on disk. Compare identities rather
// than feeding raw Win32 namespace aliases to path.relative().
export function withinProject(
  root: string,
  directory: string,
  platform = process.platform,
): boolean {
  const from = projectPathIdentity(root, platform);
  const to = projectPathIdentity(directory, platform);
  if (from === null || to === null) return false;
  const sep = platform === "win32" ? path.win32.sep : path.posix.sep;
  return to === from || to.startsWith(from.endsWith(sep) ? from : from + sep);
}
