// Production BrowserPreviews in a real isolated Electron; no model or account.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { createServer as createHttpsServer } from "node:https";
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { app, BrowserWindow, session } from "electron";
import { BrowserPreviews } from "../../src/main/browser-preview";
import { DesktopTaskSource } from "../../src/main/desktop-task-source";
import { agentOpenAddress } from "../../src/main/browser-preview-url";

app.setPath("userData", process.env.CLEW_QA_NATIVE_USER_DATA!);
app.dock?.hide();
const proxyModes = new Map<Electron.Session, string>();
let appDnsCalls = 0;
const decisions: Array<{ url: string; type: string; cancel: boolean }> = [];
// Observe the production handler's answer, never replace the boundary with a stub.
app.on("session-created", (profile) => {
  const setProxy = profile.setProxy.bind(profile);
  profile.setProxy = (config) => {
    proxyModes.set(profile, config.mode!);
    return setProxy(config);
  };
  const resolveHost = profile.resolveHost.bind(profile);
  profile.resolveHost = (...args) => {
    appDnsCalls++;
    return resolveHost(...args);
  };
  const register = profile.webRequest.onBeforeRequest.bind(profile.webRequest);
  profile.webRequest.onBeforeRequest = ((listener: any) =>
    register((details, respond) =>
      listener(details, (answer: any) => {
        decisions.push({
          url: details.url,
          type: details.resourceType,
          cancel: answer.cancel === true,
        });
        respond(answer);
      }),
    )) as any;
});
const p = new BrowserPreviews();
const hits: string[] = [];
const sockets = new Set<any>();
let origin = "",
  other = "",
  owner: BrowserWindow;
let delayedRedirect: import("node:http").ServerResponse | undefined;
const tlsServer = createHttpsServer(
  {
    key: readFileSync(process.env.CLEW_QA_TLS_KEY!),
    cert: readFileSync(process.env.CLEW_QA_TLS_CERT!),
  },
  (_req, res) => {
    hits.push("invalid-cert-request");
    res.end("untrusted TLS");
  },
);
const server = createServer((req, res) => {
  hits.push(req.url!);
  if (req.url === "/redirect")
    return void res.writeHead(302, { location: "/page" }).end();
  if (req.url === "/cross-redirect")
    return void res.writeHead(302, { location: other + "/escaped" }).end();
  if (req.url === "/slow") {
    delayedRedirect = res;
    return;
  }
  if (req.url === "/download")
    return void res
      .writeHead(200, {
        "content-disposition": "attachment; filename=fixture.txt",
      })
      .end("not downloaded");
  if (req.url === "/auth")
    return void res
      .writeHead(401, { "www-authenticate": 'Basic realm="fixture"' })
      .end();
  res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
  res.end(
    `<title>Boundary fixture</title><main>Ordinary local developer page</main><button id="count" onclick="this.textContent=Number(this.textContent)+1">0</button><input id="note"><form><input type="password" value="synthetic-only"></form><div style="height:3000px"></div>`,
  );
});
server.on("upgrade", (req, socket) => {
  hits.push(req.url!);
  const accept = createHash("sha1")
    .update(
      req.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11",
    )
    .digest("base64");
  socket.write(
    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: " +
      accept +
      "\r\n\r\n",
  );
  sockets.add(socket);
  socket.on("close", () => sockets.delete(socket));
  socket.on("error", () => socket.destroy());
});
const otherServer = createServer((req, res) => {
  hits.push("other:" + req.url);
  res
    .writeHead(200, { "content-type": "text/html" })
    .end("<main>Other origin</main>");
});
const delay = (ms = 30) => new Promise((r) => setTimeout(r, ms));
async function until(fn: () => any, label: string, ms = 7000) {
  const end = Date.now() + ms;
  do {
    if (await fn()) return;
    await delay();
  } while (Date.now() < end);
  throw Error("Timed out: " + label);
}
const state = (id: string) => p.workspaceState(1, "p", "s", id)!;
const wc = (id: string) =>
  (p as any).tabs.get(id).guest.view.webContents as Electron.WebContents;
