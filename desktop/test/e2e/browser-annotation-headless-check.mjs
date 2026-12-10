import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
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
  const page = await browser.newPage();
  await page.setContent(
    '<main id="card"><button id="action"><span id="inner">Normal label</span></button><p style="opacity:0"><span>NOT_ON_SCREEN</span></p><input id="secret" type="password" value="NEVER_SEND"></main>',
  );
  const contents = {
    executeJavaScriptInIsolatedWorld: (_world, [{ code }]) =>
      page.evaluate((source) => (0, eval)(source), code),
  };
  const point = async (selector) => {
    const b = await page.locator(selector).boundingBox();
    return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  };
  const send = (input) =>
    runBrowserAnnotation(contents, {
      href: "about:blank",
      number: 1,
      ...input,
    });
  const at = await point("#inner");
  await send({ kind: "pick", ...at, lock: false });
  await send({ kind: "step", parent: true });
  await send({ kind: "step", parent: true });
  const anchor = await send({ kind: "pick", ...at, lock: true });
  assert.equal(anchor.id, "card");
  assert.equal(anchor.selector, "#card");
  assert(anchor.text.includes("Normal label"));
  assert(!JSON.stringify(anchor).match(/NEVER_SEND|NOT_ON_SCREEN/));
  assert.equal(await send({ kind: "painted" }), true);
  assert.equal(
    await page.evaluate(() => document.elementFromPoint(20, 15).id),
    "inner",
  );
  await send({ kind: "clear" });
  assert.equal(await send({ kind: "verify" }), false);
  assert.equal(
    await send({ kind: "pick", ...(await point("#secret")), lock: true }),
    null,
  );
  await send({ kind: "clear" });
  console.log(
    "PASS real Chromium: isolated picker hit/parent, paint, visibility, sensitive rejection and cleanup",
  );

  const built = await build({
    stdin: {
      resolveDir: process.cwd(),
      loader: "tsx",
      contents: `
    import {useState} from "react";
    import {createRoot} from "react-dom/client";
    import {useBrowserAnnotation} from "./src/renderer/BrowserAnnotation";
    import "./src/renderer/right-workspace.css";
    let fn;
    window.qa={events:[],emit:(event)=>fn(event)};
    window.clew={
      onBrowserPreview:(cb)=>{fn=cb;return()=>{fn=undefined}},
      browserAnnotation:async(id,action,number)=>{window.qa.events.push({action,number});return window.qa.block?{ok:false,reason:"private_traffic"}:{ok:true}},
    };
    function Test(){
      const [eligible,setEligible]=useState(false);
      const {panel,pickButton,drawerButton}=useBrowserAnnotation("tab",eligible,async (text,file)=>{
        window.qa.events.push({text,size:file?.size}); return true;
      });
      return <>
        <button onClick={()=>setEligible(true)}>Ready fixture</button>
        <div className="browser-preview" style={{width:660}}>
          <div className="browser-preview-tools">{pickButton}<form/><span>{drawerButton}</span></div>{panel}
        </div>
      </>;
    }
    createRoot(document.getElementById("root")).render(<Test/>);
  `,
    },
    bundle: true,
    write: false,
    outdir: process.cwd(),
    jsx: "automatic",
  });
  await page.setContent('<div id="root"></div>');
  for (const file of built.outputFiles)
    if (file.path.endsWith(".css"))
      await page.addStyleTag({ content: file.text });
  await page.addScriptTag({
    content: built.outputFiles.find((f) => f.path.endsWith(".js")).text,
  });
  const pick = page.locator(".browser-ask-clew");
  await pick.waitFor();
  assert.equal(await pick.isDisabled(), true);
  await page.getByText("Ready fixture").click();
  assert.equal(await pick.isDisabled(), false);
  assert.equal(await pick.locator("span").isVisible(), true);
  await page
    .locator(".browser-preview")
    .evaluate((el) => (el.style.width = "330px"));
  assert.equal(await pick.locator("span").isVisible(), false);
  await pick.click();
  assert.equal(await pick.getAttribute("aria-pressed"), "true");
  await page.keyboard.press("ArrowUp");
  assert(
    await page.evaluate(() =>
      window.qa.events.some((event) => event.action === "parent"),
    ),
  );
  await page.keyboard.press("Escape");
  assert.equal(await pick.getAttribute("aria-pressed"), "false");
  await pick.click();
  const image = await page.evaluate(() => {
    const c = document.createElement("canvas");
    c.width = 100;
    c.height = 80;
    c.getContext("2d").fillRect(0, 0, 100, 80);
    return c.toDataURL("image/png").split(",")[1];
  });
  await page.evaluate(
    ({ anchor, image }) => {
      window.qa.emit({
        id: "tab",
        kind: "annotation-pick",
        selection: { number: 1, anchor, image, note: "First user note" },
      });
      window.qa.emit({
        id: "tab",
        kind: "annotation-pick",
        selection: {
          number: 2,
          anchor,
          imageUnavailable: true,
          note: "Second user note",
        },
      });
      window.qa.emit({ id: "tab", kind: "annotation", active: false });
    },
    { anchor, image },
  );
  assert.equal(
    await page.locator(".browser-annotation-drafts").count(),
    0,
    "draft list must not push the page on save",
  );
  assert.equal(
    await page.locator(".browser-preview-status").count(),
    0,
    "no picker instruction strip",
  );
  assert.match(await page.locator(".browser-annotation-send").innerText(), /2/);
  await page.locator(".browser-annotation-drawer-button").click();
  const rows = page.locator(".browser-annotation-drafts section");
  assert.equal(await rows.count(), 2);
  await rows.nth(0).locator("button").first().click();
  assert(
    await page.evaluate(() =>
      window.qa.events.some(
        (event) => event.action === "edit" && event.number === 1,
      ),
    ),
  );
  await page.evaluate(
    (anchor) =>
      window.qa.emit({
        id: "tab",
        kind: "annotation-pick",
        selection: {
          number: 3,
          anchor,
          note: "Delete me",
          imageUnavailable: true,
        },
      }),
    anchor,
  );
  await rows.nth(2).locator("button").last().click();
  await rows.nth(2).waitFor({ state: "detached" });
  await page.locator(".browser-annotation-send").click();
  await page.waitForFunction(() =>
    window.qa.events.some((event) => event.text),
  );
  const delivered = await page.evaluate(() =>
    window.qa.events.find((event) => event.text),
  );
  assert(
    delivered.text.includes("First user note") &&
      delivered.text.includes("Second user note") &&
      delivered.text.includes("#card"),
  );
  assert(delivered.size > 0);
  assert(!delivered.text.includes("Delete me"));
  assert.equal(await page.locator(".browser-annotation-drafts").count(), 0);
  await page.evaluate(() => {
    window.qa.block = true;
  });
  await pick.click();
  assert.match(
    await page.getByRole("alert").innerText(),
    /受保护|protected traffic/,
  );
  console.log(
    "PASS actual renderer: narrow/disabled, instruction strip removed, scoped edit/delete, one-click send, no-image label and typed refusal",
  );
} finally {
  await browser.close();
}
