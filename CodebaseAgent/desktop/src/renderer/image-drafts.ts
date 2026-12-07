import type { DraftImage, ImageAttachmentRef } from "../shared";

export const MAX_DRAFT_IMAGES = 4;
export const MAX_IMAGE_SOURCE_BYTES = 16 * 1024 * 1024;
export type ImageDraftRow = {
  id: string;
  name: string;
  status: "preparing" | "ready" | "failed" | "sending";
  image?: DraftImage;
  error?: string;
  delivery?: { session: string; input: string };
};
const EMPTY: readonly ImageDraftRow[] = [];

/** In-memory draft ownership only. Never put previews, staging keys or bytes in ShellUI. */
export class ImageDrafts {
  private drafts = new Map<string, readonly ImageDraftRow[]>();
  private serial = 0;
  constructor(private changed = () => {}) {}
  rows(scope: string): readonly ImageDraftRow[] {
    return this.drafts.get(scope) ?? EMPTY;
  }
  private put(scope: string, rows: readonly ImageDraftRow[]) {
    if (rows.length) this.drafts.set(scope, rows);
    else this.drafts.delete(scope);
    this.changed();
  }
  begin(scope: string, name: string): string | undefined {
    if (this.rows(scope).length >= MAX_DRAFT_IMAGES) return;
    const id = `image-${++this.serial}`;
    this.put(scope, [...this.rows(scope), { id, name, status: "preparing" }]);
    return id;
  }
  complete(scope: string, id: string, images: DraftImage[]): string[] {
    const rows = this.rows(scope);
    const original = rows.find(
      (row) => row.id === id && row.status === "preparing",
    );
    if (!original) return images.map((image) => image.key);
    const known = new Set(
      rows.flatMap((row) => (row.image ? [row.image.ref.id] : [])),
    );
    const ready: ImageDraftRow[] = [],
      release: string[] = [];
    for (const image of images) {
      if (
        known.has(image.ref.id) ||
        rows.length - 1 + ready.length >= MAX_DRAFT_IMAGES
      ) {
        release.push(image.key);
        continue;
      }
      known.add(image.ref.id);
      ready.push({
        id: ready.length ? `image-${++this.serial}` : id,
        name: images.length === 1 ? original.name : "",
        status: "ready",
        image,
      });
    }
    this.put(
      scope,
      rows.flatMap((row) => (row.id === id ? ready : [row])),
    );
    return release;
  }
  failedPreparation(scope: string, id: string, error: string) {
    this.put(
      scope,
      this.rows(scope).map((row) =>
        row.id === id && row.status === "preparing"
          ? { ...row, status: "failed", error }
          : row,
      ),
    );
  }
  remove(scope: string, id: string): string[] {
    const row = this.rows(scope).find((row) => row.id === id);
    if (!row || row.status === "sending") return [];
    this.put(
      scope,
      this.rows(scope).filter((row) => row.id !== id),
    );
    return row.image ? [row.image.key] : [];
  }
  discard(scope: string): string[] {
    const keys = this.rows(scope).flatMap((row) =>
      row.image ? [row.image.key] : [],
    );
    this.put(scope, []);
    return keys;
  }
  move(from: string, to: string) {
    if (this.rows(to).length) throw Error("image_draft_in_use");
    const rows = this.rows(from);
    if (rows.some((row) => row.status !== "ready"))
      throw Error("images_not_ready");
    this.put(from, []);
    this.put(to, rows);
  }
  merge(from: string[], to: string) {
    const rows = from.flatMap((scope) => this.rows(scope));
    if (
      rows.length > MAX_DRAFT_IMAGES ||
      rows.some((row) => row.status !== "ready")
    )
      throw Error("images_not_ready");
    if (!from.includes(to) && this.rows(to).length)
      throw Error("image_draft_in_use");
    for (const scope of from) this.put(scope, []);
    this.put(to, rows);
  }
  restore(from: string, to: string, refs: ImageAttachmentRef[], error: string) {
    if (this.rows(to).length) throw Error("image_draft_in_use");
    const rows = this.rows(from);
    if (rows.length) this.move(from, to);
    else
      this.put(
        to,
        refs.map(() => ({
          id: `image-${++this.serial}`,
          name: "",
          status: "failed",
          error,
        })),
      );
  }
  ready(scope: string, refs: ImageAttachmentRef[]): boolean {
    const rows = this.rows(scope);
    return (
      rows.length === refs.length &&
      rows.every(
        (row, i) => row.status === "ready" && row.image?.ref.id === refs[i].id,
      )
    );
  }
  reserve(scope: string, session: string, input: string): string[] {
    const rows = this.rows(scope);
    if (rows.some((row) => row.status !== "ready"))
      throw Error("images_not_ready");
    if (!rows.length) return [];
    this.put(
      scope,
      rows.map((row) => ({
        ...row,
        status: "sending",
        delivery: { session, input },
      })),
    );
    return rows.map((row) => row.image!.key);
  }
  record(session: string, input: string): string[] {
    const release: string[] = [];
    for (const [scope, rows] of this.drafts) {
      const next = rows.filter((row) => {
        if (row.delivery?.session !== session || row.delivery.input !== input)
          return true;
        if (row.image) release.push(row.image.key);
        return false;
      });
      if (next.length !== rows.length) this.put(scope, next);
    }
    return release;
  }
  failed(session: string, input?: string) {
    for (const [scope, rows] of this.drafts) {
      if (
        !rows.some(
          (row) =>
            row.delivery?.session === session &&
            (!input || row.delivery.input === input),
        )
      )
        continue;
      this.put(
        scope,
        rows.map((row) =>
          row.delivery?.session === session &&
          (!input || row.delivery.input === input)
            ? { ...row, status: "ready", delivery: undefined }
            : row,
        ),
      );
    }
  }
}
