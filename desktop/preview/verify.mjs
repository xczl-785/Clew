import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

// Runs against the isolated preview server; never starts Electron or a sidecar.
const base = new URL(process.env.CLEW_PREVIEW_URL || "http://localhost:4176");
assert.ok(["localhost", "127.0.0.1", "[::1]"].includes(base.hostname));
const evidence = fileURLToPath(new URL("./evidence/", import.meta.url));
await mkdir(evidence, { recursive: true });
const browser = await chromium.launch({
  ...(process.env.CLEW_QA_BROWSER_EXECUTABLE
    ? { executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE }
    : { channel: "msedge" }),
  headless: true,
});
const context = await browser.newContext({
  viewport: { width: 1440, height: 1000 },
});
context.setDefaultTimeout(10000);
const page = await context.newPage();
const errors = [],
  external = [],
  checks = [];
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() === "error")
    errors.push(`${message.text()} ${message.location().url || ""}`.trim());
});
await context.route("**/*", (route) => {
  const url = new URL(route.request().url());
  if (["data:", "blob:"].includes(url.protocol) || url.origin === base.origin)
    return route.continue();
  external.push(url.origin + url.pathname);
  return route.abort("blockedbyclient");
});
async function until(read, predicate, description) {
  const end = Date.now() + 10000;
  let value;
  while (Date.now() < end) {
    value = await read();
    if (predicate(value)) return value;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail(`${description}: ${JSON.stringify(value)}`);
}
async function check(name, run) {
  await run();
  checks.push(name);
  console.log(`PASS ${name}`);
}
let app, surface;
const framePath = (frame) => {
  const url = frame.url();
  return url ? new URL(url).pathname : "";
};
async function frames() {
  app = await until(
    () =>
      Promise.resolve(
        page.frames().find((frame) => framePath(frame).startsWith("/app/")),
      ),
    Boolean,
    "production app frame",
  );
  surface = await until(
    () =>
      Promise.resolve(
        page.frames().find((frame) => framePath(frame).startsWith("/surface/")),
      ),
    Boolean,
    "trusted annotation surface",
  );
  await app.getByTestId("composer-input").waitFor();
}
async function control(action, extra = {}) {
  if (!Object.keys(extra).length) {
    await page.locator(`[data-action="${action}"]`).click();
    return;
  }
  await page.evaluate(
    ({ action, extra }) => {
      const target = [...document.querySelectorAll("iframe")].find((frame) =>
        new URL(frame.src).pathname.startsWith("/app/"),
      );
      if (!target?.contentWindow) throw Error("Missing app iframe");
      target.contentWindow.postMessage(
        { channel: "clew-preview-control", action, ...extra },
        location.origin,
      );
    },
    { action, extra },
  );
}
async function hostState() {
  return app.evaluate(() => window.CLEW_PREVIEW_HOST.state);
}
async function reset() {
  await Promise.all([
    app.waitForNavigation({ waitUntil: "load" }),
    control("reset"),
  ]);
  await frames();
}
async function screenshot(name) {
  await page.screenshot({ path: `${evidence}/${name}.png`, fullPage: true });
}
async function saveNote(text) {
  await surface.locator("#editor").waitFor({ state: "visible" });
  await surface.locator("textarea").fill(text);
  await surface.locator("#submit").click();
  await surface.locator("#editor").waitFor({ state: "hidden" });
}
async function attachmentCount(count) {
  await until(
    () => app.locator(".browser-annotation-chip").allTextContents(),
    (labels) =>
      count
        ? labels.length === 1 && labels[0].startsWith(String(count) + " ")
        : labels.length === 0,
    `${count} production annotation attachments`,
  );
}
async function openAttachments() {
  // The production chip opens on pointer enter. A click here would close it.
  await app.locator(".browser-annotation-chip").hover();
  await app.locator(".browser-annotation-attachment-panel").waitFor();
}

try {
  await check(
    "preview compiles production renderer and trusted surface sources",
    async () => {
      const runner = await readFile(
        new URL("../scripts/preview.mjs", import.meta.url),
        "utf8",
      );
      assert.match(
        runner,
        /entryPoints:\s*\[source\("src\/renderer\/index\.tsx"\)\]/,
      );
      assert.match(
        runner,
        /entryPoints:\s*\[source\("src\/browser-annotation-preload\.ts"\)\]/,
      );
      assert.match(runner, /src\/renderer\/browser-annotation-editor\.html/);
      assert.doesNotMatch(runner, /entryPoints:\s*\["preview\/.*\.css"\]/);
    },
  );
  await page.goto(base.href);
  await frames();
  // Remaining assertions deliberately use production semantic selectors.
  await check(
    "real composer remains interactive beside native-style overlays",
    async () => {
      const composer = app.getByTestId("composer-input");
      await composer.click();
      await composer.fill("预览输入不会调用真实模型");
      assert.equal(await composer.inputValue(), "预览输入不会调用真实模型");
    },
  );
  await screenshot("initial");
  await check(
    "saved page notes attach immediately and use the production editor",
    async () => {
      await control("seed");
      await attachmentCount(2);
      assert.equal(
        await surface.locator("#capture").isDisabled(),
        true,
        "screenshot entry stays disabled",
      );
      await openAttachments();
      await app
        .getByRole("button", { name: "编辑批注", exact: true })
        .first()
        .click();
      await saveNote("验收：第一条批注保存");
      await attachmentCount(2);
      await openAttachments();
      assert.match(
        await app.locator(".browser-annotation-attachment-panel").innerText(),
        /验收：第一条批注保存/,
      );
    },
  );
  await check(
    "outside click cancels editing without changing the saved note",
    async () => {
      await app
        .getByRole("button", { name: "编辑批注", exact: true })
        .first()
        .click();
      await surface.locator("textarea").fill("这段临时正文必须丢弃");
      await surface.locator("body").click({ position: { x: 4, y: 4 } });
      await surface.locator("#editor").waitFor({ state: "hidden" });
      await openAttachments();
      const text = await app
        .locator(".browser-annotation-attachment-panel")
        .innerText();
      assert.match(text, /验收：第一条批注保存/);
      assert.doesNotMatch(text, /这段临时正文必须丢弃/);
    },
  );
  await check(
    "deleting in place updates the formal attachment count",
    async () => {
      await app
        .getByRole("button", { name: "编辑批注", exact: true })
        .first()
        .click();
      await surface.locator("#delete").click();
      await attachmentCount(1);
    },
  );
  await check(
    "picking the real fixture page creates a new note without activating the page",
    async () => {
      const annotate = app.locator(".browser-ask-clew");
      if ((await annotate.getAttribute("aria-pressed")) !== "true")
        await annotate.click();
      const guest = page
        .frames()
        .find((frame) => framePath(frame) === "/page/");
      assert.ok(guest, "isolated guest frame");
      const target = await guest.locator("#count").boundingBox();
      const overlay = await (await surface.frameElement()).boundingBox();
      const composer = await app.getByTestId("composer-input").boundingBox();
      assert.ok(
        overlay.x >= composer.x + composer.width,
        "annotation overlay is confined to the right workspace",
      );
      const position = {
        x: target.x + target.width / 2 - overlay.x,
        y: target.y + target.height / 2 - overlay.y,
      };
      await surface.locator("body").click({ position });
      await surface.locator("#editor").waitFor();
      await surface.locator("textarea").fill("取消的新选取");
      await surface.locator("#cancel").click();
      await attachmentCount(1);
      await surface.locator("body").click({ position });
      await saveNote("验收：从真实页面新建批注");
      await attachmentCount(2);
      assert.equal(
        await guest.locator("#count-value").innerText(),
        "0",
        "picking does not activate page button",
      );
    },
  );
  await screenshot("saved-note");
  await check(
    "image plus annotation sends through the real composer into compact history",
    async () => {
      const before = await app.locator(".sent-browser-annotation-chip").count();
      await app.getByTestId("composer-add").click();
      await app.getByTestId("composer-images-pick").click();
      await app.getByTestId("composer-images").locator("img").waitFor();
      await app
        .getByTestId("composer-input")
        .fill("验收：图片与批注一起模拟发送");
      await app.getByTestId("send").click();
      await until(
        () => app.locator(".sent-browser-annotation-chip").count(),
        (count) => count === before + 1,
        "new compact annotation history",
      );
      await attachmentCount(0);
      await app.getByTestId("history-image-strip").last().waitFor();
      await app.getByTestId("composer-images").waitFor({ state: "hidden" });
      await app.locator(".sent-browser-annotation-chip").last().hover();
      await app.locator(".sent-browser-annotation-popover").waitFor();
      assert.equal(
        await app.locator(".sent-browser-annotation-popover article").count(),
        2,
      );
      assert.equal(
        await app.locator(".sent-browser-annotation-popover button").count(),
        0,
        "sent annotation history is read-only",
      );
      await app.getByTestId("composer-input").hover();
    },
  );
  await screenshot("sent-history");
  await check(
    "theme and narrow layout reuse the same production surface",
    async () => {
      const initial = await app.evaluate(
        () => document.documentElement.style.colorScheme,
      );
      await control("theme");
      await until(
        () => app.evaluate(() => document.documentElement.style.colorScheme),
        (value) => value !== initial,
        "theme update",
      );
      const theme = await app.evaluate(
        () => document.documentElement.style.colorScheme,
      );
      await until(
        () =>
          surface.evaluate(() => document.documentElement.style.colorScheme),
        (value) => value === theme,
        "surface theme follows app",
      );
      await page.locator("#compact").click();
      const bounds = await page.locator("#workbench").boundingBox();
      assert.ok(bounds.width <= 900, "compact preview width");
      await app.getByTestId("composer-input").click();
      await app.getByTestId("composer-input").fill("窄栏仍可编辑");
      assert.equal(
        await app.getByTestId("composer-input").inputValue(),
        "窄栏仍可编辑",
      );
    },
  );
  await screenshot("compact-theme");
  await check(
    "reset removes preview edits and history without persisted user state",
    async () => {
      await reset();
      await attachmentCount(0);
      await until(
        () => app.getByTestId("composer-input").inputValue(),
        (value) => value === "",
        "reset composer",
      );
      const state = await until(
        hostState,
        (value) =>
          value.drafts.length === 0 && !value.editing && value.sent === 0,
        "reset fixture state",
      );
      assert.ok(state.browserIds.length <= 1);
      await app
        .locator(".sent-browser-annotation-chip")
        .waitFor({ state: "hidden" });
      await surface.locator("#editor").waitFor({ state: "hidden" });
      assert.deepEqual(
        await app.evaluate(() => Object.keys(localStorage)),
        [],
        "preview does not persist into browser user storage",
      );
    },
  );
  await screenshot("reset");
  await check(
    "the sent-scene control refreshes compact history immediately",
    async () => {
      await control("sent");
      await until(
        () => app.locator(".sent-browser-annotation-chip").count(),
        (count) => count === 1,
        "sent scene visible without changing conversations",
      );
      await app.getByTestId("history-image-strip").waitFor();
      await screenshot("sent-scene");
      await reset();
      await until(
        hostState,
        (value) => value.sent === 0 && value.drafts.length === 0,
        "final reset",
      );
    },
  );
  await check("no external host calls or browser errors", async () => {
    const state = await hostState();
    assert.deepEqual(
      state.calls.filter((call) => call.startsWith("unsupported:")),
      [],
    );
    assert.deepEqual(external, []);
    assert.deepEqual(errors, []);
  });
} catch (error) {
  await screenshot("failure").catch(() => {});
  throw error;
} finally {
  await writeFile(
    `${evidence}/verification.json`,
    JSON.stringify({ checks, errors, external }, null, 2),
  );
  await context.close();
  await browser.close();
}
