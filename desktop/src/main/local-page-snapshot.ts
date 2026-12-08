import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { FRAME_LIMIT } from "./transport-limits.ts";

type AssetMime = "text/css" | "image/png" | "image/jpeg" | "image/svg+xml";

export type LocalPageSnapshot = {
  name: string;
  html: string;
  assets: ReadonlyMap<string, { mime: AssetMime; bytes: Buffer }>;
  omissions: { unavailable: number; unsupported: number; too_large: number };
  revision: string;
};

type ObjectValue = Record<string, unknown>;

function object(value: unknown): value is ObjectValue {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function keyOf(value: unknown): string | null {
  // The Rust reader, not this key, owned the real filesystem checks. This
  // relative, decoded name is only an exact lookup in the immutable bundle.
  if (
    typeof value !== "string" ||
    !value ||
    Buffer.byteLength(value) > 4096 ||
    value
      .split("/")
      .some(
        (part) =>
          !part ||
          part === "." ||
          part === ".." ||
          /[\u0000-\u001f\u007f\\:]/.test(part),
      )
  )
    return null;
  return value;
}

function assetMime(value: unknown): AssetMime | null {
  if (
    value === "text/css" ||
    value === "image/png" ||
    value === "image/jpeg" ||
    value === "image/svg+xml"
  )
    return value;
  return null;
}

/**
 * Verify a Rust private-display payload before giving it to the native page
 * surface. Bytes never become a renderer IPC object or a generic file reader.
 */
export function checkedLocalPageSnapshot(
  raw: unknown,
): LocalPageSnapshot | null {
  if (
    !object(raw) ||
    typeof raw.name !== "string" ||
    !raw.name ||
    raw.name.includes("/") ||
    keyOf(raw.name) === null ||
    typeof raw.html !== "string" ||
    !raw.html ||
    raw.html.includes("\0") ||
    !Array.isArray(raw.assets) ||
    !object(raw.omissions)
  )
    return null;
  const { name, html } = raw;
  const { unavailable, unsupported, too_large } = raw.omissions;
  if (!count(unavailable) || !count(unsupported) || !count(too_large))
    return null;

  // Actual framing also checks the full envelope before this parser runs.
  // Do not recopy an oversized payload or invent a separate source-file limit.
  let bytesUsed = Buffer.byteLength(html) + Buffer.byteLength(name);
  if (bytesUsed >= FRAME_LIMIT) return null;
  const assets = new Map<string, { mime: AssetMime; bytes: Buffer }>();
  const revision = createHash("sha256");
  const mark = (text: string) => {
    revision.update(String(Buffer.byteLength(text)));
    revision.update(":");
    revision.update(text);
  };
  mark(name);
  mark(html);
  for (const asset of raw.assets) {
    if (!object(asset) || typeof asset.data !== "string") return null;
    const key = keyOf(asset.path);
    const mime = assetMime(asset.mime);
    if (
      !key ||
      key === name ||
      !mime ||
      assets.has(key) ||
      (!asset.data && mime !== "text/css") ||
      asset.data.length % 4 !== 0 ||
      asset.data.length > FRAME_LIMIT - bytesUsed ||
      !/^[A-Za-z0-9+/]*={0,2}$/.test(asset.data)
    )
      return null;
    bytesUsed += Buffer.byteLength(key) + asset.data.length;
    if (bytesUsed >= FRAME_LIMIT) return null;
    assets.set(key, { mime, bytes: Buffer.from(asset.data, "base64") });
    mark(key);
    mark(mime);
    mark(asset.data);
  }
  const omissions = { unavailable, unsupported, too_large };
  mark(JSON.stringify(omissions));
  return { name, html, assets, omissions, revision: revision.digest("hex") };
}
