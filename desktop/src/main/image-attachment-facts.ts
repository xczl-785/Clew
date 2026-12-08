// Declarative bounds for Rust's normalized user-image reference. A live fact
// carries exactly this metadata; only a separate explicit preview carries bytes.
import type { ImageAttachmentRef } from "../shared.ts";

export const MAX_IMAGE_BYTES = 512 * 1024;
export const MAX_IMAGES_PER_INPUT = 4;

export function validImageRefId(raw: unknown): raw is string {
  return typeof raw === "string" && /^[a-f0-9]{64}$/.test(raw);
}

export function isImageRef(raw: unknown): raw is ImageAttachmentRef {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw))
    return false;
  const row = raw as Record<string, unknown>;
  if (Object.keys(row).length !== 5) return false;
  const bounded = (n: unknown, max: number) =>
    typeof n === "number" && Number.isInteger(n) && n > 0 && n <= max;
  return (
    validImageRefId(row.id) &&
    (row.mime === "image/png" || row.mime === "image/jpeg") &&
    bounded(row.width, 2048) &&
    bounded(row.height, 2048) &&
    bounded(row.byte_len, MAX_IMAGE_BYTES)
  );
}
