// Run the same BrowserPreviews and BrowserControl in an isolated real Electron
// main. The private reply callback is the capture test seam (no provider key).
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CBA_QA_TMPDIR, "native-capture-"),
);
const entry = path.join(slot, "capture.cjs");
try {
  await build({
    stdin: {
      loader: "ts",
      resolveDir: desktop,
      contents: `
import { app, BrowserWindow, nativeImage } from "electron";
import { createServer } from "node:http";
import assert from "node:assert/strict";
import { BrowserPreviews } from "./src/main/browser-preview.ts";
import { DesktopTaskSource } from "./src/main/desktop-task-source.ts";

const hits = [];
const server = createServer((req,res)=>{
  hits.push([req.method,req.url]);
  if(req.url === "/cookie") res.setHeader("Set-Cookie","qa_session=synthetic; HttpOnly");
  res.setHeader("Content-Type","text/html; charset=utf-8");
  const bg = req.url === "/other" ? "rgb(0, 10, 220)" : "rgb(220, 10, 0)";
  const input = req.url === "/sensitive" ? '<input type="password" value="in-memory-fixture-only">' : '';
  res.end('<title>Fixture</title><style>html,body{margin:0;width:100%;height:100%;background:'+bg+'}</style><main>'+input+'</main>');
});
let owner;
(async()=>{
  await app.whenReady();
  assert.equal(app.getPath("userData"),process.env.CBA_QA_NATIVE_USER_DATA);
  await new Promise(r=>server.listen(0,"127.0.0.1",r));
  const origin="http://127.0.0.1:"+(server.address() as {port:number}).port;
  owner=new BrowserWindow({width:1050,height:750,show:true,backgroundColor:"#ffffff",webPreferences:{sandbox:true}});
  await owner.loadURL("data:text/html,WorkBench%20fixture%20NOT%20the%20guest");
  const p=new BrowserPreviews(), doc=1, project="qa", scope="original";
  const make = async (suffix:string) => {
    const t=p.open(owner,doc,project,scope);
    await p.navigate(doc,t.id,"address",origin+suffix);
    for (let i=0; i<100; i++) {
      const state=p.workspaceState(doc,project,scope,t.id);
      if (state?.url===origin+suffix && !state.loading) return t;
      await new Promise(r=>setTimeout(r,20));
    }
    throw Error("Native page not ready: "+suffix);

  };
  const primary=await make("/plain"), other=await make("/other");
  const sensitive=await make("/sensitive");
  const post=await make("/post");
  // A real prior POST to a synthetic inert endpoint: refresh must not repeat it.
  const postPage=p.agentTargets(doc,project,scope).find(t=>t.tab===post.id)!;
  await postPage.contents.loadURL(origin+"/post", {postData:[{type:"rawData",bytes:Buffer.from("qa=synthetic")}]});
  const cookie=await make("/cookie");
  p.present(doc,other.id,{x:500,y:60,width:480,height:550},false);
  assert(p.agentTargets(doc,project,scope).find(t=>t.tab===other.id)!.visible());
  assert(!p.agentTargets(doc,project,scope).find(t=>t.tab===primary.id)!.visible());

  let id=0, number=0;
  async function task(tab:string, named:boolean, action:string) {
    const connection="task-"+(++number), input="input-"+number;
    const base={thread:"t",session:"s",turn:number,task_input_id:input};
    assert(p.control.beginTurn(new DesktopTaskSource(connection,project,scope,input,"t"),p.agentTargets(doc,project,scope), named ? "Check "+origin : "Check the app"));
    const request = async (args:Record<string,unknown>) => {
      const current=++id;
      const timeout = setTimeout(()=>{throw Error("No native reply: "+JSON.stringify(args));},4500);
      try {
        return await new Promise<{receipt:Record<string,unknown>,png?:string}>(resolve=>p.control.observe(connection,{kind:"event",seq:current,event:{...base,type:"desktop_browser_request",request_id:current,call:current,expires_at_ms:Date.now()+3500,action:args}},async (back,receipt,png)=>{
          assert.equal(back,current); resolve({receipt,png});
        }));
      } finally { clearTimeout(timeout); }
    };
    try {
      const observed=await request({action:"observe",tab});
      assert.equal(observed.receipt.status,"observed");
      return await request({action});
    } finally { p.control.cancelConnection(connection); }
  }
  const unnamed=await task(primary.id,false,"screenshot");
  assert.equal(unnamed.receipt.status,"capture_origin_not_named"); assert.equal(unnamed.png,undefined);
  const hidden=await task(primary.id,true,"screenshot");
  assert.equal(hidden.receipt.status,"capture_not_presented"); assert.equal(hidden.png,undefined);
  assert(p.agentTargets(doc,project,scope).find(t=>t.tab===other.id)!.visible());
  p.present(doc,primary.id,{x:500,y:60,width:480,height:550},false);
  const isolatedTarget=p.agentTargets(doc,project,scope).find(t=>t.tab===primary.id)!;
  // Mounting a native child is asynchronous. Wait for its compositor surface,
  // not an assumed paint delay, and never capture the owner BrowserWindow.
  for (let i=0;i<40;i++) {
    try { if(!(await isolatedTarget.contents.capturePage(undefined,{stayHidden:true})).isEmpty()) break; }
    catch(e) { if(i===39) throw e; }
    await new Promise(r=>setTimeout(r,25));
  }
  const result=await task(primary.id,true,"screenshot");
  assert.equal(result.receipt.status,"captured"); assert(result.png);
  assert(!JSON.stringify(result.receipt).includes("iVBOR"));
  const image=nativeImage.createFromBuffer(Buffer.from(result.png,"base64"));
  const size=image.getSize();
  assert(!image.isEmpty() && size.width>0 && size.height>0 && Math.max(size.width,size.height)<=1024);
  assert(Math.abs(size.width/size.height - 480/550)<0.005,"viewport aspect changed");
  const rgba=image.toBitmap();
  const mid=4*(Math.floor(size.height/2)*size.width+Math.floor(size.width/2));
  // Native bitmap on current Mac/Windows is BGRA. Red guest vs blue adjacent
  // guest and white host makes the screenshot's ownership observable.
  assert(rgba[mid+2] > 180 && rgba[mid] < 30 && rgba[mid+1] < 40, "not target red pixel: "+[...rgba.subarray(mid,mid+4)]);
  assert(p.agentTargets(doc,project,scope).find(t=>t.tab===primary.id)!.visible());
  p.present(doc,sensitive.id,{x:500,y:60,width:480,height:550},false);
  const refused=await task(sensitive.id,true,"screenshot");
  assert.equal(refused.receipt.status,"restricted_page"); assert.equal(refused.png,undefined);
  p.present(doc,cookie.id,{x:500,y:60,width:480,height:550},false);
  const auth=await task(cookie.id,true,"screenshot");
  assert.equal(auth.receipt.status,"capture_ineligible"); assert.equal(auth.png,undefined);
  const notGet=await task(post.id,true,"refresh");
  assert.equal(notGet.receipt.status,"refresh_ineligible"); assert.equal(notGet.receipt.started,false);
  assert.equal(hits.filter(([method,url])=>method==="POST"&&url==="/post").length,1);
  assert.equal(hits.filter(([method,url])=>method==="GET"&&url==="/post").length,1);
  console.log("PASS exact native presented guest pixels, hidden refuses without switching, current user origin only, cookie/form rejection, no POST refresh");
  p.drain();
})().catch(e=>{console.error(e);process.exitCode=1;}).finally(async()=>{
  owner?.destroy(); server.closeAllConnections(); await new Promise(r=>server.close(r)); app.exit(process.exitCode??0);
});
`,
    },
    bundle: true,
    platform: "node",
    format: "cjs",
    external: ["electron"],
    outfile: entry,
  });
  const electron = createRequire(import.meta.url)("electron");
  const child = spawn(
    electron,
    [
      entry,
      "--user-data-dir=" + path.join(slot, "app-state"),
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    {
      env: {
        PATH: process.env.PATH,
        ...(process.env.SystemRoot
          ? { SystemRoot: process.env.SystemRoot }
          : {}),
        HOME: slot,
        USERPROFILE: slot,
        TMPDIR: slot,
        CBA_QA_NATIVE_USER_DATA: path.join(slot, "app-state"),
      },
      stdio: "inherit",
    },
  );
  const timer = setTimeout(() => child.kill(), 25000);
  try {
    const status = await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("exit", resolve);
    });
    assert.equal(status, 0);
  } finally {
    clearTimeout(timer);
  }
} finally {
  await rm(slot, { recursive: true, force: true });
}
