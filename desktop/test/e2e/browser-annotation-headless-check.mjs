import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  headless: true,
  ...(process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL
    ? { executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL }
    : process.platform === "win32"
      ? { channel: "msedge" }
      : {}),
});
try {
  const {
    outputFiles: [moduleSource],
  } = await build({
    entryPoints: ["src/main/browser-annotation-dom.ts"],
    bundle: true,
    write: false,
    platform: "node",
    format: "cjs",
  });
  const module = { exports: {} };
  new Function("module", "exports", moduleSource.text)(module, module.exports);
  const { runBrowserAnnotation } = module.exports;
  const page = await browser.newPage({
    bypassCSP: true,
    viewport: { width: 680, height: 520 },
  });
  await page.setContent(
    '<main><button id="first" style="position:absolute;left:30px;top:30px">First target</button><button id="second" style="position:absolute;left:230px;top:30px">Second target</button><input id="secret" type="password" value="NEVER_SEND"><div style="height:1800px"></div></main>',
  );
  const contents = {
    executeJavaScriptInIsolatedWorld: (_world, [{ code }]) =>
      page.evaluate((source) => (0, eval)(source), code),
  };
  const send = (input) =>
    runBrowserAnnotation(contents, {
      href: "about:blank",
      number: 1,
      ...input,
    });
  const point = async (selector) => {
    const r = await page.locator(selector).boundingBox();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  };
  const first = await send({
    kind: "pick",
    ...(await point("#first")),
    lock: true,
  });
  assert.equal(first.id, "first");
  assert.equal(await send({ kind: "painted" }), true);
  assert.equal(await send({ kind: "commit", note: "First note" }), true);
  const second = await send({
    kind: "pick",
    number: 2,
    ...(await point("#second")),
    lock: true,
  });
  assert.equal(
    await send({ kind: "commit", number: 2, note: "Second note" }),
    true,
  );
  let layout = await send({ kind: "layout" });
  assert.deepEqual(
    layout.markers.map((m) => m.number),
    [1, 2],
  );
  await page.locator("#first").evaluate((el) => (el.style.top = "130px"));
  const restored = await send({ kind: "restore" });
  assert.equal(restored.y, 130, "exact original element follows layout");
  await page.locator("#first").evaluate((el) => el.remove());
  await page
    .locator("main")
    .evaluate((el) =>
      el.insertAdjacentHTML(
        "beforeend",
        '<button id="first" style="position:absolute;left:30px;top:130px">First target</button>',
      ),
    );
  assert.equal(
    await send({ kind: "restore" }),
    null,
    "same selector/text cannot rebind a different element",
  );
  await send({ kind: "display", visible: true, hidden: true });
  layout = await send({ kind: "layout" });
  assert.equal(layout.markers.length, 1);
  assert.equal(
    await send({ kind: "pick", ...(await point("#secret")), lock: true }),
    null,
  );
  await send({ kind: "remove", number: 2 });
  assert.equal((await send({ kind: "layout" })).markers.length, 0);
  await send({ kind: "clear" });
  assert.equal(await send({ kind: "verify" }), false);
  assert(!JSON.stringify(first).includes("NEVER_SEND"));
  console.log(
    "PASS isolated DOM: multiple exact element identities, live layout, replacement rejection, sensitive rejection, removal and cleanup",
  );

  const {
    outputFiles: [preload],
  } = await build({
    entryPoints: ["src/browser-annotation-preload.ts"],
    bundle: true,
    write: false,
    platform: "node",
    format: "cjs",
    external: ["electron"],
  });
  await page.setContent(
    await readFile("src/renderer/browser-annotation-editor.html", "utf8"),
  );
  await page.addScriptTag({
    content:
      "window.qa={actions:[]};window.require=()=>({ipcRenderer:{send:(_channel,value)=>window.qa.actions.push(value),on:(_channel,callback)=>window.qa.state=callback}});var module={exports:{}};" +
      preload.text +
      ';window.dispatchEvent(new Event("DOMContentLoaded"));',
  });
  const state = {
    locale: "zh-CN",
    theme: "light",
    active: true,
    hidden: false,
    zoom: 1,
    drafts: [
      { number: 1, anchor: first, note: "First note" },
      { number: 2, anchor: second, note: "Second note" },
    ],
    layout: {
      markers: [
        { number: 1, rect: { x: 30, y: 30, width: 90, height: 30 } },
        { number: 2, rect: { x: 230, y: 30, width: 90, height: 30 } },
      ],
      current: { x: 30, y: 30, width: 90, height: 30 },
    },
  };
  const update = (input) =>
    page.evaluate((value) => window.qa.state(null, value), input);
  const last = async (action) =>
    page.evaluate(
      (name) =>
        window.qa.actions.filter((value) => value.action === name).at(-1),
      action,
    );
  await update(state);
  assert.equal(await page.locator("#capture").isDisabled(), true);
  assert.match(
    await page.locator("#capture").getAttribute("title"),
    /暂未实现/,
  );
  await page.locator("#capture").evaluate((el) => el.click());
  assert.equal(
    await last("capture"),
    undefined,
    "disabled screenshot placeholder must not send an action",
  );
  await page.locator('.mark[data-number="1"]').hover();
  assert.equal(await page.locator("#preview").innerText(), "First note");
  await page.locator("#preview").click();
  assert.equal((await last("edit")).number, 1);
  const editing = {
    ...state,
    editing: { key: "first-edit", selection: state.drafts[0], removable: true },
  };
  await update(editing);
  assert.equal(await page.locator("#capture").isDisabled(), true);
  const input = page.locator("textarea");
  await input.fill("Unsaved user input");
  await update(editing);
  assert.equal(
    await input.inputValue(),
    "Unsaved user input",
    "layout snapshots cannot overwrite typing",
  );
  await page.mouse.click(600, 240);
  assert.equal((await last("cancel")).action, "cancel");
  await input.fill("Saved content");
  await page.locator("#submit").click();
  assert.equal((await last("save")).note, "Saved content");
  await page.locator("#delete").click();
  assert.equal((await last("remove")).number, 1);
  await update(state);
  await page.locator("#hide").click();
  assert(await last("hide"));
  await page.locator("#finish").click();
  assert(await last("finish"));
  await page.locator("#stop").click();
  assert(await last("stop"));
  await page.setViewportSize({ width: 250, height: 300 });
  const bar = await page.locator("#toolbar").boundingBox();
  assert(bar.x >= 0 && bar.x + bar.width <= 250);
  await page.locator("#drag").focus();
  await page.keyboard.press("ArrowLeft");
  const moved = await page.locator("#toolbar").boundingBox();
  assert(moved.x >= 12);
  await update({
    ...state,
    editing: { ...editing.editing, key: "compact-edit" },
  });
  const card = await page.locator("#editor").boundingBox();
  assert(
    card.x >= 0 &&
      card.y >= 0 &&
      card.x + card.width <= 250 &&
      card.y + card.height <= 300,
  );
  console.log(
    "PASS trusted surface: numbered hover/edit, preserved typing, outside cancellation, save/delete, finish/hide/exit and compact bounds",
  );
} finally {
  await browser.close();
}
