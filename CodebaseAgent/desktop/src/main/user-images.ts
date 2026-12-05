import { spawn } from "node:child_process";
import { Buffer } from "node:buffer";
import { randomUUID } from "node:crypto";
import { constants } from "node:fs";
import { open } from "node:fs/promises";
import type {
  DraftImage,
  ImageAttachmentPreview,
  ImageDraftScope,
} from "../shared.ts";
import { code } from "./transport.ts";
import {
  isImageRef,
  MAX_IMAGE_BYTES,
  MAX_IMAGES_PER_INPUT,
  validImageRefId,
} from "./image-attachment-facts.ts";

export const MAX_SOURCE_BYTES = 16 * 1024 * 1024;
const MAX_PREVIEW_BYTES = Math.ceil(MAX_IMAGE_BYTES / 3) * 4 + 1024;
const MAX_STAGED_COUNT = 24;
const MAX_STAGED_BYTES = MAX_IMAGE_BYTES * 16;

function object(raw: unknown): raw is Record<string, unknown> {
  return typeof raw === "object" && raw !== null && !Array.isArray(raw);
}

export function imageRefId(raw: unknown) {
  if (!validImageRefId(raw)) throw Error("invalid_image_reference");
  return raw;
}

export function imagePreview(raw: unknown): ImageAttachmentPreview {
  if (!object(raw)) throw Error("invalid_image_reply");
  if (object(raw.error)) throw Error(code(raw.error.code, "image_read_failed"));
  if (!isImageRef(raw.ref) || typeof raw.preview !== "string")
    throw Error("invalid_image_reply");
  const { mime, byte_len } = raw.ref;
  const prefix = `data:${mime};base64,`;
  if (
    !raw.preview.startsWith(prefix) ||
    raw.preview.length !== prefix.length + Math.ceil(byte_len / 3) * 4 ||
    !/^[A-Za-z0-9+/]+=*$/.test(raw.preview.slice(prefix.length))
  )
    throw Error("invalid_image_reply");
  return { ref: raw.ref, preview: raw.preview };
}

/** History can reveal many tiny thumbnails at once. Cap pending work and
 * serialize native reads, independently of user-triggered full preview. */
export class HistoryThumbnails {
  private tail = Promise.resolve();
  private pending = 0;

  async read(task: () => Promise<ImageAttachmentPreview>) {
    if (this.pending >= 24) throw Error("image_preview_queue_full");
    this.pending++;
    const work = this.tail.then(task);
    this.tail = work.then(
      () => {},
      () => {},
    );
    try {
      return await work;
    } finally {
      this.pending--;
    }
  }
}

export function smallHistoryThumbnail(raw: unknown, sourceId: string) {
  if (!object(raw) || raw.sourceId !== sourceId)
    throw Error("invalid_image_reply");
  const image = imagePreview(raw);
  if (
    image.ref.width > 160 ||
    image.ref.height > 160 ||
    image.ref.byte_len > 64 * 1024
  )
    throw Error("invalid_image_reply");
  return image;
}

/** Explicit native file picker only; never accepts a path from the renderer. */
export async function readPickedImage(path: string): Promise<Buffer> {
  // Check the opened descriptor as well as avoiding a blocking special file.
  const fd = await open(
    path,
    constants.O_RDONLY |
      (process.platform === "win32" ? 0 : constants.O_NONBLOCK),
  );
  try {
    const info = await fd.stat();
    if (!info.isFile()) throw Error("image_read_failed");
    if (info.size > MAX_SOURCE_BYTES) throw Error("image_source_too_large");
    // Read no more than the picked length plus one byte, even if the file grows.
    const data = Buffer.alloc(info.size + 1);
    let total = 0;
    while (total < data.length) {
      const { bytesRead } = await fd.read(
        data,
        total,
        data.length - total,
        total,
      );
      if (!bytesRead) break;
      total += bytesRead;
    }
    if (total !== info.size) throw Error("image_source_changed");
    return data.subarray(0, total);
  } finally {
    await fd.close();
  }
}

type Staged = DraftImage & {
  document: number;
  scope: ImageDraftScope;
  claimed?: string;
};

/** Attachment bytes remain local, bounded, ephemeral and owned by the one
 * workbench document. A renderer sends keys, never a path or computed URL. */
export class UserImageDrafts {
  private files = new Map<string, Staged>();
  private active: { document: number; controller: AbortController } | undefined;

  async prepare(
    file: string,
    document: number,
    raw: Buffer,
    signal?: AbortSignal,
  ) {
    if (this.active) throw Error("image_prepare_busy");
    if (!raw.length || raw.length > MAX_SOURCE_BYTES)
      throw Error("image_source_too_large");
    const state = { document, controller: new AbortController() };
    this.active = state;
    try {
      const both = signal
        ? AbortSignal.any([state.controller.signal, signal])
        : state.controller.signal;
      return await prepareProcess(file, raw, both);
    } finally {
      if (this.active === state) this.active = undefined;
    }
  }

