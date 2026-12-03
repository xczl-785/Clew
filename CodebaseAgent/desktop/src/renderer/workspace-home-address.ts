// A UI intent hint only. The native preview still decides whether this
// address and every subsequent request may actually load.
export function workspaceHomeAddress(raw: string) {
  const value = raw.trim();
  if (!value || value.length > 8192 || /[\\\u0000-\u001f\u007f]/.test(value))
    return undefined;
  if (/^https?:\/\//i.test(value)) {
    const url = URL.parse(value);
    return url && !url.username && !url.password ? url.href : undefined;
  }
  // Only recognize host-only inputs with a strong web cue; do not turn
  // filenames or other text into network destinations automatically.
  if (value.length > 253) return undefined;
  const labels = value.toLowerCase().split(".");
  const suffix = labels.at(-1) ?? "";
  if (
    labels.length < 2 ||
    !labels.every((part) =>
      /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(part),
    ) ||
    !/^(?:com|net|org|cn|edu|gov|io|dev|uk|jp|de)$/.test(suffix)
  )
    return undefined;
  return "https://" + labels.join(".") + "/";
}
