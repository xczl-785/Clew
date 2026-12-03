function loopback(raw: string, schemes: string[]) {
  const url = URL.parse(raw);
  if (
    !url ||
    !schemes.includes(url.protocol) ||
    url.username ||
    url.password ||
    (url.hostname !== "localhost" &&
      url.hostname !== "[::1]" &&
      !/^127(?:\.\d{1,3}){3}$/.test(url.hostname))
  )
    return null;
  return url;
}

export function previewAddress(raw: unknown) {
  if (typeof raw !== "string" || raw.length > 8_192) return null;
  const address = raw.trim();
  if (!/^https?:\/\//i.test(address) || /[\\\u0000-\u001f\u007f]/.test(address))
    return null;
  return loopback(address, ["http:", "https:"]);
}

export function allowedPreviewRequest(raw: string) {
  // Network checks apply to requests from all frames/workers in the partition,
  // including hot-reload sockets. Only explicit web navigation accepts HTTP(S).
  return loopback(raw, ["http:", "https:", "ws:", "wss:"]) !== null;
}
