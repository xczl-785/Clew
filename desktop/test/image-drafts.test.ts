import { strict as assert } from "node:assert";
import test from "node:test";
import {
  galleryDimensions,
  galleryStep,
  galleryZoom,
  thumbnailReadBusy,
} from "../src/renderer/image-viewer-state";

import { ImageDrafts } from "../src/renderer/image-drafts";
import { createImageDraftOwner } from "../src/renderer/image-draft-owner";
import {
  isUserImageSource,
  userImageExtensions,
} from "../src/user-image-sources";

test("attachment picker and file hints use the supported source formats", () => {
  assert.deepEqual(userImageExtensions, [
    "png",
    "jpg",
    "jpeg",
    "webp",
    "bmp",
    "gif",
  ]);
  for (const extension of userImageExtensions) {
    assert.equal(
      isUserImageSource({
        type: "",
        name: `fixture.${extension.toUpperCase()}`,
      }),
      true,
    );
  }
  assert.equal(
    isUserImageSource({ type: "image/webp", name: "clipboard" }),
    true,
  );
  assert.equal(
    isUserImageSource({ type: "image/svg+xml", name: "file.svg" }),
    false,
  );
});

const image = (key: string, id = key) => ({
  key,
  preview: "data:image/png;base64,AA==",
  ref: { id, mime: "image/png", width: 10, height: 10, byte_len: 20 },
});
test("late preparation is bound to its original draft, not current selection", () => {
  const drafts = new ImageDrafts();
  const a = drafts.begin("new:a", "one.png")!;
  drafts.begin("b", "two.png");
  assert.deepEqual(drafts.complete("new:a", a, [image("a")]), []);
  assert.equal(drafts.rows("new:a")[0].image?.key, "a");
  assert.equal(drafts.rows("b")[0].status, "preparing");
});
test("cancelled preparation releases late results without resurrecting a row", () => {
  const drafts = new ImageDrafts();
  const id = drafts.begin("a", "image")!;
  drafts.remove("a", id);
  assert.deepEqual(drafts.complete("a", id, [image("late")]), ["late"]);
  assert.deepEqual(drafts.rows("a"), []);
});
test("delivery only consumes images on its own receipt; failures preserve prepared bytes", () => {
  const drafts = new ImageDrafts();
  const id = drafts.begin("a", "image")!;
  drafts.complete("a", id, [image("one")]);
  assert.deepEqual(drafts.reserve("a", "s", "input1"), ["one"]);
  assert.deepEqual(drafts.remove("a", id), []);
  assert.deepEqual(drafts.record("other", "input1"), []);
  drafts.failed("s", "input1");
  assert.equal(drafts.rows("a")[0].status, "ready");
  drafts.reserve("a", "s", "input2");
  assert.deepEqual(drafts.record("s", "input1"), []);
  assert.deepEqual(drafts.record("s", "input2"), ["one"]);
  assert.deepEqual(drafts.rows("a"), []);
});
test("duplicate and excess bytes are released; only bounded metadata/preview retained", () => {
  const drafts = new ImageDrafts();
  const id = drafts.begin("a", "picker")!;
  assert.deepEqual(
    drafts.complete("a", id, [
      image("one"),
      image("copy", "one"),
      image("two"),
      image("three"),
      image("four"),
      image("five"),
    ]),
    ["copy", "five"],
  );
  assert.equal(drafts.rows("a").length, 4);
  assert.equal(drafts.begin("a", "extra"), undefined);
  assert.throws(() => {
    const op = drafts.begin("b", "pending")!;
    drafts.reserve("b", "s", "i");
  }, /images_not_ready/);
});
test("removed view releases prepared keys and discards late results without affecting other drafts", () => {
  const drafts = new ImageDrafts();
  const ready = drafts.begin("removed", "one.png")!;
  drafts.complete("removed", ready, [image("ready")]);
  const pending = drafts.begin("removed", "pending.png")!;
  const kept = drafts.begin("kept", "two.png")!;
  drafts.complete("kept", kept, [image("kept")]);
  assert.deepEqual(drafts.discard("removed"), ["ready"]);
  assert.deepEqual(drafts.complete("removed", pending, [image("late")]), [
    "late",
  ]);
  assert.deepEqual(drafts.rows("removed"), []);
  assert.equal(drafts.rows("kept")[0].image?.key, "kept");
});
test("workbench image owner releases an abandoned picker result without touching the next view", async () => {
  let finishPicker!: (items: ReturnType<typeof image>[]) => void;
  const picked = new Promise<ReturnType<typeof image>[]>((resolve) => {
    finishPicker = resolve;
  });
  const traces: string[] = [];
  const owner = createImageDraftOwner(
    {
      async pickImages(scope) {
        traces.push("picker:" + scope.projectId);
        return picked;
      },
      async prepareImage() {
        throw Error("not used");
      },
      async reattachImage(scope, ref) {
        traces.push("reattach:" + scope.projectId + ":" + scope.threadId);
        return image("prepared-b", ref);
      },
      async releaseImages(keys) {
        traces.push("release:" + keys.join(","));
      },
    },
    () => {},
    String,
  );
  const first = owner.prepare(
    "view-a",
    { projectId: "a" },
    "picker",
    assert.fail,
  );
  await Promise.resolve();
  const second = owner.prepare(
    "view-b",
    { projectId: "b", threadId: "thread-b" },
    { ref: "historical-b" },
    assert.fail,
  );
  assert.deepEqual(traces, ["picker:a"]);
  owner.discard("view-a");
  finishPicker([image("abandoned-a")]);
  await Promise.all([first, second]);
  assert.deepEqual(traces, [
    "picker:a",
    "release:abandoned-a",
    "reattach:b:thread-b",
  ]);
  assert.equal(owner.rows("view-a").length, 0);
  assert.deepEqual(owner.reserve("view-b", "writer-b", "input-b"), [
    "prepared-b",
  ]);
  owner.record("writer-a", "input-b");
  assert.equal(owner.rows("view-b")[0].status, "sending");
  owner.record("writer-b", "input-b");
  assert.equal(owner.rows("view-b").length, 0);
  assert.equal(traces.at(-1), "release:prepared-b");
});

