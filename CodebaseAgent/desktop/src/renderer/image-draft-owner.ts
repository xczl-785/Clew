import { useState } from "react";
import type {
  DesktopAPI,
  ImageDraftScope,
  ImageAttachmentRef,
} from "../shared";
import {
  ImageDrafts,
  MAX_DRAFT_IMAGES,
  MAX_IMAGE_SOURCE_BYTES,
} from "./image-drafts";

type ImagePort = Pick<
  DesktopAPI,
  "pickImages" | "prepareImage" | "reattachImage" | "releaseImages"
>;
export type ImageDraftSource = "picker" | File[] | { ref: string };

export function createImageDraftOwner(
  api: ImagePort,
  changed: () => void,
  imageError: (error: unknown) => string,
) {
  const drafts = new ImageDrafts(changed);
  let preparationTail = Promise.resolve();
  const release = (keys: string[]) => {
    if (keys.length) void api.releaseImages(keys).catch(() => {});
  };
  return {
    rows: (view: string) => drafts.rows(view),
    move: (from: string, to: string) => drafts.move(from, to),
    merge: (from: string[], to: string) => drafts.merge(from, to),
    ready: (scope: string, refs: ImageAttachmentRef[]) =>
      drafts.ready(scope, refs),
    restore: (from: string, to: string, refs: ImageAttachmentRef[]) =>
      drafts.restore(
        from,
        to,
        refs,
        imageError(Error("image_draft_unavailable")),
      ),
    reserve: (view: string, connection: string, input: string) =>
      drafts.reserve(view, connection, input),
    record: (connection: string, input: string) =>
      release(drafts.record(connection, input)),
    failed: (connection: string, input?: string) =>
      drafts.failed(connection, input),
    remove: (view: string, id: string) => release(drafts.remove(view, id)),
    discard: (view: string) => release(drafts.discard(view)),
    async prepare(
      view: string,
      scope: ImageDraftScope,
      source: ImageDraftSource,
      reportError: (message: string) => void,
      limit?: number,
    ) {
      if (
        Array.isArray(source) &&
        source.length + drafts.rows(view).length > (limit ?? MAX_DRAFT_IMAGES)
      ) {
        reportError(imageError(Error("image_count")));
        return;
      }
      const jobs = Array.isArray(source)
        ? source.map((file) => ({
            name: file.name,
            run: async () => {
              if (
                !/^(image\/(png|jpeg))$/i.test(file.type) &&
                !/\.(png|jpe?g)$/i.test(file.name)
              )
                throw Error("image_format_unsupported");
              if (file.size > MAX_IMAGE_SOURCE_BYTES)
                throw Error("image_source_too_large");
              return [await api.prepareImage(scope, await file.arrayBuffer())];
            },
          }))
        : [
            {
              name: "",
              run: async () =>
                source === "picker"
                  ? await api.pickImages(scope)
                  : [await api.reattachImage(scope, source.ref)],
            },
          ];
      // Reserve all rows before awaiting. Each request and resulting release
      // remains bound to its original View, not whichever View is now selected.
      const reserved = jobs.flatMap((job) => {
        const id = drafts.begin(view, job.name);
        return id ? [{ ...job, id }] : [];
      });
      for (const job of reserved) {
        const run = preparationTail.then(async () => {
          if (!drafts.rows(view).some((row) => row.id === job.id)) return;
          try {
            const prepared = await job.run();
            if (
              limit !== undefined &&
              drafts.rows(view).length - 1 + prepared.length > limit
            ) {
              release(prepared.map((row) => row.key));
              throw Error("image_count");
            }
            release(drafts.complete(view, job.id, prepared));
          } catch (error) {
            drafts.failedPreparation(view, job.id, imageError(error));
          }
        });
        preparationTail = run.catch(() => {});
      }
      await preparationTail;
    },
  };
}

export function useImageDraftOwner(
  api: ImagePort,
  imageError: (error: unknown) => string,
) {
  const [, revision] = useState(0);
  // Mounted once for the workbench, not in the conversation that switches out.
  const [owner] = useState(() =>
    createImageDraftOwner(api, () => revision((n) => n + 1), imageError),
  );
  return owner;
}
