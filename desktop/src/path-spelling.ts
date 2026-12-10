// Normalize the ordinary drive/UNC spelling for display or identity comparison.
// Do not use the resulting path to open files or to replace an approval path.
export function windowsPathSpelling(path: string): string {
  if (/^\\\\\?\\UNC\\/i.test(path)) return "\\\\" + path.slice(8);
  if (/^\\\\\?\\[a-z]:\\/i.test(path)) return path.slice(4);
  return path;
}
