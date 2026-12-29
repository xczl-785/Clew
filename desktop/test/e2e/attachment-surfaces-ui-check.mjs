// Isolated actual-component browser check. No legacy business CSS, user profile,
// model calls, real history or sidecar. Set CLEW_QA_TMPDIR and browser explicitly.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../../", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR || ""));
assert(process.env.CLEW_QA_BROWSER_EXECUTABLE);
const work = path.join(
  process.env.CLEW_QA_TMPDIR,
  "attachment-surfaces-ui-build",
);
await mkdir(work, { recursive: true });
const fixture = `
import React,{useState,useRef} from 'react';
import {createRoot} from 'react-dom/client';
import {ImageDraftStrip,HistoryImages} from './src/renderer/ImageAttachments';
import {BrowserAnnotationAttachment} from './src/renderer/BrowserAnnotationAttachment';
import {useBrowserAnnotation} from './src/renderer/BrowserAnnotation';
import {useNativeWorkspaceViewport} from './src/renderer/native-workspace-viewport';
import {Button,Textarea} from './src/renderer/ui';
import './src/renderer/styles/index.css';
const refs=[{id:'wide',width:960,height:640,mime:'image/png',byte_len:100},{id:'tall',width:640,height:1700,mime:'image/png',byte_len:200},{id:'missing',width:640,height:640,mime:'image/png',byte_len:100}];
const drafts=[{id:'prepared',name:'fixture.png',status:'ready',image:{ref:refs[0],key:'key',preview:window.pictures.wide}},{id:'prep',name:'preparing.png',status:'preparing'},{id:'bad',name:'bad.png',status:'failed',error:'图片未能准备，原草稿仍在。'}];
const notes=[{key:'a',available:true,draft:{number:1,note:'修改标题',anchor:{tag:'H2',text:'测试标题'}}},{key:'b',available:false,draft:{number:2,note:'旧页面',imageUnavailable:true,anchor:{tag:'P',text:'测试段落'}}}];
function App(){
 const [rows,setRows]=useState(drafts),[annotations,setAnnotations]=useState(notes);
 const composer=useRef(null), native=useRef(null);
 useNativeWorkspaceViewport(native,true,'test',async(bounds)=>{window.presented.push(bounds)},()=>{window.events.push('viewport error')});
 const browser=useBrowserAnnotation('browser',true,{bind:id=>window.events.push('bind:'+id),finish:()=>window.events.push('finish')});
 const reattach=async(id)=>{window.events.push('reattach:'+id);return new Promise(resolve=>{window.finishAttach=resolve;})};
 return <main className="conversation box-border min-h-screen bg-canvas p-4 font-sans text-primary">
 <div className="right-workspace"><div ref={native} className="h-16 w-32 bg-surface">native fixture</div></div>
 {browser.pickButton}{browser.panel}
 <HistoryImages project="p" thread="t" images={refs} reattach={reattach} focusComposer={()=>composer.current.focus()}/>
 <ImageDraftStrip rows={rows} remove={id=>setRows(old=>old.filter(r=>r.id!==id))}/>
 <div className="mt-16 flex gap-2"><BrowserAnnotationAttachment rows={annotations} disabled={false} edit={row=>window.events.push('edit:'+row.key)} remove={row=>{window.events.push('remove:'+row.key);setAnnotations(old=>old.filter(r=>r.key!==row.key));}} detach={()=>{window.events.push('detach');setAnnotations([]);}}/><Button onClick={()=>{setAnnotations(notes)}}>恢复夹具批注</Button></div>
 <Textarea className="box-border" ref={composer} data-testid="composer" defaultValue="输入草稿保持不变"/>
 </main>
}
createRoot(document.getElementById('root')).render(<App/>);
`;
await build({
  absWorkingDir: desktop,
  stdin: { contents: fixture, resolveDir: desktop, loader: "tsx" },
  bundle: true,
  format: "iife",
  platform: "browser",
  jsx: "automatic",
  outfile: path.join(work, "app.js"),
  plugins: [
    {
      name: "no-legacy-css",
      setup(b) {
        b.onLoad({ filter: /\.css$/ }, (args) =>
          args.path.includes("/src/renderer/") &&
          !args.path.includes("/src/renderer/styles/")
            ? { contents: "", loader: "css" }
            : undefined,
        );
      },
    },
    rendererStyles(),
  ],
});
const server = createServer(async (req, res) => {
  try {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(
        '<!doctype html><html data-theme="light"><head><meta charset="utf-8"><link rel="stylesheet" href="/app.css"></head><body style="margin:0"><div id="root"></div><script src="/app.js"></script></body></html>',
      );
    } else {
      res.setHeader(
        "Content-Type",
        req.url.endsWith(".css") ? "text/css" : "text/javascript",
      );
      res.end(await readFile(path.join(work, req.url.slice(1))));
    }
  } catch {
    res.statusCode = 404;
    res.end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE,
});
const checks = [];
try {
  const page = await browser.newPage({
    viewport: { width: 1000, height: 800 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript(() => {
    window.events = [];
    window.presented = [];
    const canvas = document.createElement("canvas");
    const picture = (width, height) => {
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#b9cddc";
      ctx.fillRect(0, 0, width, height);
      ctx.fillStyle = "#344a60";
      ctx.fillRect(width * 0.1, height * 0.1, width * 0.8, height * 0.35);
      ctx.fillStyle = "#d8bc87";
      ctx.fillRect(width * 0.1, height * 0.55, width * 0.8, height * 0.35);
      return canvas.toDataURL("image/png");
    };
    window.pictures = { wide: picture(960, 640), tall: picture(640, 1700) };
    window.clew = {
      attachmentThumbnail: async (_p, _t, id) => {
        if (id === "missing") throw Error("missing");
        return { preview: window.pictures[id] };
      },
      attachmentPreview: async (_p, _t, id) => {
        if (id === "missing") throw Error("missing");
        return { preview: window.pictures[id] };
      },
      browserAnnotation: async (id, action) => {
        window.events.push(action);
        if (action === "start")
          window.emit({ id, kind: "annotation", active: true });
        if (action === "stop")
          window.emit({ id, kind: "annotation", active: false });
        return { ok: true };
      },
      onBrowserPreview: (callback) => {
        window.emit = callback;
        return () => {};
      },
    };
  });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  const checks = [];
  const pass = (s) => {
    checks.push(s);
    console.log("PASS " + s);
  };
  const by = (id) => page.getByTestId(id);
  const thumbs = by("history-image");
  const viewer = by("history-image-viewer");
  const image = by("history-image-viewer-image");
  const composer = by("composer");
  const close = by("history-image-close");
  const evidence = path.join(
    process.env.CLEW_QA_TMPDIR,
    "attachment-surfaces-evidence",
  );
  await mkdir(evidence, { recursive: true });
  const waitImage = async (height) => {
    await image.waitFor();
    await page.waitForFunction((h) => {
      const img = document.querySelector(
        '[data-testid="history-image-viewer-image"]',
      );
      return img?.complete && img.naturalHeight === h;
    }, height);
  };
  await page.waitForFunction(() => window.presented.at(-1)?.width > 0);
  await thumbs.first().click();
  await waitImage(640);
  assert.equal(
    await viewer.getByRole("button", { name: "关闭图片", exact: true }).count(),
    1,
  );
  await page.waitForFunction(() => window.presented.at(-1) === null);
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "history-image-close",
  );
  for (let i = 0; i < 9; i++) {
    await page.keyboard.press("Tab");
    assert(await viewer.evaluate((el) => el.contains(document.activeElement)));
  }
  await page.keyboard.press("ArrowRight");
  await waitImage(1700);
  await by("history-image-zoom-in").click();
  assert(
    await image.evaluate(
      (el) => el.height > el.closest(".history-image-stage").clientHeight,
    ),
  );
  await page.keyboard.press("ArrowLeft");
  await waitImage(640);
  await page.screenshot({ path: path.join(evidence, "gallery-light.png") });
  await page.keyboard.press("Escape");
  await viewer.waitFor({ state: "hidden" });
  await page.waitForFunction(() => window.presented.at(-1)?.width > 0);
  await page.waitForFunction(
    () =>
      document.activeElement ===
      document.querySelector('[data-testid="history-image"]'),
  );
  assert.equal(await composer.inputValue(), "输入草稿保持不变");
  pass(
    "gallery fit/zoom, arrows, trapped Tab, single close, Escape restores source and synthetic native view",
  );
  await thumbs.first().click();
  await waitImage(640);
  let box = await viewer.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(2, 2);
  await page.mouse.up();
  assert.equal(await viewer.isVisible(), true);
  await page.mouse.click(2, 2);
  await viewer.waitFor({ state: "hidden" });
  pass("inside press/outside release retained; complete backdrop click closes");
  await thumbs.first().click();
  await waitImage(640);
  await by("history-image-reattach").click();
  await page.waitForFunction(() => typeof window.finishAttach === "function");
  await page.evaluate(() => window.finishAttach(false));
  await viewer.getByText(/未能附加图片/).waitFor();
  assert.equal(await composer.inputValue(), "输入草稿保持不变");
  await by("history-image-reattach").click();
  await page.evaluate(() => window.finishAttach(true));
  await viewer.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "composer",
  );
  pass(
    "reattach failure stays open and preserves draft; success focuses composer",
  );
  await thumbs.first().click();
  await waitImage(640);
  await by("history-image-reattach").click();
  await close.click();
  await viewer.waitFor({ state: "hidden" });
  await page.evaluate(() => window.finishAttach(true));
  await page.waitForFunction(
    () =>
      document.activeElement ===
      document.querySelector('[data-testid="history-image"]'),
  );
  assert.equal(await composer.inputValue(), "输入草稿保持不变");
  pass("closed gallery ignores late successful async reattach focus");
  await thumbs.last().click();
  await viewer.getByText(/图片文件不可用/).waitFor();
  assert.equal(await by("history-image-reattach").isEnabled(), false);
  await close.click();
  await viewer.waitFor({ state: "hidden" });
  await page.getByText("图片未能准备，原草稿仍在。").waitFor();
  await page.getByRole("button", { name: "移除图片 3", exact: true }).click();
  assert.equal(await page.getByText("图片未能准备，原草稿仍在。").count(), 0);
  assert.equal(
    await by("composer-images").locator(".image-draft-tile").count(),
    2,
  );
  pass(
    "missing image is explicit, failed preparation removable without losing other drafts",
  );
  const chip = page.locator(".browser-annotation-chip");
  const panel = page.getByRole("group", { name: "待发送批注" });
  await chip.hover();
  await panel.waitFor();
  await panel.getByText("修改标题").hover();
  assert.equal(await panel.isVisible(), true);
  assert.equal(
    await panel.getByRole("button", { name: "编辑批注" }).last().isEnabled(),
    false,
  );
  await panel.getByRole("button", { name: "编辑批注" }).first().click();
  await panel.waitFor({ state: "hidden" });
  assert(await page.evaluate(() => window.events.includes("edit:a")));
  await chip.focus();
  await panel.waitFor();
  await page.keyboard.press("ArrowDown");
  assert.equal(
    await panel.evaluate((el) => el.contains(document.activeElement)),
    true,
  );
  await page.keyboard.press("Escape");
  await panel.waitFor({ state: "hidden" });
  assert.equal(
    await chip.evaluate((el) => el === document.activeElement),
    true,
  );
  await chip.hover();
  await panel.waitFor();
  await panel.getByRole("button", { name: "删除批注" }).last().click();
  await chip.filter({ hasText: "1 条注释" }).waitFor();
  assert(await page.evaluate(() => window.events.includes("remove:b")));
  await page
    .getByRole("button", { name: "移除批注附件，保留网页草稿" })
    .click();
  await chip.waitFor({ state: "hidden" });
  assert(await page.evaluate(() => window.events.includes("detach")));
  pass(
    "annotation hover/edit/remove/detach and unavailable edit; keyboard opens actions and Escape restores trigger",
  );
  await page.getByRole("button", { name: "询问 Clew" }).click();
  assert.equal(
    await page
      .getByRole("button", { name: "询问 Clew" })
      .getAttribute("aria-pressed"),
    "true",
  );
  await page.keyboard.press("Escape");
  assert.equal(
    await page
      .getByRole("button", { name: "询问 Clew" })
      .getAttribute("aria-pressed"),
    "false",
  );
  pass("annotation pick start and Escape stop through existing hook");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await thumbs.nth(1).click();
  await waitImage(1700);
  box = await viewer.boundingBox();
  assert(
    box.x >= 0 &&
      box.x + box.width <= 391 &&
      box.y >= 0 &&
      box.y + box.height <= 844,
  );
  await page.screenshot({ path: path.join(evidence, "gallery-dark-390.png") });
  await close.click();
  await viewer.waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "恢复夹具批注" }).click();
  await chip.hover();
  await panel.waitFor();
  box = await panel.boundingBox();
  assert(box.x >= 0 && box.x + box.width <= 391, JSON.stringify(box));
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
    true,
  );
  await page.screenshot({
    path: path.join(evidence, "annotations-dark-390.png"),
  });
  pass("390 dark gallery and annotation panel fit viewport without legacy CSS");
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ passed: checks.length, checks }));
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
