import assert from "node:assert/strict";
import { test } from "node:test";
import { liveNotice } from "../src/main/live-notice.ts";
import {
  HistoryThumbnails,
  UserImageDrafts,
  imagePreview,
  smallHistoryThumbnail,
} from "../src/main/user-images.ts";

const ref = {
  id: "a".repeat(64),
  mime: "image/png",
  width: 32,
  height: 16,
  byte_len: 3,
};
const received = { ref, preview: "data:image/png;base64,YWJj" };

test("staged image may only follow its original draft into its first thread", () => {
  const drafts = new UserImageDrafts();
  const staged = drafts.stage(
    1,
    { projectId: "project" },
    imagePreview(received),
  );
  const send = (
    doc: number,
    project: string,
    thread: string | undefined,
    peer: string,
    first: boolean,
  ) => drafts.payload(doc, project, thread, peer, first, [staged.key]);
  assert.throws(
    () => send(2, "project", undefined, "peer", true),
    /image_draft_unavailable/,
  );
  assert.throws(
    () => send(1, "other", undefined, "peer", true),
    /image_draft_unavailable/,
  );
  assert.throws(
    () => send(1, "project", "already-another-thread", "peer", false),
    /image_draft_unavailable/,
  );
  assert.deepEqual(send(1, "project", undefined, "peer", true), [
    received.preview,
  ]);
  assert.throws(
    () => send(1, "project", undefined, "second-peer", true),
    /image_draft_unavailable/,
  );
  drafts.bindThread("peer", "true-thread");
  assert.throws(
    () => send(1, "project", "other-thread", "peer", false),
    /image_draft_unavailable/,
  );
  assert.deepEqual(send(1, "project", "true-thread", "reopened-peer", false), [
    received.preview,
  ]);
  drafts.release(1, [staged.key]);
  assert.throws(
    () => send(1, "project", "true-thread", "reopened-peer", false),
    /image_draft_unavailable/,
  );
});

test("prepared preview rejects external URLs, size disagreement and unknown metadata", () => {
  assert.throws(
    () => imagePreview({ ...received, preview: "https://example.com/x.png" }),
    /invalid_image_reply/,
  );
  assert.throws(
    () =>
      imagePreview({ ...received, ref: { ...ref, byte_len: 512 * 1024 + 1 } }),
    /invalid_image_reply/,
  );
  assert.throws(
    () => imagePreview({ ...received, ref: { ...ref, id: "../another" } }),
    /invalid_image_reply/,
  );
  assert.throws(
    () =>
      imagePreview({ ...received, preview: "data:image/png;base64,YWJj^^^^" }),
    /invalid_image_reply/,
  );
});

test("live user receipt accepts a compact ref, never attachment bytes or out-of-bound lists", () => {
  const body = {
    type: "input_recorded",
    thread: "fixture-thread",
    session: "fixture-session",
    turn: 1,
    input_id: "fixture-input",
    content: "",
  };
  const live = (event: unknown) => liveNotice({ kind: "event", seq: 1, event });
  assert.ok(live(body));
  assert.ok(live({ ...body, attachments: [ref, ref] }));
  assert.equal(
    live({ ...body, attachments: [{ ...ref, preview: received.preview }] }),
    null,
  );
  assert.equal(live({ ...body, attachments: Array(5).fill(ref) }), null);
  assert.equal(live({ ...body, attachments: [{ ...ref, width: 2049 }] }), null);
});

test("history thumbnails never accept a different source or full-size payload", () => {
  const sourceId = "b".repeat(64);
  assert.deepEqual(
    smallHistoryThumbnail({ ...received, sourceId }, sourceId),
    received,
  );
  assert.throws(
    () => smallHistoryThumbnail({ ...received, sourceId }, ref.id),
    /invalid_image_reply/,
  );
  assert.throws(
    () =>
      smallHistoryThumbnail(
        { ...received, sourceId, ref: { ...ref, width: 161 } },
        sourceId,
      ),
    /invalid_image_reply/,
  );
});

test("history thumbnail work is serialized, bounded and continues after one failure", async () => {
  const queue = new HistoryThumbnails();
  let unlock!: () => void;
  const gate = new Promise<void>((resolve) => (unlock = resolve));
  const events: string[] = [];
  const first = queue.read(async () => {
    events.push("first");
    await gate;
    throw Error("missing_image");
  });
  const checked = assert.rejects(first, /missing_image/);
  const remaining = Array.from({ length: 23 }, () =>
    queue.read(async () => {
      events.push("next");
      return imagePreview(received);
    }),
  );
  await assert.rejects(
    queue.read(async () => imagePreview(received)),
    /image_preview_queue_full/,
  );
  assert.deepEqual(events, ["first"]);
  unlock();
  await checked;
  await Promise.all(remaining);
  assert.equal(events.length, 24);
});

test("an edit's prepared image can never be used as a normal draft or in another edit", () => {
  const drafts = new UserImageDrafts();
  const normal = drafts.stage(
    1,
    { projectId: "project", threadId: "thread" },
    received,
  );
  const one = drafts.stage(
    1,
    { projectId: "project", threadId: "thread", editId: "edit-a" },
    received,
  );
  const two = drafts.stage(
    1,
    { projectId: "project", threadId: "thread", editId: "edit-b" },
    received,
  );
  const send = (key: string, editId?: string) =>
    drafts.payload(1, "project", "thread", "writer", false, [key], editId);
  assert.deepEqual(send(normal.key), [received.preview]);
  assert.deepEqual(send(one.key, "edit-a"), [received.preview]);
  assert.throws(() => send(one.key), /image_draft_unavailable/);
  assert.throws(() => send(normal.key, "edit-a"), /image_draft_unavailable/);
  assert.throws(() => send(two.key, "edit-a"), /image_draft_unavailable/);
  drafts.release(1, [one.key]);
  assert.deepEqual(send(normal.key), [received.preview]);
  assert.deepEqual(send(two.key, "edit-b"), [received.preview]);
});

test("multiple runtime inputs may stage images in one thread but each payload stays bounded and scoped", () => {
  const drafts = new UserImageDrafts();
  const images = Array.from({ length: 8 }, () =>
    drafts.stage(1, { projectId: "p", threadId: "t" }, imagePreview(received)),
  );
  assert.equal(
    drafts.payload(
      1,
      "p",
      "t",
      "peer",
      false,
      images.slice(0, 4).map((r) => r.key),
    ).length,
    4,
  );
  assert.equal(
    drafts.payload(
      1,
      "p",
      "t",
      "peer",
      false,
      images.slice(4).map((r) => r.key),
    ).length,
    4,
  );
  assert.throws(
    () =>
      drafts.payload(
        1,
        "p",
        "t",
        "peer",
        false,
        images.slice(0, 5).map((r) => r.key),
      ),
    /invalid_image_drafts/,
  );
  assert.throws(
    () =>
      drafts.payload(1, "p", "another-thread", "peer", false, [images[4].key]),
    /image_draft_unavailable/,
  );
  assert.throws(
    () => drafts.payload(2, "p", "t", "peer", false, [images[4].key]),
    /image_draft_unavailable/,
  );
});