async function ready(id: string) {
  await until(
    () => !state(id).loading && !!state(id).url,
    "ready " + id,
    20000,
  );
  assert.equal(state(id).problem, undefined, JSON.stringify(state(id)));
}
async function manual(url: string) {
  const t = p.open(owner, 1, "p", "s");
  await p.navigate(1, t.id, "address", url);
  await ready(t.id);
  return t.id;
}
const turn = { thread: "thread", session: "writer", turn: 1 };
let seq = 0;
const statuses: any[] = [];
function begin() {
  assert(
    p.control.beginTurn(
      new DesktopTaskSource("c", "p", "s", "manual", "thread"),
      p.agentTargets(1, "p", "s"),
    ),
  );
  p.control.observe(
    "c",
    {
      kind: "event",
      seq: ++seq,
      event: { ...turn, type: "turn_started", task_input_id: "manual" },
    },
    async () => {},
  );
}
function request(action: any) {
  const id = ++seq;
  return new Promise<any>((resolve) =>
    p.control.observe(
      "c",
      {
        kind: "event",
        seq: id,
        event: {
          ...turn,
          type: "desktop_browser_request",
          task_input_id: "manual",
          request_id: id,
          call: id,
          action,
          expires_at_ms: Date.now() + 4000,
        },
      },
      async (_id, outcome) => resolve(outcome),
    ),
  );
}
async function agentOpen(url: string) {
  const address = agentOpenAddress(url)!;
  assert(address);
  const grant = p.control.reserveOpen("c", "manual", turn, address.url);
  if ("problem" in grant) return grant;
  return p.openForTask(owner, 1, address, grant, () => true);
}
function mark(name: string) {
  console.log("PASS " + name);
}
(async () => {
  await app.whenReady();
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  await new Promise<void>((r) => otherServer.listen(0, "127.0.0.1", r));
  await new Promise<void>((r) => tlsServer.listen(0, "127.0.0.1", r));
  origin = "http://127.0.0.1:" + (server.address() as any).port;
  other = "http://127.0.0.1:" + (otherServer.address() as any).port;
  owner = new BrowserWindow({ show: false, webPreferences: { sandbox: true } });
  p.control.setStatusListener((s) => statuses.push(s));
  console.log(
    "VERSIONS " +
      JSON.stringify({
        platform: process.platform,
        arch: process.arch,
        electron: process.versions.electron,
        chrome: process.versions.chrome,
      }),
  );
  const a = await manual(origin + "/page");
  const b = await manual(origin.replace("127.0.0.1", "localhost") + "/page");
  for (const id of [a, b]) {
    assert.equal(proxyModes.get(wc(id).session), "direct");
    assert.equal(
      await wc(id).executeJavaScript(
        `document.getElementById('count').click();document.getElementById('count').textContent`,
      ),
      "1",
    );
    assert.equal(
      await wc(id).executeJavaScript(
        `typeof require+'/'+typeof window.clew+'/'+typeof process`,
      ),
      "undefined/undefined/undefined",
    );
    await wc(id).executeJavaScript(
      `history.pushState({},'', '/spa?theme=dark'); true`,
    );
    assert.equal(new URL(wc(id).getURL()).pathname, "/spa");
    const host = new URL(wc(id).getURL()).host;
    assert.equal(
      await wc(id).executeJavaScript(
        `new Promise(resolve=>{const s=new WebSocket('ws://${host}/hmr');s.onopen=()=>{window.hmr=s;resolve(true)};s.onerror=()=>resolve(false)})`,
      ),
      true,
    );
  }
  mark(
    "127.0.0.1/localhost: native page interaction, SPA, HMR WS, no Node/workbench bridge",
  );
  assert.notEqual(wc(a).session, wc(b).session);
  assert.notEqual(wc(a).session, session.defaultSession);
  await wc(a).executeJavaScript(
    `localStorage.setItem('synthetic','only-a'); document.cookie='fixture=only-a'; document.getElementById('note').value='keep my form'; scrollTo(0,600); true`,
  );
  const same = await manual(origin + "/page");
  assert.equal(
    await wc(same).executeJavaScript(`localStorage.getItem('synthetic')`),
    null,
  );
  assert.equal(
    (await wc(same).session.cookies.get({ name: "fixture" })).length,
    0,
  );
  assert.equal(
    (await session.defaultSession.cookies.get({ name: "fixture" })).length,
    0,
  );
  mark(
    "same-origin tabs and workbench have independent cookie/localStorage sessions",
  );
  await p.navigate(1, b, "address", origin + "/redirect");
  await ready(b);
  assert.equal(wc(b).getURL(), origin + "/page");
  await wc(b).executeJavaScript(
    `location.href=${JSON.stringify(other + "/manual-other")};true`,
  );
  await until(
    () => wc(b).getURL() === other + "/manual-other",
    "manual same-zone cross-origin",
  );
  mark(
    "manual normal redirect and same-zone cross-origin navigation remain allowed",
  );
  await p.navigate(1, b, "address", origin + "/auth");
  await until(() => state(b).problem === "authentication", "HTTP auth denied");
  mark("browser HTTP authentication denied in native login handler");
  const badTls = p.open(owner, 1, "p", "s");
  await p.navigate(
    1,
    badTls.id,
    "address",
    "https://127.0.0.1:" + (tlsServer.address() as any).port + "/",
  );
  await until(
    () => state(badTls.id).problem === "certificate",
    "untrusted certificate rejected",
  );
  assert(!hits.includes("invalid-cert-request"));
  await p.navigate(1, b, "address", origin + "/download");
  await until(() => state(b).problem === "download", "download denied");
  await wc(a).executeJavaScript(`window.open('/popup');true`);
  await until(() => state(a).problem === "popup", "popup denied");
  assert(!hits.includes("/popup"));
  // Reload is a user command; prepare the retained form again for Stop.
  await p.navigate(1, a, "reload", undefined);
  await ready(a);
  await wc(a).executeJavaScript(
    `document.getElementById('note').value='keep my form';scrollTo(0,600);true`,
  );
  await wc(a).executeJavaScript(
    `new Promise(resolve=>{window.hmr=new WebSocket('ws://'+location.host+'/hmr');hmr.onopen=()=>resolve(true)})`,
  );
  mark(
    "Chromium rejects untrusted TLS; main process denies download and popup",
  );
  begin();
  const observed = await request({ action: "observe", tab: a });
  assert.equal(observed.status, "observed", JSON.stringify(observed));
  assert(
    !JSON.stringify(observed).includes("synthetic-only"),
    "password form data must not reach Agent observation",
  );
  const before = await wc(a).executeJavaScript(
    `[document.getElementById('note').value,scrollY,hmr.readyState]`,
  );
  const token = statuses.findLast(Boolean).stopToken;
  p.stopControl(token);
  assert.deepEqual(
    await wc(a).executeJavaScript(
      `[document.getElementById('note').value,scrollY,hmr.readyState]`,
    ),
    before,
  );
  assert.equal(wc(a).isDestroyed(), false);
  assert.equal(
    (await request({ action: "observe", tab: a })).status,
    "browser_stopped",
  );
  assert.deepEqual(await agentOpen(origin + "/after-stop"), {
    problem: "browser_stopped",
  });
  assert(!hits.includes("/after-stop"));
  mark(
    "Stop revokes actions/direct opens without destroying manual form, scroll, or HMR connection",
  );
  p.control.reset();
  begin();
  const opened = await agentOpen(origin + "/agent-fresh");
  assert(opened && "id" in opened);
  assert.equal(opened.reused, false);
  await ready(opened.id);
  await wc(opened.id).executeJavaScript(
    `location.href=${JSON.stringify(origin + "/redirect")};true`,
  );
  await until(
    () =>
      wc(opened.id).getURL() === origin + "/page" && !state(opened.id).loading,
    "Agent same-origin redirect",
  );
  assert.equal(state(opened.id).problem, undefined);
  // No observe/lease yet. Automatic redirects must still obey the initial origin.
  await wc(opened.id).executeJavaScript(
    `location.href=${JSON.stringify(origin + "/cross-redirect")};true`,
  );
  await delay(500);
  assert(
    !hits.includes("other:/escaped"),
    "agent-opened page escaped its initial origin after initial load, before observe",
  );
  assert.equal(new URL(wc(opened.id).getURL()).origin, origin);
  assert(
    decisions.some((d) => d.url === other + "/escaped" && d.cancel) ||
      state(opened.id).problem === "controlBoundary",
  );
  mark(
    "Agent-created guest stays origin-pinned after initial load before observe",
  );
  // Explicit manual navigation adopts the same Guest, rather than destroying its state.
  const openedNative = wc(opened.id).id;
  await p.navigate(1, opened.id, "address", other + "/manual-takeover");
  await ready(opened.id);
  assert.equal(wc(opened.id).id, openedNative);
  await wc(opened.id).executeJavaScript(
    `location.href=${JSON.stringify(origin + "/manual-return")};true`,
  );
  await until(
    () => wc(opened.id).getURL() === origin + "/manual-return",
    "manual takeover released pin",
  );
  mark(
    "explicit address takeover releases Agent pin; same Guest and ordinary same-zone redirects remain usable",
  );
  // Finishing or stopping the owner task returns ordinary page navigation to
  // the user; neither an address-bar roundtrip nor reload is required.
  for (const ending of ["completed", "stopped"] as const) {
    for (const observeFirst of [false, true]) {
      p.control.reset();
      begin();
      const released = await agentOpen(origin + "/owner-" + ending);
      assert(released && "id" in released);
      await ready(released.id);
      if (observeFirst)
        assert.equal(
          (await request({ action: "observe", tab: released.id })).status,
          "observed",
        );
      const retained = wc(released.id).id;
      if (ending === "stopped")
        p.stopControl(statuses.findLast(Boolean).stopToken);
      else
        p.control.observe(
          "c",
          {
            kind: "event",
            seq: ++seq,
            event: {
              ...turn,
              type: "turn_result",
              task_input_id: "manual",
              outcome: "completed",
            },
          },
          async () => {},
        );
      const destination = other + `/after-${ending}-${observeFirst}`;
      await wc(released.id).executeJavaScript(
        `const link=document.createElement('a');link.href=${JSON.stringify(destination)};link.textContent='Reference';document.body.append(link);link.click();true`,
      );
      await until(
        () =>
          wc(released.id).getURL() === destination &&
          !state(released.id).loading,
        `${ending} releases origin pin (observed=${observeFirst})`,
      );
      assert.equal(state(released.id).problem, undefined);
      assert.equal(wc(released.id).id, retained);
      assert(hits.includes(`other:/after-${ending}-${observeFirst}`));
    }
  }
  mark(
    "task completion and Stop release initial/observed page pins for ordinary same-zone links, preserving Guest",
  );
  p.control.reset();
  begin();
  const slow = await agentOpen(origin + "/slow");
  assert(slow && "id" in slow);
  await until(() => hits.includes("/slow"), "slow GET dispatched");
  p.stopControl(statuses.findLast(Boolean).stopToken);
  delayedRedirect
    ?.writeHead(302, { location: other + "/after-stop-redirect" })
    .end();
  await delay(300);
  assert(!hits.includes("other:/after-stop-redirect"));
  await until(() => !state(slow.id).loading, "opening stopped");
  assert.equal(wc(slow.id).isDestroyed(), false);
  assert.equal(
    (await agentOpen(origin + "/after-slow-stop"))?.problem,
    "browser_stopped",
  );
  mark(
    "Stop cancels an in-flight direct open and forbids continuation without closing guest",
  );
  if (process.env.CLEW_BROWSER_TEST_PUBLIC === "1") {
    p.control.reset();
    const pub = await manual("https://www.iana.org/domains/");
    assert.equal(proxyModes.get(wc(pub).session), "system");
    assert.match(
      await wc(pub).executeJavaScript("document.title"),
      /Domain Name/,
    );
    const publicNative = wc(pub).id;
    await wc(pub).executeJavaScript(
      `location.href='https://www.rfc-editor.org/';true`,
    );
    await until(
      () =>
        wc(pub).getURL() === "https://www.rfc-editor.org/" &&
        !state(pub).loading,
      "manual public cross-origin",
      20000,
    );
    assert.equal(wc(pub).id, publicNative);
    // RFC Editor permits this cross-origin stylesheet; IANA's own CSP does not.
    assert.equal(
      await wc(pub).executeJavaScript(
        `new Promise(resolve=>{const css=document.createElement('link');css.rel='stylesheet';css.href='https://cdn.jsdelivr.net/npm/normalize.css@8.0.1/normalize.css';css.onload=()=>resolve(true);css.onerror=()=>resolve(false);document.head.append(css)})`,
      ),
      true,
    );
    const denied = [
      origin + "/public-denied",
      "https://127.0.0.1:1/public-denied",
      "https://192.168.1.1/public-denied",
      "https://169.254.169.254/public-denied",
      "https://preview-private.local/public-denied",
    ];
    for (const url of denied) {
      assert.equal(
        await wc(pub).executeJavaScript(
          `fetch(${JSON.stringify(url)},{mode:'no-cors'}).then(()=>false,()=>true)`,
        ),
        true,
      );
    }
    assert(!hits.includes("/public-denied"));
    const privateSocket = "wss://preview-private.local/private-socket";
    assert.equal(
      await wc(pub).executeJavaScript(
        `new Promise(resolve=>{const s=new WebSocket(${JSON.stringify(privateSocket)});s.onopen=()=>{s.close();resolve(false)};s.onerror=()=>resolve(true)})`,
      ),
      true,
    );
    for (const url of denied.slice(1)) {
      assert(
        decisions.some((d) => d.url === url && d.cancel),
        "URL-level restriction: " + url,
      );
    }
    assert(
      decisions.some(
        (d) => d.url === privateSocket && d.type === "webSocket" && d.cancel,
      ),
      "WSS local-domain refusal",
    );
    assert(
      decisions.some(
        (d) => d.url.startsWith("https://cdn.jsdelivr.net/") && !d.cancel,
      ),
    );
    // Public WSS is admitted by the production gate; network/upstream success
    // is separately observable and can vary. No messages are sent.
    const socket = "wss://echo.websocket.org/";
    const publicWss = await wc(pub).executeJavaScript(
      `new Promise(resolve=>{const s=new WebSocket(${JSON.stringify(socket)}); const done=value=>{clearTimeout(timer);s.close();resolve(value)};const timer=setTimeout(()=>done(false),5000);s.onopen=()=>done(true);s.onerror=()=>done(false)})`,
    );
    assert(
      decisions.some(
        (d) => d.url === socket && d.type === "webSocket" && !d.cancel,
      ),
      "public WSS admitted",
    );
    console.log("PUBLIC_WSS_UPSTREAM_CONNECTED " + publicWss);
    assert.equal(appDnsCalls, 0, "Clew must not pre-resolve request domains");
    const native = wc(pub).id;
    await wc(pub).executeJavaScript(
      `location.href=${JSON.stringify(origin + "/public-nav-denied")};true`,
    );
    await delay(400);
    assert(!hits.includes("/public-nav-denied"));
    assert.equal(wc(pub).id, native);
    const publicContents = wc(pub);
    const publicProfile = publicContents.session;
    // Only a trusted explicit address submission crosses zones. It must
    // allocate a clean direct Guest, not reuse system routing or state.
    await p.navigate(1, pub, "address", origin + "/page");
    await ready(pub);
    assert.notEqual(wc(pub).session, publicProfile);
    assert.equal(proxyModes.get(wc(pub).session), "direct");
    await until(() => publicContents.isDestroyed(), "public guest released");
    mark(
      "explicit public-to-local address replaces partition and restores direct routing",
    );
    mark(
      "default public HTTPS + same-zone cross-origin + public CDN/WSS admission; literal private/loopback/local-domain refusal, zero app DNS lookups",
    );
  }
  assert.equal(appDnsCalls, 0);
  assert.equal(owner.isVisible(), false);
})()
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  })
  .finally(async () => {
    p.drain();
    owner?.destroy();
    for (const s of sockets) s.destroy();
    server.closeAllConnections();
    otherServer.closeAllConnections();
    tlsServer.closeAllConnections();
    await Promise.all([
      new Promise<void>((r) => server.close(() => r())),
      new Promise<void>((r) => otherServer.close(() => r())),
      new Promise<void>((r) => tlsServer.close(() => r())),
    ]);
    app.exit(process.exitCode ?? 0);
  });