  stage(
    document: number,
    scope: ImageDraftScope,
    image: ImageAttachmentPreview,
  ): DraftImage {
    const current = [...this.files.values()].filter(
      (row) =>
        row.document === document &&
        row.scope.projectId === scope.projectId &&
        row.scope.threadId === scope.threadId &&
        row.scope.editId === scope.editId,
    );
    if (current.length >= MAX_IMAGES_PER_INPUT)
      throw Error("image_count_limit");
    const total = [...this.files.values()].reduce(
      (bytes, item) => bytes + item.ref.byte_len,
      image.ref.byte_len,
    );
    if (total > MAX_STAGED_BYTES || this.files.size >= MAX_STAGED_COUNT)
      throw Error("image_drafts_full");
    const staged = { ...image, key: randomUUID() };
    this.files.set(staged.key, { ...staged, document, scope });
    return staged;
  }

  release(document: number, keys: unknown) {
    for (const key of imageKeys(keys, MAX_STAGED_COUNT)) {
      if (this.files.get(key)?.document === document) this.files.delete(key);
    }
  }

  payload(
    document: number,
    projectId: string | undefined,
    threadId: string | undefined,
    peer: string,
    unstarted: boolean,
    rawKeys: unknown,
    editId?: string,
  ): string[] {
    const keys = imageKeys(rawKeys, MAX_IMAGES_PER_INPUT);
    const rows = keys.map((key) => {
      const row = this.files.get(key);
      if (
        !row ||
        row.document !== document ||
        row.scope.projectId !== projectId ||
        row.scope.editId !== editId
      )
        throw Error("image_draft_unavailable");
      if (
        row.scope.threadId
          ? row.scope.threadId !== threadId
          : row.claimed !== peer && (row.claimed !== undefined || !unstarted)
      )
        throw Error("image_draft_unavailable");
      return row;
    });
    for (const row of rows) {
      if (!row.scope.threadId) row.claimed = peer;
    }
    return rows.map((row) => row.preview);
  }

  bindThread(peer: string, threadId: string) {
    for (const row of this.files.values()) {
      if (!row.scope.threadId && row.claimed === peer)
        row.scope = { ...row.scope, threadId };
    }
  }

  clear(document: number) {
    if (this.active?.document === document) this.active.controller.abort();
    for (const [key, row] of this.files) {
      if (row.document === document) this.files.delete(key);
    }
  }

  removeProject(projectId: string) {
    for (const [key, row] of this.files) {
      if (row.scope.projectId === projectId) this.files.delete(key);
    }
  }
}

function imageKeys(raw: unknown, max: number): string[] {
  if (raw === undefined) return [];
  if (
    !Array.isArray(raw) ||
    raw.length > max ||
    raw.some(
      (key) => typeof key !== "string" || !/^[a-f0-9-]{36}$/.test(key),
    ) ||
    new Set(raw).size !== raw.length
  )
    throw Error("invalid_image_drafts");
  return raw;
}

function prepareProcess(file: string, bytes: Buffer, signal: AbortSignal) {
  signal.throwIfAborted();
  return new Promise<ImageAttachmentPreview>((resolve, reject) => {
    const proc = spawn(file, ["desktop-data", "--prepare-image"], {
      stdio: "pipe",
      windowsHide: true,
      shell: false,
    });
    const parts: Buffer[] = [];
    let count = 0;
    let failure: string | undefined;
    const end = (why: string) => {
      failure ??= why;
      proc.stdin.destroy();
      proc.kill("SIGKILL");
    };
    const abort = () => end("image_prepare_cancelled");
    const timeout = setTimeout(() => end("image_prepare_timed_out"), 15_000);
    timeout.unref();
    signal.addEventListener("abort", abort, { once: true });
    proc.stdout.on("data", (chunk: Buffer) => {
      count += chunk.length;
      if (count > MAX_PREVIEW_BYTES) end("invalid_image_reply");
      else parts.push(chunk);
    });
    proc.stderr.resume();
    proc.stdin.on("error", () => end("image_prepare_failed"));
    proc.on("error", () => end("image_prepare_unavailable"));
    proc.on("close", (status) => {
      clearTimeout(timeout);
      signal.removeEventListener("abort", abort);
      try {
        if (failure || status !== 0)
          throw Error(failure ?? "image_prepare_failed");
        resolve(
          imagePreview(JSON.parse(Buffer.concat(parts).toString("utf8"))),
        );
      } catch (error) {
        reject(
          error instanceof SyntaxError ? Error("invalid_image_reply") : error,
        );
      }
    });
    proc.stdin.end(bytes);
  });
}
