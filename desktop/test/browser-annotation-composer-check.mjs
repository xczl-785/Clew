// Whole renderer integration through its typed desktop API boundary. No real
// writer, user files, network page or model is opened by this fixture.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { decodeBrowserAnnotations } from "../src/renderer/browser-annotation-delivery.ts";

const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN
    ? { executablePath: process.env.CHROME_BIN }
    : process.platform === "win32"
      ? { channel: "msedge" }
      : {}),
});
const page = await browser.newPage({
  viewport: { width: 1440, height: 960 },
  reducedMotion: "reduce",
});
page.setDefaultTimeout(8000);
const errors = [];
page.on("pageerror", (error) => errors.push(error.message));
await page.addInitScript(() => {
  const project = {
    id: "annotation-fixture",
    name: "Annotation fixture",
    path: "/fixtures/annotations",
  };
  const model = {
    profile: "fixture",
    model: "fixture",
    name: "Fixture image model",
    userImages: true,
    reasoning: { mode: "off" },
  };
  const settings = {
    diagnostic: "configured",
    profiles: [
      {
        id: "fixture",
        model: "fixture",
        displayName: model.name,
        credentialStatus: "not_required",
        protocol: "responses",
        reasoningLevels: ["none"],
      },
    ],
    workingModel: model,
    defaultProfile: "fixture",
    version: "v1",
    permission: "ask",
  };
  let ui = { drafts: {}, theme: "light", followUp: "queue" };
  const frames = new Set(),
    browserEvents = new Set();
  const calls = {
    open: [],
    send: [],
    prepare: [],
    annotation: [],
    browser: [],
    missing: [],
  };
  const subscriptions = (listeners) => (callback) => {
    listeners.add(callback);
    return () => listeners.delete(callback);
  };
  const emitBrowser = (event) => {
    for (const fn of browserEvents) fn(event);
  };
  let seq = 0,
    browserCount = 0;
  const emit = (id, event) => {
    for (const fn of frames)
      fn({
        id,
        frame: {
          kind: "event",
          seq: ++seq,
          event: {
            thread: "thread-a",
            session: "fixture-session",
            turn: 1,
            ...event,
          },
        },
      });
  };
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  canvas.getContext("2d").fillRect(0, 0, 1, 1);
  const png = canvas.toDataURL("image/png");
  const ref = {
    id: "a".repeat(64),
    mime: "image/png",
    width: 1,
    height: 1,
    byte_len: 70,
  };
  const anchor = {
    tag: "button",
    id: "count",
    classes: ["primary"],
    selector: "#count",
    rect: { x: 10, y: 20, width: 80, height: 30 },
    text: "计数加一",
    styles: {
      display: "inline-block",
      fontSize: "14px",
      color: "black",
      padding: "4px",
    },
  };
  let source = {
    id: "browser-1",
    kind: "annotation-drafts",
    documentRevision: 1,
    available: true,
    active: true,
    editing: false,
    drafts: [],
  };
  let failNextSend = false,
    draftRevision = 0;
  window.annotationFixture = {
    calls,
    anchor,
    ui: () => ui,
    save: (note = "批注：调整按钮", image = true) => {
      source = {
        ...source,
        editing: false,
        drafts: [
          {
            number: 1,
            draftRevision: String(++draftRevision),
            note,
            anchor,
            ...(image
              ? { image: png.split(",")[1] }
              : { imageUnavailable: true }),
          },
        ],
      };
      emitBrowser(source);
    },
    editing: (value) => {
      source = { ...source, editing: value };
      emitBrowser(source);
    },
    emit,
    emitBrowser,
    fail: () => {
      failNextSend = true;
    },
    record: (inputId, content, images = []) => {
      emit("writer-thread-a", {
        type: "input_recorded",
        input_id: inputId,
        content,
        ...(images.length ? { attachments: images } : {}),
      });
    },
    ref,
  };
  const api = {
    projects: async () => [project],
    readUI: async () => ui,
    saveUI: async (value) => {
      ui = value;
    },
    language: async () => ({
      preference: "zh-Hans",
      locale: "zh-Hans",
      source: "preference",
      version: "v1",
      writable: true,
    }),
    threads: async () => ({
      threads: [
        { id: "thread-a", title: "Annotation source", updatedAt: 2 },
        { id: "thread-b", title: "Other conversation", updatedAt: 1 },
      ],
      nextOffset: null,
    }),
    catalogRevision: async () => ({ catalog: "stable", project: "stable" }),
    archiveState: async () => "active",
    history: async (_project, thread) => ({
      entries: [
        { id: "saved-" + thread, kind: "assistant", text: "Saved " + thread },
      ],
      before: null,
      archiveState: "active",
    }),
    settings: async () => settings,
    childAgents: async () => ({ items: [], truncated: false }),
    peerInbox: async () => ({ items: [], hasMore: false }),
    fileCandidates: async () => ({ status: "empty", items: [] }),
    messageActions: async () => [],
    threadPermission: async () => ({
      mode: "ask",
      version: "v1",
      autoAvailable: true,
    }),
    sessionPermission: async () => ({
      mode: "ask",
      version: "v1",
      autoAvailable: true,
    }),
    onFrame: subscriptions(frames),
    onBrowserPreview: subscriptions(browserEvents),
    browserPreviewOpen: async (pid, scope) => {
      calls.browser.push({ pid, scope });
      browserCount++;
      return {
        id: "browser-" + browserCount,
        state: {
          url: "https://fixture.invalid/",
          attempted: "https://fixture.invalid/",
          loading: false,
          canBack: false,
          canForward: false,
        },
      };
    },
    browserPreviewPresent: async () => {},
    browserAnnotation: async (id, action, number, sourceDocument) => {
      calls.annotation.push({ id, action, number, sourceDocument });
      if (action === "remove") {
        source = {
          ...source,
          drafts: source.drafts.filter((d) => d.number !== number),
        };
        emitBrowser(source);
      }
      if (action === "edit") {
        source = { ...source, editing: true };
        emitBrowser(source);
      }
      if (action === "stop") {
        source = { ...source, editing: false };
        emitBrowser(source);
      }
      return { ok: true };
    },
    openSession: async (pid, tid) => {
      calls.open.push({ pid, tid });
      return {
        id: "writer-" + tid,
        projectId: pid,
        threadId: tid,
        workingModel: model,
      };
    },
    prepareImage: async (scope, bytes) => {
      const index = calls.prepare.length;
      const blob = new Blob([bytes], { type: "image/png" });
      const bitmap = await createImageBitmap(blob);
      const preparedRef = {
        ...ref,
        id: (bitmap.width === 2 ? "b" : "a").repeat(64),
        width: bitmap.width,
        height: bitmap.height,
        byte_len: bytes.byteLength,
      };
      bitmap.close();
      const key = `${preparedRef.width === 2 ? "ordinary" : "annotation"}-image-key-${index + 1}`;
      const preview = await new Promise((resolve) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.readAsDataURL(blob);
      });
      calls.prepare.push({
        scope,
        length: bytes.byteLength,
        signature: Array.from(new Uint8Array(bytes).slice(0, 8)),
        key,
        ref: preparedRef,
      });
      return { key, ref: preparedRef, preview };
    },
    releaseImages: async () => {},
    attachmentThumbnail: async () => ({ ref, preview: png }),
    attachmentImage: async () => ({ ref, preview: png }),
    send: async (
      id,
      text,
      skills,
      permission,
      inputId,
      browserScope,
      imageKeys,
    ) => {
      calls.send.push({
        id,
        text,
        skills,
        permission,
        inputId,
        browserScope,
        imageKeys,
      });
      if (failNextSend) {
        failNextSend = false;
        throw Error("input_too_large");
      }
    },
    release: async () => {},
  };
  window.clew = new Proxy(api, {
    get(target, name) {
      if (name in target) return target[name];
      if (String(name).startsWith("on")) return () => () => {};
      return async (...args) => {
        calls.missing.push({ name, args });
      };
    },
  });
});

