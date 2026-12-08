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
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "native-capture-"),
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
const outside = createServer((_req,res)=>{
  res.setHeader("Content-Type","text/html; charset=utf-8");
  res.end("<!doctype html><main>Separate synthetic local origin</main>");
});
let outsideURL;
const server = createServer((req,res)=>{
  hits.push([req.method,req.url]);
  if(req.url==="/leave-origin"){
    res.writeHead(302,{Location:outsideURL}).end();
    return;
  }
  if(req.url === "/cookie") res.setHeader("Set-Cookie","qa_session=synthetic; HttpOnly");
  res.setHeader("Content-Type","text/html; charset=utf-8");
  const bg = req.url === "/other" ? "rgb(0, 10, 220)" : "rgb(220, 10, 0)";
  const input = req.url === "/sensitive" ? '<input type="password" value="in-memory-fixture-only">' : '';
  res.end('<title>Fixture</title><style>html,body{margin:0;width:100%;height:100%;background:'+bg+'}</style><main>'+input+(req.url==="/plain" ? '<a href="/next-document">Next document</a>' : '')+'</main>');
});
let owner;
(async()=>{
  await app.whenReady();
  assert.equal(app.getPath("userData"),process.env.CLEW_QA_NATIVE_USER_DATA);
  await new Promise(r=>server.listen(0,"127.0.0.1",r));
  await new Promise(r=>outside.listen(0,"127.0.0.1",r));
  outsideURL="http://127.0.0.1:"+outside.address().port+"/";
  const origin="http://127.0.0.1:"+(server.address() as {port:number}).port;
  owner=new BrowserWindow({width:1050,height:750,show:true,backgroundColor:"#ffffff",webPreferences:{sandbox:true}});
  await owner.loadURL("data:text/html,WorkBench%20fixture%20NOT%20the%20guest");
  const p=new BrowserPreviews(), doc=1, project="qa", scope="original";
  const waitReady = async (id:string, suffix:string) => {
    for (let i=0; i<100; i++) {
      const state=p.workspaceState(doc,project,scope,id);
      if (state?.url===origin+suffix && !state.loading) return;
      await new Promise(r=>setTimeout(r,20));
    }
    throw Error("Native page not ready: "+suffix);
  };
  const makeManual = async (suffix:string) => {
    const t=p.open(owner,doc,project,scope);
    await p.navigate(doc,t.id,"address",origin+suffix);
    await waitReady(t.id,suffix);
    return t;
  };
  const target = (tab:string) =>
    p.agentTargets(doc,project,scope).find(t=>t.tab===tab)!;
  const prior=await makeManual("/prior"), other=await makeManual("/other");
  const post=await makeManual("/post");
  // A real prior POST to a synthetic inert endpoint: refresh must not repeat it.
  await target(post.id).contents.loadURL(origin+"/post", {postData:[{type:"rawData",bytes:Buffer.from("qa=synthetic")}]});
  const reveal = (tab:string) =>
    p.present(doc,tab,{x:500,y:60,width:480,height:550},false);
  reveal(other.id);
  assert(target(other.id).visible());

  let id=0, number=0;
  async function task(run) {
    const connection="task-"+(++number), input="input-"+number;
    const turn={thread:"t",session:"s",turn:number};
    const base={...turn,task_input_id:input};
    assert(p.control.beginTurn(new DesktopTaskSource(connection,project,scope,input,"t"),p.agentTargets(doc,project,scope)));
    const request = async (action:Record<string,unknown>) => {
      const current=++id;
      const timeout = setTimeout(()=>{throw Error("No native reply: "+JSON.stringify(action));},4500);
      try {
        return await new Promise<{receipt:Record<string,unknown>,png?:string}>(resolve=>p.control.observe(connection,{kind:"event",seq:current,event:{...base,type:"desktop_browser_request",request_id:current,call:current,expires_at_ms:Date.now()+3500,action}},async (back,receipt,png)=>{
          assert.equal(back,current); resolve({receipt,png});
        }));
      } finally { clearTimeout(timeout); }
    };
    const open = async (suffix:string) => {
      const url=new URL(origin+suffix);
      const grant=p.control.reserveOpen(connection,input,turn,url);
      assert(!("problem" in grant),JSON.stringify(grant));
      const entry=await p.openForTask(owner,doc,{url,zone:"local"},grant,()=>true);
      assert(entry && "id" in entry,JSON.stringify(entry));
      await waitReady(entry.id,suffix);
      return entry;
    };
    const observe = async (tab:string, label=tab) => {
      // The host can release asynchronous HTML navigation after its open
      // receipt. A received ready state and tool ownership are separate.
      for(let i=0;i<30;i++) {
        const answer=await request({action:"observe",tab});
        if(answer.receipt.status==="observed") return answer.receipt;
        if(!["busy","unknown_tab"].includes(String(answer.receipt.status)))
          assert.equal(answer.receipt.status,"observed",label);
        await new Promise(r=>setTimeout(r,10));
      }
      throw Error("Guest did not become observable: "+label);
    };
    try { return await run({open,observe,request}); }
    finally { p.control.cancelConnection(connection); }
  }
  async function waitPaint(tab:string) {
    for (let i=0;i<40;i++) {
      try { if(!(await target(tab).contents.capturePage(undefined,{stayHidden:true})).isEmpty()) return; }
      catch(e) { if(i===39) throw e; }
      await new Promise(r=>setTimeout(r,25));
    }
    throw Error("Native guest did not paint: "+tab);
  }
  const primary=await task(async ({open, observe, request})=>{
    const fresh=await open("/plain");
    assert.equal(fresh.reused,false);
    await observe(fresh.id);
    const hidden=await request({action:"screenshot"});
    assert.equal(hidden.receipt.status,"capture_not_presented");
    assert.equal(hidden.png,undefined);
    assert(target(other.id).visible() && !target(fresh.id).visible());
    reveal(fresh.id);
    await waitPaint(fresh.id);
    const result=await request({action:"screenshot"});
    assert.equal(result.receipt.status,"captured");
    assert(result.png && !JSON.stringify(result.receipt).includes("iVBOR"));
    const image=nativeImage.createFromBuffer(Buffer.from(result.png,"base64"));
    const size=image.getSize();
    assert(!image.isEmpty() && size.width>0 && size.height>0 && Math.max(size.width,size.height)<=1024);
    assert(Math.abs(size.width/size.height - 480/550)<0.005,"viewport aspect changed");
    const rgba=image.toBitmap();
    const mid=4*(Math.floor(size.height/2)*size.width+Math.floor(size.width/2));
    // Red guest vs blue adjacent guest and white host proves capture scope.
    assert(rgba[mid+2] > 180 && rgba[mid] < 30 && rgba[mid+1] < 40, "not target red pixel: "+[...rgba.subarray(mid,mid+4)]);
    const refreshed=await request({action:"refresh"});
    assert.equal(refreshed.receipt.status,"refresh_ready");
    await observe(fresh.id,"new document after trusted refresh");
    await waitPaint(fresh.id);
    assert.equal((await request({action:"screenshot"})).receipt.status,"captured");
    const afterRefresh=await observe(fresh.id);
    const link=afterRefresh.controls.find(x=>x.label==="Next document");
    assert(link);
    await request({action:"click",reference:link.reference});
    await waitReady(fresh.id,"/next-document");
    await observe(fresh.id,"ordinary same-origin next document");
    await waitPaint(fresh.id);
    assert.equal((await request({action:"screenshot"})).receipt.status,"captured");
    return fresh.id;
  });

  await task(async ({open,observe,request})=>{
    for (const [suffix,tab] of [["/next-document",primary],["/prior",prior.id]]) {
      const reused=await open(suffix);
      assert(reused.reused && reused.id===tab);
      reveal(tab);
      await observe(tab);
      const blocked=await request({action:"screenshot"});
      assert.equal(blocked.receipt.status,"capture_source_ineligible");
      assert.equal(blocked.png,undefined);
    }
    for (const [suffix,expected] of [["/sensitive","restricted_page"],["/cookie","capture_ineligible"]]) {
      const page=await open(suffix);
      reveal(page.id);
      await observe(page.id);
      const blocked=await request({action:"screenshot"});
      assert.equal(blocked.receipt.status,expected);
      assert.equal(blocked.png,undefined);
    }
    const manuallyChanged=await open("/before-manual");
    await p.navigate(doc,manuallyChanged.id,"address",origin+"/after-manual");
    await waitReady(manuallyChanged.id,"/after-manual");
    reveal(manuallyChanged.id);
    // Reuse the actual manually navigated tab, without adopting its source.
    assert.equal((await open("/after-manual")).id,manuallyChanged.id);
    await observe(manuallyChanged.id);
    const changed=await request({action:"screenshot"});
    assert.equal(changed.receipt.status,"capture_source_ineligible");
    assert.equal(changed.png,undefined);
    await observe(post.id);
    const notGet=await request({action:"refresh"});
    assert.equal(notGet.receipt.status,"refresh_ineligible");
    assert.equal(notGet.receipt.started,false);
  });
  await task(async ({open,observe,request})=>{
    const page=await open("/boundary");
    const wc=target(page.id).contents;
    // Ordinary browsing when no Agent lease is held can leave the page's
    // origin. It must not restore the prior capture fact on return.
    await wc.loadURL(origin+"/leave-origin");
    assert.equal(wc.getURL(),outsideURL);
    await wc.loadURL(origin+"/boundary");
    await waitReady(page.id,"/boundary");
    reveal(page.id);
    await observe(page.id);
    const returned=await request({action:"screenshot"});
    assert.equal(returned.receipt.status,"capture_source_ineligible");
    assert.equal(returned.png,undefined);
  });
  await task(async ({open,observe,request})=>{
    for (const route of ["/preview?theme=dark","/docs/settings"]) {
      const page=await open(route);
      reveal(page.id);
      await observe(page.id);
      const refresh=await request({action:"refresh"});
      assert.equal(refresh.receipt.status,"refresh_ineligible");
      assert.equal(refresh.receipt.started,false);
      const captured=await request({action:"screenshot"});
      assert.equal(captured.receipt.status,"capture_source_ineligible");
      assert.equal(captured.png,undefined);
      assert.equal(hits.filter(([method,url])=>method==="GET"&&url===route).length,1);
    }
    console.log("PASS ordinary task-opened query/settings addresses can be observed but do not gain V3 refresh or screenshot eligibility");
  });
  assert.equal(hits.filter(([method,url])=>method==="POST"&&url==="/post").length,1);
  assert.equal(hits.filter(([method,url])=>method==="GET"&&url==="/post").length,1);
  console.log("PASS native current-task pixels without user address, matching after refresh and ordinary navigation; hidden/borrowed/manual/cookie/form/boundary-return refused, no POST refresh");
  p.drain();
})().catch(e=>{console.error(e);process.exitCode=1;}).finally(async()=>{
  owner?.destroy(); server.closeAllConnections(); outside.closeAllConnections(); await Promise.all([new Promise(r=>server.close(r)),new Promise(r=>outside.close(r))]); app.exit(process.exitCode??0);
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
        CLEW_QA_NATIVE_USER_DATA: path.join(slot, "app-state"),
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
