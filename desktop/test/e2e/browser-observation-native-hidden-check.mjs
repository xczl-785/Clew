// Real Electron and production main-process browser code, with a hidden
// fixture window and ephemeral profile. Optional public Qt cases use no login.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "esbuild";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "hidden-browser-"),
);
try {
  const script = path.join(slot, "main.cjs");
  await build({
    stdin: {
      resolveDir: process.cwd(),
      sourcefile: "hidden-browser-entry.ts",
      loader: "ts",
      contents: `
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { app, BrowserWindow } from "electron";
import { BrowserPreviews } from "./src/main/browser-preview.ts";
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
  assert.equal(deep.viewport.scroll_y, deepActual.y);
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
        const result = await request(q, {action:"click",reference:link.referenceerence});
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