test("trusted request-too-large failure gives an actionable image/input hint", async () => {
  const { failureHint } = await import("../src/renderer/session");
  assert.equal(
    failureHint("model_request_too_large"),
    "模型服务拒绝了过大的请求。可减少图片、压缩后再附，或缩短输入后重试。",
  );
});

test("gallery moves only to adjacent items in its own message without wrapping", () => {
  assert.equal(galleryStep(1, -1, 3), 0);
  assert.equal(galleryStep(1, 1, 3), 2);
  assert.equal(galleryStep(0, -1, 3), 0);
  assert.equal(galleryStep(2, 1, 3), 2);
  assert.equal(galleryStep(0, 1, 1), 0);
});
test("fit contains large, portrait and small attachments; zoom preserves their aspect ratio", () => {
  const frame = { width: 640, height: 480 };
  const large = { width: 2048, height: 1024 };
  assert.deepEqual(galleryDimensions(frame, large, 1), {
    width: 640,
    height: 320,
  });
  assert.deepEqual(galleryDimensions(frame, large, 2), {
    width: 1280,
    height: 640,
  });
  assert.deepEqual(galleryDimensions(frame, { width: 500, height: 1000 }, 1), {
    width: 240,
    height: 480,
  });
  assert.deepEqual(galleryDimensions(frame, { width: 32, height: 16 }, 1), {
    width: 32,
    height: 16,
  });
});
test("gallery zoom can return to fit and never exceeds the defined scale", () => {
  assert.equal(galleryZoom(1, -1), 1);
  assert.equal(galleryZoom(1, 1), 1.25);
  assert.equal(galleryZoom(1.25, -1), 1);
  assert.equal(galleryZoom(4, 1), 4);
});

test("only temporary native thumbnail queue saturation should be retried", () => {
  assert.equal(
    thumbnailReadBusy(
      Error(
        "Error invoking remote method 'cba:attachmentThumbnail': Error: image_preview_queue_full",
      ),
    ),
    true,
  );
  assert.equal(thumbnailReadBusy(Error("data_queue_full")), true);
  assert.equal(thumbnailReadBusy(Error("image_unavailable")), false);
  assert.equal(thumbnailReadBusy(Error("image_invalid")), false);
  assert.equal(thumbnailReadBusy(Error("data_query_timeout")), false);
});

test("queued and steered image inputs move out of the composer without losing scoped receipts", () => {
  const drafts = new ImageDrafts();
  const id = drafts.begin("view", "first.png")!;
  drafts.complete("view", id, [image("one")]);
  drafts.move("view", "input:one");
  assert.equal(drafts.rows("view").length, 0);
  assert.deepEqual(drafts.reserve("input:one", "s", "one"), ["one"]);
  const next = drafts.begin("view", "second.png")!;
  drafts.complete("view", next, [image("two")]);
  assert.deepEqual(drafts.record("s", "one"), ["one"]);
  assert.equal(drafts.rows("view")[0].image?.key, "two");
});

test("cold image recovery produces a removable unavailable row, never reusable staging keys", () => {
  const drafts = new ImageDrafts();
  drafts.restore("input:cold", "view", [image("a").ref], "select original");
  assert.equal(drafts.rows("view")[0].status, "failed");
  assert.equal(drafts.rows("view")[0].image, undefined);
  assert.throws(() => drafts.reserve("view", "s", "i"), /images_not_ready/);
});
