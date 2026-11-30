import path from "node:path";

/** Compare resolved folder identities, not user-entered display paths.
 * Node and Rust may expose different spellings of the Windows Win32 long path prefix.
 * Fail closed on device namespaces and mismatching directory casing; both callers
 * canonicalize the actual project. Do not make two distinct POSIX dirs equivalent.
 */
export function sameProject(
  a: string,
  b: string,
  platform = process.platform,
): boolean {
  if (!a || !b || a.includes("\0") || b.includes("\0")) return false;
  if (platform !== "win32")
    return (
      path.posix.isAbsolute(a) &&
      path.posix.isAbsolute(b) &&
      path.posix.normalize(a) === path.posix.normalize(b)
    );
  function canonical(raw: string) {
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
  const x = canonical(a);
  return x !== null && x === canonical(b);
}
