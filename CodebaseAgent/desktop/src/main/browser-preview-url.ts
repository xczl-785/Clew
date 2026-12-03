import { BlockList, isIP } from "node:net";

export type PreviewZone = "local" | "public";
type AddressFailure = "address" | "insecure" | "private";

// Keep unusual/nonroutable IP names out of this public-web surface. The URL
// parser has already normalized IPv4 spellings by the time these run.
const nonPublicV4 = new BlockList();
for (const [network, bits] of [
  ["0.0.0.0", 8],
  ["10.0.0.0", 8],
  ["100.64.0.0", 10],
  ["127.0.0.0", 8],
  ["169.254.0.0", 16],
  ["172.16.0.0", 12],
  ["192.0.0.0", 24],
  ["192.0.2.0", 24],
  ["192.88.99.0", 24],
  ["192.168.0.0", 16],
  ["198.18.0.0", 15],
  ["198.51.100.0", 24],
  ["203.0.113.0", 24],
  ["224.0.0.0", 3],
] as const)
  nonPublicV4.addSubnet(network, bits);
const globalV6 = new BlockList();
globalV6.addSubnet("2000::", 3, "ipv6");
const nonPublicV6 = new BlockList();
for (const [network, bits] of [
  ["2001::", 23],
  ["2001:db8::", 32],
  ["2002::", 16],
  ["3fff::", 20],
] as const)
  nonPublicV6.addSubnet(network, bits, "ipv6");

export function publicPreviewIP(address: string) {
  const family = isIP(address);
  return family === 4
    ? !nonPublicV4.check(address)
    : family === 6 &&
        globalV6.check(address, "ipv6") &&
        !nonPublicV6.check(address, "ipv6");
}

function classify(url: URL): PreviewZone | undefined {
  const host = url.hostname;
  if (
    host === "localhost" ||
    host === "[::1]" ||
    /^127(?:\.\d{1,3}){3}$/.test(host)
  )
    return "local";
  const ip = host.startsWith("[") ? host.slice(1, -1) : host;
  if (isIP(ip)) return publicPreviewIP(ip) ? "public" : undefined;
  // Fully qualified DNS names only; reject names known to be local before
  // asking Chromium to resolve all their address records.
  const absolute = host.replace(/\.$/, "");
  if (
    !absolute.includes(".") ||
    absolute.length > 253 ||
    /(?:^|\.)(?:local|localhost|internal|lan|home\.arpa)$/.test(absolute) ||
    !absolute
      .split(".")
      .every((label) => /^[a-z\d](?:[a-z\d-]{0,61}[a-z\d])?$/.test(label))
  )
    return undefined;
  return "public";
}

function webURL(raw: unknown, schemes: RegExp) {
  if (typeof raw !== "string" || raw.length > 8_192) return null;
  const text = raw.trim();
  if (!schemes.test(text) || /[\\\u0000-\u001f\u007f]/.test(text)) return null;
  const url = URL.parse(text);
  return url && !url.username && !url.password ? url : null;
}

export function previewAddress(
  raw: unknown,
): { url: URL; zone: PreviewZone } | { problem: AddressFailure } {
  const url = webURL(raw, /^https?:\/\//i);
  if (!url) return { problem: "address" };
  const zone = classify(url);
  if (zone === "local") return { url, zone };
  if (!zone) return { problem: "private" };
  return url.protocol === "https:" ? { url, zone } : { problem: "insecure" };
}

// Plain top-level reading, never a credential-bearing URL or a query API.
export function agentReadingAddress(raw: unknown) {
  const target = previewAddress(raw);
  if (
    "problem" in target ||
    target.url.search ||
    (target.url.hash && !/^#[a-z0-9_.:-]{1,120}$/i.test(target.url.hash))
  )
    return null;
  try {
    return /(?:^|[^\p{L}\p{N}])(?:account|admin|api|auth|billing|checkout|credential|delete|download|login|logout|oauth|password|payment|remove|session|settings|sign[-_]?in|sign[-_]?out|token|upload)(?:[^\p{L}\p{N}]|$)/iu.test(
      decodeURIComponent(target.url.pathname),
    )
      ? null
      : target;
  } catch {
    return null;
  }
}

export function ordinaryPublicLink(raw: unknown, origin: string) {
  const target = agentReadingAddress(raw);
  return target && target.zone === "public" && target.url.origin === origin
    ? target.url
    : null;
}

export function allowedPreviewRequest(raw: string, zone: PreviewZone) {
  const url = webURL(raw, /^(?:https?|wss?):\/\//i);
  return url &&
    classify(url) === zone &&
    (zone === "local" || url.protocol === "https:" || url.protocol === "wss:")
    ? url
    : null;
}
