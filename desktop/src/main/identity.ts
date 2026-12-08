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
  if (/^\\\\\?\\UNC\\/i.test(s)) s = "\\\\" + s.slice(8);
  else if (/^\\\\\?\\[a-z]:\\/i.test(s)) s = s.slice(4);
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
