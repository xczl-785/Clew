// Real isolated Guest + trusted native surface, using only a hidden fixture window.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { copyFile, mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "esbuild";

const root = path.resolve("..", ".scratch");
await mkdir(root, { recursive: true });
const slot = await mkdtemp(path.join(root, "annotation-native-"));
assert(
  path.dirname(slot) === root &&
    path.basename(slot).startsWith("annotation-native-"),
);
try {
  await mkdir(path.join(slot, "renderer"));
  await copyFile(
    "dist/renderer/browser-annotation-editor.html",
    path.join(slot, "renderer/browser-annotation-editor.html"),
  );
  await copyFile(
    "dist/browser-annotation-preload.cjs",
    path.join(slot, "browser-annotation-preload.cjs"),
  );
  const script = path.join(slot, "main.cjs");
  await build({
    stdin: {
      resolveDir: process.cwd(),
      sourcefile: "annotation-native-entry.ts",
      loader: "ts",
      contents: `
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { app, BrowserWindow } from "electron";
import { BrowserPreviews } from "./src/main/browser-preview.ts";
(async () => {
app.setPath("userData", process.env.CLEW_ANNOTATION_FIXTURE_PROFILE);
app.dock?.hide();
const pause = () => new Promise(resolve => setTimeout(resolve, 20));
async function until(test, description) { for(let i=0;i<250;i++){const value=await test();if(value)return value;await pause();}throw Error(description); }
await app.whenReady();
const win = new BrowserWindow({show:false,width:800,height:640,webPreferences:{sandbox:true,contextIsolation:true,nodeIntegration:false}});
const p = new BrowserPreviews(), events = [];
const server = createServer((_req,res)=>{res.setHeader("content-type","text/html");res.end('<!doctype html><html><head><style>body{margin:0;background:white;height:1800px}button{position:absolute;top:30px;width:100px;height:40px}#first{left:30px}#second{left:230px}</style></head><body><button id="first">First</button><button id="second">Second</button><script>window.clicks=0;document.addEventListener("click",()=>window.clicks++)</script></body></html>');});
await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
win.isVisible=()=>true;
win.webContents.send=(channel,event)=>{if(channel==="cba:browser-preview-event")events.push(event)};
try {
  const tab=p.open(win,1,"p","s");
  await p.navigate(1,tab.id,"address","http://127.0.0.1:"+server.address().port);
  await until(()=>!p.workspaceState(1,"p","s",tab.id)?.loading&&p.agentTargets(1,"p","s").length,"guest ready");
  p.present(1,tab.id,{x:0,y:0,width:640,height:480},true);
  const guest=p.agentTargets(1,"p","s")[0].contents;
  guest.setBackgroundThrottling(false);
  const snapshot=()=>events.filter(e=>e.kind==="annotation-drafts").at(-1);
  const surface=()=>win.contentView.children.find(view=>view.webContents.getURL().endsWith("browser-annotation-editor.html")&&view.getVisible());
  const click=async(selector)=>{const view=await until(surface,"surface visible");await until(()=>view.webContents.executeJavaScript("(()=>{const el=document.querySelector("+JSON.stringify(selector)+");return !!el&&!el.disabled&&el.getClientRects().length>0})()"),"surface control ready "+selector);await view.webContents.executeJavaScript("document.querySelector("+JSON.stringify(selector)+").click()");};
  const background=async(x,y)=>{const view=await until(surface,"surface visible");const editing=!!snapshot()?.editing;await until(()=>view.webContents.executeJavaScript("document.querySelector('#editor').hidden=== "+!editing),"surface editor presentation matches native state");await view.webContents.executeJavaScript("document.body.dispatchEvent(new MouseEvent('click',{bubbles:true,clientX:"+x+",clientY:"+y+"}))");};
  const fill=async(value)=>{const view=await until(surface,"surface visible");await until(()=>view.webContents.executeJavaScript("!document.querySelector('#editor').hidden"),"surface editor ready for input");await view.webContents.executeJavaScript("(()=>{const el=document.querySelector('textarea');el.value="+JSON.stringify(value)+";el.dispatchEvent(new Event('input'))})()");};
  assert.deepEqual(p.annotation(1,tab.id,"start",1),{ok:true});
  await until(surface,"initial surface");
  await background(60,50);await until(()=>snapshot()?.editing,"new editor");
  await fill("First saved");await click("#submit");
  await until(()=>snapshot()?.drafts.length===1&&!snapshot().editing,"first saved");
  assert.equal(snapshot().active,true,"save continues picking");
  assert(snapshot().drafts[0].image,"real Guest capture accompanies saved note");
  await background(260,50);await until(()=>snapshot()?.editing,"second editor");
  await fill("Second saved");await click("#submit");await until(()=>snapshot()?.drafts.length===2&&!snapshot().editing,"second saved");
  await click('.mark[data-number="1"]');await until(()=>snapshot()?.editing,"saved note edit");
  await fill("Unsaved change");await background(500,200);await until(()=>!snapshot()?.editing,"outside cancelled");
  assert.equal(snapshot().drafts[0].note,"First saved");assert.equal(await guest.executeJavaScript("window.clicks"),0);
  const oldDraftRevision=snapshot().drafts[0].draftRevision;
  assert.equal(typeof oldDraftRevision,"string");
  await click('.mark[data-number="1"]');await until(()=>snapshot()?.editing,"same document revision edit");await fill("First updated");await click("#submit");await until(()=>snapshot()?.drafts[0]?.note==="First updated"&&!snapshot()?.editing,"same document updated");
  assert.notEqual(snapshot().drafts[0].draftRevision,oldDraftRevision);
  assert.deepEqual(p.annotation(1,tab.id,"remove",1,{documentRevision:snapshot().documentRevision,draftRevision:oldDraftRevision}),{ok:false,reason:"document_unverified"});
  assert.equal(snapshot().drafts[0].note,"First updated");
  await click("#finish");await until(()=>!surface(),"surface exited");
  assert(events.some(e=>e.kind==="annotation-finish"));assert.equal(snapshot().drafts.length,2);
  assert.deepEqual(p.annotation(1,tab.id,"edit",1),{ok:true});await until(()=>snapshot()?.editing,"composer edit");
  await fill("Paused editor input");
  p.present(1,tab.id,null,true);assert.equal(surface(),undefined);assert.equal(snapshot().available,true);
  p.present(1,tab.id,{x:0,y:0,width:400,height:330},true);await until(surface,"resumed surface");
  assert.equal(await surface().webContents.executeJavaScript("document.querySelector('textarea').value"),"Paused editor input");
  await click("#cancel");await until(()=>!surface(),"composer cancel restores normal mode");
  assert.equal(snapshot().drafts[0].note,"First updated");
  const epoch=snapshot().documentRevision;
  await p.navigate(1,tab.id,"reload");
  assert(events.some(e=>e.kind==="annotation-drafts"&&e.documentRevision===epoch&&!e.available),"reload invalidates old document epoch");
  await until(()=>!p.workspaceState(1,"p","s",tab.id)?.loading&&p.agentTargets(1,"p","s").length,"reloaded guest ready");
  p.present(1,tab.id,{x:0,y:0,width:640,height:480},true);
  assert.equal(p.annotation(1,tab.id,"start",1).ok,true);
  await background(60,50);await until(()=>snapshot()?.editing,"new epoch editor");await fill("New document note");await click("#submit");
  await until(()=>snapshot()?.drafts[0]?.note==="New document note"&&!snapshot()?.editing,"new epoch saved");
  assert.deepEqual(p.annotation(1,tab.id,"remove",1,{documentRevision:epoch}),{ok:false,reason:"document_unverified"});
  assert.deepEqual(p.annotation(1,tab.id,"edit",1,{documentRevision:epoch}),{ok:false,reason:"document_unverified"});
  assert.equal(snapshot().drafts[0].note,"New document note","late previous-epoch remove cannot touch reused number");
  const cleanupToken=snapshot().drafts[0].draftRevision;
  p.annotation(1,tab.id,"edit",1);await until(()=>snapshot()?.editing,"deferred cleanup editor");await fill("Saved after receipt");
  assert.equal(p.annotation(1,tab.id,"remove",1,{documentRevision:snapshot().documentRevision,draftRevision:cleanupToken}).ok,true);
  await click("#submit");await until(()=>!snapshot()?.editing,"deferred cleanup save");
  assert.equal(snapshot().drafts[0].note,"Saved after receipt","receipt cleanup cannot remove newer saved edit");
  const cancelledToken=snapshot().drafts[0].draftRevision;
  p.annotation(1,tab.id,"edit",1);await until(()=>snapshot()?.editing,"deferred cancel editor");await fill("Cancelled after receipt");
  assert.equal(p.annotation(1,tab.id,"remove",1,{documentRevision:snapshot().documentRevision,draftRevision:cancelledToken}).ok,true);
  await click("#cancel");await until(()=>!snapshot()?.editing,"deferred cleanup cancel");
  assert.equal(snapshot().drafts.length,0,"cancel releases receipt-cleaned old version without resurrection");
  assert.equal(p.annotation(1,tab.id,"start",1).ok,true);await until(()=>snapshot()?.active&&surface(),"pre-crash picking");
  await background(60,50);await until(()=>snapshot()?.editing,"pre-crash editor");await fill("Retained after surface failure");await click("#submit");
  await until(()=>snapshot()?.drafts.length===1&&!snapshot()?.editing,"pre-crash saved");
  surface().webContents.forcefullyCrashRenderer();
  await until(()=>!snapshot()?.active&&!surface(),"crashed trusted surface exits picking");
  assert.equal(snapshot().drafts[0].note,"Retained after surface failure");
  assert(events.some(e=>e.kind==="annotation-pick"&&e.reason==="editor_unavailable"));
  p.close(1,tab.id);
  console.log("PASS native annotation: trusted surface pick/save/multiple markers, real screenshot, outside cancellation, finish, paused typing, resize, composer mode restore, epoch invalidation");
  p.drain();win.destroy();server.closeAllConnections();server.close();app.exit(0);
} catch(error) { console.error(error);p.drain();win.destroy();server.closeAllConnections();server.close();app.exit(1); }
})().catch(error => { console.error(error); app.exit(1); });
`,
    },
    outfile: script,
    format: "cjs",
    bundle: true,
    platform: "node",
    external: ["electron"],
  });
  const child = spawn(createRequire(import.meta.url)("electron"), [script], {
    stdio: "inherit",
    env: {
      PATH: process.env.PATH,
      ...(process.env.SystemRoot ? { SystemRoot: process.env.SystemRoot } : {}),
      HOME: slot,
      USERPROFILE: slot,
      TMPDIR: slot,
      CLEW_ANNOTATION_FIXTURE_PROFILE: path.join(slot, "profile"),
    },
  });
  const timeout = setTimeout(() => child.kill(), 45_000);
  try {
    assert.equal(
      await new Promise((resolve, reject) => {
        child.on("error", reject);
        child.on("exit", resolve);
      }),
      0,
    );
  } finally {
    clearTimeout(timeout);
  }
} finally {
  await rm(slot, { recursive: true, force: true });
}
