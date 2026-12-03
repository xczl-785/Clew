import assert from "node:assert/strict";
import { test } from "node:test";
import { liveNotice } from "../src/main/live-notice.ts";
import { UserImageDrafts, imagePreview } from "../src/main/user-images.ts";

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