const by = (name) => page.getByTestId(name);
const input = by("composer-input");
const chip = page.locator(".browser-annotation-chip");
const wait = (predicate) => page.waitForFunction(predicate);
const pasteOrdinaryImage = () =>
  input.evaluate((el) => {
    const canvas = document.createElement("canvas");
    canvas.width = 2;
    canvas.height = 1;
    canvas.getContext("2d").fillRect(0, 0, 2, 1);
    const png = Uint8Array.from(
      atob(canvas.toDataURL("image/png").split(",")[1]),
      (char) => char.charCodeAt(0),
    );
    const data = new DataTransfer();
    data.items.add(
      new File([png], "ordinary-image.png", { type: "image/png" }),
    );
    el.dispatchEvent(
      new ClipboardEvent("paste", {
        bubbles: true,
        cancelable: true,
        clipboardData: data,
      }),
    );
  });
try {
  await page.goto(new URL("../dist/renderer/index.html", import.meta.url).href);
  await by("thread-thread-a").click();
  await page.getByText("Saved thread-a", { exact: true }).waitFor();
  await by("right-workspace-toggle").click();
  await page.getByRole("button", { name: "浏览器", exact: true }).click();
  await page.getByRole("button", { name: "询问 Clew", exact: true }).waitFor();
  await page.evaluate(() => window.annotationFixture.save());
  await chip.waitFor();
  assert.match(await chip.innerText(), /1 条注释/);
  assert.deepEqual(
    await page.evaluate(() => [
      window.annotationFixture.calls.open,
      window.annotationFixture.calls.send,
    ]),
    [[], []],
    "saving a page annotation must not start a writer or send",
  );

  await chip.hover();
  await page.getByRole("button", { name: "编辑批注", exact: true }).click();
  await wait(() =>
    window.annotationFixture.calls.annotation.some(
      (call) => call.action === "edit",
    ),
  );
  assert.deepEqual(
    await page.evaluate(() =>
      window.annotationFixture.calls.annotation.find(
        (call) => call.action === "edit",
      ),
    ),
    {
      id: "browser-1",
      action: "edit",
      number: 1,
      sourceDocument: { documentRevision: 1, draftRevision: "1" },
    },
  );
  assert.equal(
    await by("send").isEnabled(),
    false,
    "unfinished edit locks final chat send",
  );
  await page.locator(".thread-head h1").click();
  assert.equal(
    await page.evaluate(
      () => window.annotationFixture.calls.annotation.at(-1).action,
    ),
    "stop",
    "click outside native editor cancels and consumes the renderer click",
  );
  await page
    .getByRole("button", { name: "移除批注附件，保留网页草稿", exact: true })
    .click();
  assert.equal(await chip.count(), 0);
  assert.equal(
    await page.evaluate(
      () =>
        window.annotationFixture.calls.annotation.filter(
          (c) => c.action === "remove",
        ).length,
    ),
    0,
    "detach cannot delete source draft",
  );
  await page.evaluate(() => window.annotationFixture.save("重新附入批注"));
  await chip.waitFor();
  await chip.hover();
  await page.getByRole("button", { name: "删除批注", exact: true }).click();
  await chip.waitFor({ state: "hidden" });
  assert.equal(
    await page.evaluate(
      () =>
        window.annotationFixture.calls.annotation.filter(
          (c) => c.action === "remove",
        ).length,
    ),
    1,
  );

  await page.evaluate(() => window.annotationFixture.save("发送正文与锚点"));
  await chip.waitFor();
  await by("thread-thread-b").click();
  await page.getByText("Saved thread-b", { exact: true }).waitFor();
  assert.equal(
    await chip.count(),
    0,
    "source annotation stays with its own conversation",
  );
  await by("thread-thread-a").click();
  await chip.waitFor();
  await pasteOrdinaryImage();
  await page.getByTestId("composer-images").locator("img").waitFor();
  await wait(() => window.annotationFixture.calls.prepare.length === 1);
  assert.equal(
    await page.getByTestId("composer-images").locator("img").count(),
    1,
    "ordinary image remains visible beside annotation attachment before sending",
  );
  assert.equal(
    await page.evaluate(() => window.annotationFixture.calls.open.length),
    0,
  );
  await input.fill("普通消息正文");
  await by("send").click();
  await wait(() => window.annotationFixture.calls.send.length === 1);
  const first = await page.evaluate(
    () => window.annotationFixture.calls.send[0],
  );
  const decoded = decodeBrowserAnnotations(first.text);
  assert.equal(decoded.text, "普通消息正文");
  assert.equal(decoded.annotations[0].note, "发送正文与锚点");
  assert.deepEqual(
    decoded.annotations[0].anchor,
    await page.evaluate(() => window.annotationFixture.anchor),
  );
  assert.deepEqual(
    first.imageKeys,
    ["ordinary-image-key-1", "annotation-image-key-2"],
    "annotation composition appends its image without replacing the existing ordinary attachment",
  );
  assert.equal(
    await input.inputValue(),
    "",
    "ordinary composer text clears together with the encoded send",
  );
  assert.equal(
    await page.evaluate(() => window.annotationFixture.calls.open.length),
    1,
  );
  assert.equal(
    await page.evaluate(
      () =>
        window.annotationFixture.calls.annotation.filter(
          (c) => c.action === "remove",
        ).length,
    ),
    1,
    "transport ACK is not an input-recorded receipt",
  );
  const prepared = await page.evaluate(
    () => window.annotationFixture.calls.prepare[1],
  );
  assert.deepEqual(
    prepared.signature,
    [137, 80, 78, 71, 13, 10, 26, 10],
    "real PNG preparation uses ordinary attachment lane",
  );
  await page.evaluate(() => {
    window.annotationFixture.emit("writer-thread-a", { type: "turn_started" });
    window.annotationFixture.record("unrelated-input", "unrelated");
  });
  assert.equal(
    await page.evaluate(
      () =>
        window.annotationFixture.calls.annotation.filter(
          (c) => c.action === "remove",
        ).length,
    ),
    1,
  );
  await page.evaluate(
    ({ inputId, text }) =>
      window.annotationFixture.record(
        inputId,
        text,
        window.annotationFixture.calls.prepare.map((value) => value.ref),
      ),
    first,
  );
  await wait(
    () =>
      window.annotationFixture.calls.annotation.filter(
        (c) => c.action === "remove",
      ).length === 2,
  );
  await page.locator(".sent-browser-annotation-chip").waitFor();
  assert.equal(
    await page.locator(".browser-annotation-message .rich").innerText(),
    "普通消息正文",
  );
  assert.equal(
    await page.locator(".history-image-tile").count(),
    2,
    "recorded history retains ordinary image plus annotation screenshot",
  );

  await page.evaluate(() => {
    window.annotationFixture.emit("writer-thread-a", {
      type: "turn_result",
      outcome: "completed",
    });
    window.annotationFixture.save("取回后不要重复截图");
    window.annotationFixture.fail();
  });
  await chip.waitFor();
  await pasteOrdinaryImage();
  await page.getByTestId("composer-images").locator("img").waitFor();
  await input.fill("带普通图的失败重试正文");
  await by("send").click();
  await wait(() => window.annotationFixture.calls.send.length === 2);
  await by("queue-restore").waitFor();
  const failedWithImages = await page.evaluate(
    () => window.annotationFixture.calls.send[1],
  );
  assert.deepEqual(failedWithImages.imageKeys, [
    "ordinary-image-key-3",
    "annotation-image-key-4",
  ]);
  await by("queue-restore").click();
  await chip.waitFor();
  assert.equal(await input.inputValue(), "带普通图的失败重试正文");
  assert.equal(
    await page.getByTestId("composer-images").locator("img").count(),
    1,
    "restoring retains ordinary image and returns annotation pixels to the annotation owner",
  );
  assert.equal(await by("queued-item").count(), 0);
  await by("send").click();
  await wait(() => window.annotationFixture.calls.send.length === 3);
  const retried = await page.evaluate(
    () => window.annotationFixture.calls.send[2],
  );
  assert.deepEqual(
    retried.imageKeys,
    ["ordinary-image-key-3", "annotation-image-key-5"],
    "retry regenerates exactly one annotation screenshot; it must not append a third image",
  );
  assert.equal(
    decodeBrowserAnnotations(retried.text).annotations[0].note,
    "取回后不要重复截图",
  );
  await page.evaluate(({ inputId, text, imageKeys }) => {
    window.annotationFixture.emit("writer-thread-a", { type: "turn_started" });
    window.annotationFixture.record(
      inputId,
      text,
      imageKeys.map(
        (key) =>
          window.annotationFixture.calls.prepare.find(
            (value) => value.key === key,
          ).ref,
      ),
    );
  }, retried);
  await wait(
    () =>
      window.annotationFixture.calls.annotation.filter(
        (call) => call.action === "remove",
      ).length === 3,
  );

  await page.evaluate(() => {
    window.annotationFixture.emit("writer-thread-a", {
      type: "turn_result",
      outcome: "completed",
    });
    window.annotationFixture.save("无图失败后保持批注", false);
    window.annotationFixture.fail();
  });
  await chip.waitFor();
  await input.fill("失败时的普通正文");
  await by("send").click();
  await wait(() => window.annotationFixture.calls.send.length === 4);
  await wait(() =>
    Object.values(window.annotationFixture.ui().queuedDrafts ?? {}).some(
      (rows) => rows.some((text) => text.includes("无图失败后保持批注")),
    ),
  );
  const queued = await page.evaluate(() =>
    Object.values(window.annotationFixture.ui().queuedDrafts ?? {}).flat(),
  );
  assert(
    queued.some(
      (text) =>
        decodeBrowserAnnotations(text)?.annotations[0].note ===
        "无图失败后保持批注",
    ),
    "failed no-image annotation stays an indivisible ordinary queue message",
  );
  assert(
    !(await page
      .locator(".queued")
      .innerText()
      .then(
        (text) =>
          text.includes("clew-browser-annotations") ||
          text.includes('"anchor"'),
      )),
  );
  assert.deepEqual(errors, []);
  console.log(
    "PASS whole App annotation save/detach/delete/edit lock/source isolation; ordinary text+anchor+PNG send, receipt correlation, compact history, two-image restore/retry without duplication, no-image failure queue recovery",
  );
} catch (error) {
  console.error(await page.locator("body").innerText());
  console.error("page errors:", errors);
  console.error(
    "fixture:",
    await page.evaluate(() => window.annotationFixture?.calls),
  );
  throw error;
} finally {
  await browser.close();
}
