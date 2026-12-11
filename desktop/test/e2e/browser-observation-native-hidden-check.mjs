// Real Electron and production main-process browser code, with a hidden
// fixture window and ephemeral profile. Optional public Qt cases use no login.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { copyFile, mkdir, mkdtemp, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "esbuild";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "hidden-browser-"),
);
try {
  const script = path.join(slot, "main.cjs");
  await mkdir(path.join(slot, "renderer"));
  // This fixture uses the same built files as the installable Desktop package.
  const manifest = JSON.parse(await readFile("package.json", "utf8"));
  for (const asset of [
    "renderer/browser-annotation-editor.html",
    "browser-annotation-preload.cjs",
  ]) {
    assert(
      manifest.build.files.includes("dist/" + asset),
      "missing packaged annotation asset: " + asset,
    );
    await copyFile("dist/" + asset, path.join(slot, asset));
  }
  await build({
    stdin: {
      resolveDir: process.cwd(),
      sourcefile: "hidden-browser-entry.ts",
      loader: "ts",
      contents: `
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { app, BrowserWindow, nativeImage } from "electron";
import { BrowserPreviews } from "./src/main/browser-preview.ts";
import {annotationEditorBounds} from "./src/main/browser-annotation-editor.ts";
import { DesktopTaskSource } from "./src/main/desktop-task-source.ts";
import { agentOpenAddress } from "./src/main/browser-preview-url.ts";
import { runBrowserProgram } from "./src/main/browser-control-dom.ts";
app.setPath("userData", process.env.CLEW_FIXTURE_DATA);
app.dock?.hide();
const controls = async (previews, owner, url) => {
  const address = agentOpenAddress(url);
  assert(address);
  const grant = previews.control.reserveOpen("c", "manual", turn, address.url);
  assert(!("problem" in grant), JSON.stringify(grant));
  return previews.openForTask(owner, 1, address, grant, () => true);
};
const turn = { thread: "test", session: "writer", turn: 1 };
let next = 0;
function request(p, action) {
  const id = ++next;
  return Promise.race([new Promise(resolve => {
    p.control.observe("c", { kind: "event", seq: id, event: {
      ...turn, type: "desktop_browser_request", task_input_id: "manual",
      request_id: id, call: id, action, expires_at_ms: Date.now() + 4000,
    } }, async (_id, value) => resolve(value));
  }), new Promise((_, reject) => {
    setTimeout(() => reject(Error("no browser reply")), 4100).unref();
  })]);
}
function begin(p) {
  assert(p.control.beginTurn(new DesktopTaskSource("c", "p", "s", "manual", "test"), []));
  p.control.observe("c", { kind: "event", seq: 1, event: {
    ...turn, type: "turn_started", task_input_id: "manual",
  } }, async () => {});
}
const target = (p, id) => {
  const entry = p.agentTargets(1, "p", "s").find(t => t.tab === id);
  assert(entry, "the native hidden fixture guest must be eligible for observation");
  return entry;
};
async function ready(p, id) {
  for (let i = 0; i < 240; i++) {
    const state = p.workspaceState(1,"p","s",id);
    if (state?.problem) throw Error(JSON.stringify(state));
    if (!state?.loading && p.agentTargets(1,"p","s").some(t => t.tab === id)) return;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  throw Error("no settled native guest");
}
const actual = (t) => t.contents.executeJavaScript(
  "JSON.stringify({ y: scrollY, hash: location.hash, url:location.href, title:document.title, height: innerHeight })"
).then(JSON.parse);
let release, hit;
let requests = 0;
const served = new Promise(resolve => hit = resolve);
const room = createServer(async (req, res) => {
  requests++;
  if (req.url === "/loading") {
    hit();
    await new Promise(resolve => release = resolve);
  }
  if (req.url === "/slow-navigation")
    await new Promise(resolve => setTimeout(resolve, 3000));
  if (req.url === "/cross-origin") {
    res.writeHead(302, {location:"http://localhost:" + room.address().port + "/another"});
    return res.end();
  }
  if (req.url === "/annotation" || req.url === "/annotation-sensitive") {
    res.setHeader("content-type", "text/html");
    return res.end('<!doctype html><style>button{width:200px;height:80px}</style><button id="pick" onclick="window.pageClicks=(window.pageClicks||0)+1">Pick me</button>'
      +(req.url.endsWith("sensitive")?'<input type="password" id="sensitive" value="NeverCapture">':""));
  }
  if (req.url === "/bound-next") {
    res.setHeader("content-type", "text/html");
    return res.end('<!doctype html><title>Bound next title</title><p id="chapter">Bound next document</p><a href="#details">More details</a><div style="height:1500px"></div><h2 id="details">Details heading</h2>');
  }
  if (req.url === "/private") res.setHeader("set-cookie", "test-fixture=yes; HttpOnly");
  if (req.url === "/not-html") {
    res.setHeader("content-type", "text/plain");
    return res.end("Public text fixture");
  }
  res.setHeader("content-type", "text/html");
  res.end("<!doctype html><style>p{height:24px}</style><h1>Top</h1>" +
          Array.from({length:3100}, (_, i) => "<p>Long row "+i+"</p>").join("") +
          '<h2 id="deep-anchor">Deep nearby anchor</h2><p><a href="#top">Return link</a></p>' +
          '<div style="height:1200px"></div>');
});
void (async () => {
await app.whenReady();
const win = new BrowserWindow({show:false, width:1000, height:800});
try {
  await new Promise(resolve => room.listen(0, "127.0.0.1", resolve));
  const local = "http://127.0.0.1:" + room.address().port;
  const p = new BrowserPreviews(() => "en");
  begin(p);
  const during = controls(p, win, local + "/loading");
  await served;
  assert.deepEqual(await request(p, {action:"observe"}), {
    status:"busy", reason:"page_opening", retry_after_ms:300,
  });
  release();
  const loaded = await during;
  assert(loaded && !loaded.reused);
  await ready(p, loaded.id);
  const initial = await request(p, {action:"observe",tab:loaded.id});
  assert(initial.visible?.includes("Top"), JSON.stringify(initial));
  const count = requests;
  const anchor = await controls(p, win, local + "/loading#deep-anchor");
  assert(anchor && anchor.reused && anchor.id === loaded.id, JSON.stringify(anchor));
  assert.equal(requests, count, "reuse must not make another network request");
  const deep = await request(p, {action:"observe",tab:loaded.id});
  const deepActual = await actual(target(p, loaded.id));
  assert.equal(deep.viewport.hash, "#deep-anchor");
  assert.equal(deep.viewport.scroll_y, Math.round(deepActual.y));
  assert(deepActual.y > 10_000);
  assert(deep.visible.includes("Deep nearby anchor"), JSON.stringify(deep));
  assert(JSON.stringify(deep).length < 12 * 1024);
  console.log("PASS native hidden fixture: loading reason, 3100-row deep anchor, identical tab and no extra network");
  const guestBefore = target(p, loaded.id).contents.id;
  const navigate = (url, tab = loaded.id) => request(p, {action:"navigate", tab, url});
  assert.equal((await navigate(local + "/bound-next", "wrong-tab")).status, "observe_first");
  assert.deepEqual(await navigate(local + "/admin?token=secret"), {
    status:"navigation_ineligible", tab: loaded.id, started:false,
  });
  assert.equal((await navigate(local.replace("127.0.0.1", "localhost") + "/bound-next")).status, "navigation_ineligible");
  assert.equal(requests, count);
  const moved = await navigate(local + "/bound-next");
  assert.deepEqual(moved, {
    status:"navigation_ready", tab:loaded.id, started:true, observation_required:true,
  });
  assert.equal(requests, count + 1);
  await ready(p, loaded.id);
  assert.equal((await request(p, {action:"scroll",direction:"down"})).status, "observe_first");
  assert.equal(target(p, loaded.id).contents.id, guestBefore);
  assert.equal((await request(p, {action:"list"})).tabs.length, 1);
  const arrived = await actual(target(p, loaded.id));
  assert.equal(arrived.url, local + "/bound-next");
  assert.equal(arrived.title, "Bound next title");
  await request(p, {action:"observe",tab:loaded.id});
  assert.deepEqual(await navigate(local + "/bound-next"), {
    status:"navigation_ready", tab:loaded.id, started:false,
  });
  assert.equal(requests, count + 1);
  assert.equal((await request(p, {action:"refresh"})).status, "refresh_ready");
  await ready(p, loaded.id);
  assert.equal(requests, count + 2);
  const readNext = await request(p, {action:"observe",tab:loaded.id});
  assert(readNext.visible.includes("Bound next document"), JSON.stringify(readNext));
  const chapter = await navigate(local + "/bound-next#chapter");
  assert.equal(chapter.status, "navigation_ready", JSON.stringify(chapter));
  assert.equal(requests, count + 2);
  const readChapter = await request(p, {action:"observe",tab:loaded.id});
  const link = readChapter.controls.find(c => c.label === "More details");
  assert(link, JSON.stringify(readChapter));
  assert.equal((await request(p, {action:"click",reference:link.reference})).status, "action_issued");
  assert.equal((await actual(target(p, loaded.id))).hash, "#details");
  const separate = await controls(p, win, local + "/separate");
  assert(separate && separate.id !== loaded.id && !separate.reused);
  await ready(p, separate.id);
  assert.equal((await request(p, {action:"list"})).tabs.length, 2);
  await request(p, {action:"observe",tab:loaded.id});
  assert.equal((await navigate(local + "/bound-next", separate.id)).status, "observe_first");
  assert.equal((await actual(target(p, separate.id))).url, local + "/separate");
  await request(p, {action:"observe",tab:separate.id});
  const beforeRedirect = requests;
  const redirected = await navigate(local + "/cross-origin", separate.id);
  assert.notEqual(redirected.status, "navigation_ready", JSON.stringify(redirected));
  assert.equal(requests, beforeRedirect + 1, "must not reach the other origin");
  p.close(1, separate.id);
  await request(p, {action:"observe",tab:loaded.id});
  const incomplete = await navigate(local + "/slow-navigation");
  assert.equal(incomplete.status, "action_outcome_unknown", JSON.stringify(incomplete));
  assert.equal(incomplete.started, true);
  p.close(1, loaded.id);
  assert.equal((await navigate(local + "/bound-next")).status, "observe_first");
  console.log("PASS native hidden bound navigation, ready URL and title, same guest/count, same-document anchor, ordinary click, open, wrong-tab/cross-origin/timeout");
  // Readback safety cases below get a fresh independent target.
  const resumed = await controls(p, win, local + "/safe-final");
  assert(resumed);
  await ready(p, resumed.id);
  const oldTarget = target(p, resumed.id);
  const oversized = win.contentView.children[0];
  oversized.setBounds({x:0,y:0,width:2000,height:1000});
  assert.deepEqual(await oldTarget.captureViewport(() => true), {
    status:"capture_ineligible", reason:"viewport_bounds_exceeded",
  });
  p.close(1, resumed.id);
  p.control.reset();
  for (const [suffix, reason] of [
    ["/private","private_traffic"],
    ["/not-html","non_html_or_unverified_document"],
  ]) {
    const q = new BrowserPreviews();
    begin(q);
    const opened = await controls(q, win, local + suffix);
    await ready(q, opened.id);
    assert.equal(target(q, opened.id).captureCurrent(), reason);
    q.close(1, opened.id);
    q.control.reset();
  }
  console.log("PASS native hidden fixture: private traffic, unverified MIME and oversized viewport refusal");
  const compact={x:20,y:30,width:190,height:240};
  const placed=annotationEditorBounds(compact,{x:150,y:115,width:39,height:24},1);
  assert(placed && placed.x>=compact.x && placed.y>=compact.y &&
    placed.x+placed.width<=compact.x+compact.width &&
    placed.y+placed.height<=compact.y+compact.height);
  assert.equal(annotationEditorBounds({...compact,width:100},{x:20,y:20,width:50,height:20},1),undefined);
  const annotations = new BrowserPreviews();
  const nativeVisible = win.isVisible;
  const nativeSend = win.webContents.send;
  const events = [];
  // Emulate the owner visibility admission in an otherwise genuinely hidden
  // Electron window. Pixels/DOM/Guest are real; no OS input or focus is used.
  win.isVisible = () => true;
  win.webContents.send = (channel, event) => {
    if (channel === "cba:browser-preview-event") events.push(event);
  };
  try {
    for (const sensitive of [false,true]) {
      const tab = annotations.open(win,1,"p","s");
      await annotations.navigate(1,tab.id,"address",local+(sensitive?"/annotation-sensitive":"/annotation"));
      await ready(annotations,tab.id);
      annotations.present(1,tab.id,{x:0,y:0,width:640,height:480},true);
      const picked = target(annotations,tab.id);
      picked.contents.setBackgroundThrottling(false);
      assert.equal(picked.captureSource(null),false,"test started from a user-opened guest");
      assert.deepEqual(annotations.annotation(1,tab.id,"start",1),{ok:true});
      const prevented = [];
      const hit = (type,x,y)=>{
        const event={preventDefault(){prevented.push(type);}};
        picked.contents.emit("before-mouse-event",event,{type,button:"left",x,y});
      };
      const background = async (x,y) => {
        for(let i=0;i<250;i++) {
          const surface=win.contentView.children.find(view=>view.webContents?.getURL().endsWith("browser-annotation-editor.html")&&view.getVisible());
          if(surface) { await surface.webContents.executeJavaScript("document.body.dispatchEvent(new MouseEvent('click',{bubbles:true,clientX:"+x+",clientY:"+y+"}))"); return; }
          await new Promise(resolve=>setTimeout(resolve,10));
        }
        throw Error("annotation surface was not presented");
      };
      if (!sensitive) {
        annotations.present(1,tab.id,{x:0,y:0,width:110,height:480},true);
        hit("mouseDown",50,40);
        hit("mouseUp",50,40);
        await background(50,40);
        for (let i=0;i<200&&!events.some(e=>e.id===tab.id&&e.reason==="viewport_too_small");i++)
          await new Promise(r=>setTimeout(r,10));
        const refusal=events.findIndex(e=>e.id===tab.id&&e.reason==="viewport_too_small");
        assert(refusal>=0);
        events.splice(refusal,1);
        annotations.present(1,tab.id,{x:0,y:0,width:640,height:480},true);
        assert.deepEqual(annotations.annotation(1,tab.id,"start",1),{ok:true});
        prevented.length=0;
      }
      hit("mouseMove",50,40);
      hit("mouseDown",50,40);
      hit("mouseUp",50,40);
      assert.deepEqual(prevented,["mouseMove","mouseDown","mouseUp"]);
      await background(50,40);
      const editorView=async () => {
        for(let i=0;i<250;i++){
          const editor=win.contentView.children.find(view=>view.webContents?.getURL().endsWith("browser-annotation-editor.html")&&view.getVisible());
          if(editor && await editor.webContents.executeJavaScript("!document.querySelector('#editor').hidden")) return editor;
          await new Promise(resolve=>setTimeout(resolve,10));
        }
        throw Error("annotation editor was not presented");
      };
      const editor=await editorView();
      assert.deepEqual(win.contentView.children[0].getBounds(),{x:0,y:0,width:640,height:480});
      assert.equal(editor.getBounds().width,640,"trusted transparent surface matches Guest bounds");
      const card=await editor.webContents.executeJavaScript("(()=>{const r=document.querySelector('#editor').getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height}})()");
      assert(card.width<=320 && card.x>=0 && card.y>=0 && card.x+card.width<=640 && card.y+card.height<=480,"compact editor stays inside trusted surface");
      assert(!events.some(e=>e.id===tab.id&&e.kind==="annotation-pick"),"draft is not delivered before confirming");
      if(!sensitive && process.env.CLEW_QA_ANNOTATION_ARTIFACTS) {
        editor.webContents.setBackgroundThrottling(false);
        await new Promise(resolve=>setTimeout(resolve,60));
        const view = await picked.contents.capturePage(undefined,{stayHidden:true});
        const note = await editor.webContents.capturePage(undefined,{stayHidden:true});
        const base = process.env.CLEW_QA_ANNOTATION_ARTIFACTS;
        assert(!view.isEmpty()&&!note.isEmpty());
        await writeFile(base+"/guest.png",view.toPNG());
        await writeFile(base+"/editor.png",note.toPNG());
        await writeFile(base+"/anchor-layout.json",JSON.stringify({guest:win.contentView.children[0].getBounds(),editor:editor.getBounds()}));
      }
      const save = (view,value)=>view.webContents.executeJavaScript(
        "const field=document.querySelector('textarea');field.value="+JSON.stringify(value)+";field.dispatchEvent(new Event('input'));document.querySelector('#submit').click();"
      );
      await save(editor,"First note");
      for (let i=0;i<200&&!events.some(event=>event.id===tab.id&&event.kind==="annotation-pick");i++)
        await new Promise(resolve=>setTimeout(resolve,10));
      const selected = events.find(event=>event.id===tab.id&&event.kind==="annotation-pick")?.selection;
      assert(selected&&selected.anchor.id==="pick"&&selected.note==="First note",JSON.stringify(events));
      assert(events.filter(e=>e.id===tab.id&&e.kind==="annotation-drafts").at(-1)?.active,"saving keeps continuous annotation mode");
      annotations.annotation(1,tab.id,"stop");
      if(sensitive) {
        assert.equal(selected.imageUnavailable,true);
        assert(!JSON.stringify(selected).includes("NeverCapture"));
      } else {
        assert(selected.image&&!selected.imageUnavailable,"native PNG must have been captured");
        const bytes = Buffer.from(selected.image,"base64");
        assert(bytes.subarray(0,4).equals(Buffer.from([137,80,78,71])));
        const hasBlue = png => {
          const pixels = nativeImage.createFromBuffer(png).toBitmap();
          let count=0; // ClearType glyph edges may contain a handful of blue subpixels.
          for(let i=0;i+3<pixels.length;i+=4)
            if(pixels[i]>205 && pixels[i+1]>95 && pixels[i+1]<176 && pixels[i+2]>18 && pixels[i+2]<75 && ++count>80) return true;
          return false;
        };
        assert(hasBlue(bytes), "native pixels include the selection outline");
        await picked.contents.executeJavaScript("new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))");
        const ordinary = await picked.captureViewport(()=>true);
        assert.equal(ordinary.status,"captured");
        assert(!hasBlue(Buffer.from(ordinary.capturePng,"base64")), "ordinary pixels after exit have no annotation outline");
      }
      assert.deepEqual(annotations.annotation(1,tab.id,"edit",1,"First note"),{ok:true});
      const revising=await editorView();
      const text = await revising.webContents.executeJavaScript("document.querySelector('textarea').value");
      assert.equal(text,"First note");
      await save(revising,"Updated note");
      for(let i=0;i<50&&!events.some(e=>e.selection?.note==="Updated note");i++) await new Promise(resolve=>setTimeout(resolve,10));
      assert(events.some(e=>e.selection?.note==="Updated note"));
      assert.deepEqual(annotations.annotation(1,tab.id,"remove",1),{ok:true});
      assert.equal(annotations.annotation(1,tab.id,"edit",1).ok,false);
      const released = prevented.length;
      hit("mouseDown",50,40);
      assert.equal(prevented.length,released,"pointer suppression was released");
      assert.equal(annotations.annotation(1,tab.id,"start",2).ok,true);
      const escaped=[];
      picked.contents.emit("before-input-event",{preventDefault:()=>escaped.push(1)},{type:"keyDown",key:"Escape"});
      assert.deepEqual(escaped,[1]);
      const afterEscape = prevented.length;
      hit("mouseDown",50,40);
      assert.equal(prevented.length,afterEscape,"Esc released pointer suppression");
      assert.equal(annotations.annotation(1,tab.id,"start",3).ok,true);
      await annotations.navigate(1,tab.id,"reload");
      assert(events.some(event=>event.id===tab.id&&event.kind==="annotation"&&event.reset));
      annotations.close(1,tab.id);
    }
    const privateTab=annotations.open(win,1,"p","s");
    await annotations.navigate(1,privateTab.id,"address",local+"/private");
    await ready(annotations,privateTab.id);
    const small={x:0,y:0,width:245,height:210};
    annotations.present(1,privateTab.id,small,true);
    assert.deepEqual(annotations.annotation(1,privateTab.id,"start",1),{ok:false,reason:"private_traffic"});
    annotations.present(1,privateTab.id,null,true);
    assert.deepEqual(annotations.annotation(1,privateTab.id,"start",1),{ok:false,reason:"not_presented"});
    annotations.close(1,privateTab.id);
  } finally {
    win.isVisible = nativeVisible;
    win.webContents.send = nativeSend;
  }
  assert.equal(win.isVisible(),false);
  console.log("PASS hidden native annotation: trusted full-viewport surface with compact anchored card, no Guest movement, real marked pixels, continuous save/edit/delete, narrow bounds, sensitive no-image and typed refusal, Esc/reload cleanup");
  if (process.env.CLEW_QA_LIVE_QT === "1") {
    for (const name of ["qscrollarea", "qscreen"]) {
      const q = new BrowserPreviews(() => "en");
      begin(q);
      const url = "https://doc.qt.io/qt-6/" + name + ".html";
      const got = await controls(q, win, url);
      assert(got && !got.state.problem, JSON.stringify(got));
      await ready(q, got.id);
      const t = target(q, got.id);
      const before = await request(q, {action:"observe",tab:got.id});
      const beforeActual = await actual(t);
      const clickAnchor = "#widgetResizable-prop";
      if (name === "qscrollarea") {
        const linkAtView = async () => {
          for (let i = 0; i < 4; i++) {
            const view = await request(q, {action:"observe",tab:got.id});
            const link = view.controls.find(c => c.role === "link" && c.label === "widgetResizable");
            if (link) return link;
            await request(q, {action:"scroll",direction:"down"});
          }
        };
        const link = await linkAtView();
        assert(link, "widgetResizable anchor link was not found after scrolling");
        const result = await request(q, {action:"click",reference:link.reference});
        assert.equal(result.status,"action_issued");
      } else {
        const result = await request(q, {action:"scroll",direction:"down"});
        assert.equal(result.status,"action_issued");
      }
      const afterActual = await actual(t);
      const after = await request(q, {action:"observe",tab:got.id});
      assert(afterActual.y > beforeActual.y, JSON.stringify({name,beforeActual,afterActual}));
      assert.equal(after.viewport.scroll_y, afterActual.y);
      if (name === "qscrollarea") {
        assert.equal(afterActual.hash, clickAnchor);
        assert.equal(after.viewport.hash, clickAnchor);
      }
      assert(after.visible.length + after.controls.length > 0, JSON.stringify(after));
      const capture = t.captureCurrent();
      let domRule;
      if (!capture) {
        domRule = await runBrowserProgram(t.contents, {
          kind:"check", token:"fixture-probe", origin:t.origin, zone:t.zone,
          referenceStart:1, action:{action:"screenshot"}, visible:false,
        });
        if (domRule.status === "ready")
          await runBrowserProgram(t.contents, {kind:"clear",token:"fixture-probe"});
      }
      console.log("PASS native hidden Qt", JSON.stringify({
        title:name, from:beforeActual.y, to:afterActual.y, hash:afterActual.hash,
        snippets:after.visible.slice(0,3), controls:after.controls.length,
        captureMainReason:capture, captureDOM:domRule,
      }));
      q.close(1, got.id);
      q.control.reset();
    }
  }
  win.destroy();
  room.close();
  app.exit(0);
} catch (e) {
  console.error(e);
  win.destroy();
  room.closeAllConnections();
  room.close();
  app.exit(1);
}
})().catch(e => { console.error(e); app.exit(1); });
`,
    },
    outfile: script,
    format: "cjs",
    bundle: true,
    platform: "node",
    external: ["electron"],
  });
  const executable = createRequire(import.meta.url)("electron");
  const child = spawn(executable, [script], {
    stdio: "inherit",
    env: {
      PATH: process.env.PATH,
      ...(process.env.SystemRoot ? { SystemRoot: process.env.SystemRoot } : {}),
      HOME: slot,
      USERPROFILE: slot,
      TMPDIR: slot,
      CLEW_FIXTURE_DATA: path.join(slot, "profile"),
      CLEW_QA_LIVE_QT: process.env.CLEW_QA_LIVE_QT,
      CLEW_QA_ANNOTATION_ARTIFACTS: process.env.CLEW_QA_ANNOTATION_ARTIFACTS,
    },
  });
  const deadline = setTimeout(() => child.kill(), 90_000);
  try {
    assert.equal(
      await new Promise((resolve, reject) => {
        child.on("error", reject);
        child.on("exit", resolve);
      }),
      0,
    );
  } finally {
    clearTimeout(deadline);
  }
} finally {
  await rm(slot, { recursive: true, force: true });
}
