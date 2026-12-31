// Real production component + CSS, isolated synthetic host, no model/network/data.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdtemp, readFile, rm, mkdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../../", import.meta.url));
const temporary = await mkdtemp(path.join(tmpdir(), "clew-memory-ui-"));
const output = path.join(temporary, "app.js");
await build({
  stdin: {
    contents: `import React from 'react';import{createRoot}from'react-dom/client';import{MemorySettings}from'./src/renderer/MemorySettings';import{applyLanguage}from'./src/renderer/i18n';import './src/renderer/styles/index.css';
const root=createRoot(document.getElementById('root'));const files={A:'A private note',B:'B private note',C:'C private note'};let release;window.writes=[];window.clew={projectMemory:async(id,r)=>{if(id==='A'&&r.op==='list'&&!window.released)await new Promise(resolve=>release=resolve);if(r.op==='list')return{enabled:true,directory:'/isolated/'+id,files:[{name:'MEMORY.md',version:'1',bytes:files[id].length}],notices:[]};if(r.op==='read')return{content:files[id],version:'1',exists:true,nextOffset:null};if(r.op==='write'){window.writes.push({id,...r});files[id]=r.content;return{saved:true,version:'1',indexWarning:window.indexWarning?'memory_invalid_utf8':null}}if(r.op==='delete'){window.writes.push({id,...r});return{deleted:r.name,indexWarning:'memory_invalid_utf8'}}if(r.op==='preview_promote')return{target:id+'/AGENTS.md',content:'Existing rule\\n'+files[id],version:'preview'};if(r.op==='confirm_promote'){window.writes.push({id,...r});return{saved:true}}if(r.op==='set_enabled')return{enabled:r.enabled,files:[{name:'MEMORY.md',version:'1',bytes:1}],notices:[]};if(r.op==='search')return{matches:[{name:'MEMORY.md',line:1,text:files[id]}]};return{};}};window.show=(id,locale='en')=>{applyLanguage({preference:locale,locale,version:'1',writable:true,source:'test'});root.render(<MemorySettings key={id} project={{id,path:'/isolated/'+id,name:id}}/>)};window.releaseA=()=>{window.released=true;release?.()};window.show('A');`,
    resolveDir: desktop,
    loader: "tsx",
  },
  outfile: output,
  bundle: true,
  format: "iife",
  jsx: "automatic",
  plugins: [rendererStyles()],
});
const server = createServer(async (req, res) => {
  try {
    if (req.url === "/app.js") {
      res.setHeader("Content-Type", "text/javascript");
      res.end(await readFile(output));
    } else if (req.url === "/app.css") {
      res.setHeader("Content-Type", "text/css");
      res.end(await readFile(path.join(temporary, "app.css")));
    } else {
      res.setHeader("Content-Type", "text/html");
      res.end(
        '<html><head><link rel="stylesheet" href="/app.css"></head><body><main id="root" style="max-width:900px;margin:30px auto"></main><script src="/app.js"></script></body></html>',
      );
    }
  } catch (e) {
    res.statusCode = 500;
    res.end(String(e));
  }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const browser = await chromium.launch({
  headless: true,
  executablePath:
    process.env.CLEW_QA_BROWSER_EXECUTABLE ||
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
});
const errors = [];
try {
  const page = await browser.newPage({
    viewport: { width: 1200, height: 1000 },
  });
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  await page.getByRole("heading", { name: "Project memory · A" }).waitFor();
  await page.evaluate(() => window.show("B"));
  await page.getByLabel("Edit project memory").waitFor();
  await page.waitForFunction(
    () => document.querySelector("textarea")?.value === "B private note",
  );
  await page.evaluate(() => window.releaseA());
  await page.waitForTimeout(100);
  assert.equal(
    await page.getByLabel("Edit project memory").inputValue(),
    "B private note",
  );
  await page.getByLabel("Edit project memory").fill("B updated note");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page.waitForFunction(() => window.writes.length === 1);
  assert.equal(await page.evaluate(() => window.writes[0].id), "B");
  await page
    .getByRole("button", { name: "Preview promotion to AGENTS.md" })
    .click();
  await page.getByLabel("AGENTS.md write preview").waitFor();
  assert.match(
    await page.getByLabel("AGENTS.md write preview").inputValue(),
    /Existing rule\nB updated note/,
  );
  assert.equal(await page.evaluate(() => window.writes.length), 1);
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  assert.equal(await page.evaluate(() => window.writes.length), 1);
  await page.evaluate(() => (window.indexWarning = true));
  await page.getByLabel("Edit project memory").fill("B corrected note");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page
    .getByText("Topic saved, but the index was not updated. Repair MEMORY.md.")
    .waitFor();
  await page.getByRole("button", { name: "Delete file", exact: true }).click();
  await page
    .getByText(
      "Topic deleted, but the index was not updated. Repair MEMORY.md.",
    )
    .waitFor();
  await page.getByRole("button", { name: "Disable auto memory" }).click();
  await page.getByRole("button", { name: "Enable auto memory" }).waitFor();
  await page.evaluate(() => window.show("C", "zh-Hant"));
  await page.getByRole("heading", { name: "工作區記憶 · C" }).waitFor();
  await page.evaluate(() => window.show("B", "zh-Hans"));
  await page.getByRole("heading", { name: "工作区记忆 · B" }).waitFor();
  if (process.env.CLEW_MEMORY_EVIDENCE) {
    await mkdir(process.env.CLEW_MEMORY_EVIDENCE, { recursive: true });
    await page.screenshot({
      path: path.join(process.env.CLEW_MEMORY_EVIDENCE, "desktop-memory.png"),
      fullPage: true,
    });
    await writeFile(
      path.join(process.env.CLEW_MEMORY_EVIDENCE, "desktop-ui.json"),
      JSON.stringify(
        {
          checks: [
            "slow A / fast B isolation",
            "B-only save",
            "promotion preview/cancel no write",
            "toggle",
            "partial index save/delete feedback",
            "en/zh-Hant/zh-Hans production component",
          ],
          errors,
        },
        null,
        2,
      ),
    );
  }
  assert.deepEqual(errors, []);
  console.log(
    "PASS project memory UI: isolation, save, preview/cancel, toggle, three locales, partial index feedback; 0 pageerror",
  );
} finally {
  await browser.close();
  await new Promise((r) => server.close(r));
  await rm(temporary, { recursive: true, force: true });
}
