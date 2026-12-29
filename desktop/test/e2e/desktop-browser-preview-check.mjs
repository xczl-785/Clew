// Real Electron native child views and a disposable local web app; no browser login or external server.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createServer as createTlsServer } from "node:https";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";
import { releaseSession, releaseState } from "./thread-menu.mjs";

assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Use an isolated test root",
);
const f = await newFixture();
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const packaged = process.env.CLEW_BROWSER_PACKAGED_EXECUTABLE;
const requests = [];
const server = createServer((req, res) => {
  const route = new URL(req.url, "http://localhost");
  requests.push(route.pathname);
  if (route.pathname === "/local-redirect") {
    res.writeHead(302, { location: "/two?via=redirect#readme" }).end();
    return;
  }
  if (route.pathname === "/outside-redirect") {
    res
      .writeHead(302, { location: "https://example.invalid/no-preview" })
      .end();
    return;
  }
  if (route.pathname === "/download") {
    res
      .writeHead(200, {
        "content-disposition": "attachment; filename=never-write.txt",
      })
      .end("blocked");
    return;
  }
  if (route.pathname === "/auth") {
    res
      .writeHead(401, { "www-authenticate": 'Basic realm="preview"' })
      .end("Unauthorized");
    return;
  }
  if (route.pathname === "/ping") {
    res.writeHead(200, { "content-type": "text/plain" }).end("local-only");
    return;
  }
  // Attempts to grant itself full screen must not undo the host's policy.
  res.writeHead(200, {
    "content-type": "text/html; charset=utf-8",
    "permissions-policy": "fullscreen=(self)",
  });
  res.end(`<!doctype html><title>Local preview fixture</title>
  <style>body{padding:14px;font:16px system-ui;background:#fafbfc;color:#192329} a{margin-right:8px} code{display:block;margin:14px 0}</style>
  <h1>Developer preview</h1><code id="location"></code>
  <button id="increment">Count 0</button> <input id="note" aria-label="Page note">
  <p><a id="two" href="/two">Go to 2</a><a id="anchor" href="#note">Anchor</a>
  <a id="outside" href="https://example.invalid/no-preview">Outside</a>
  <a id="popup" href="/popup" target="_blank">New window</a>
  <a id="download" href="/download" download>Download</a>
  <button id="fullscreen">Full screen</button><button id="history">History API</button>
  <div style="height:160vh"></div>
  <script>
  const $ = (id) => document.getElementById(id);
  $("location").textContent = location.pathname + location.search;
  $("increment").onclick = () => $("increment").textContent = "Count " + ++window.count;
  window.count = 0;
  $("history").onclick = () => history.pushState({}, "", "/two?via=history-api");
  $("fullscreen").onclick = () => document.body.requestFullscreen().then(() => window.full = "allowed", () => window.full = "denied");
  </script>`);
});
const sockets = new Set();
// Minimal one-way WebSocket HMR fixture; not a Clew server or app dependency.
server.on("upgrade", (request, socket) => {
  if (request.url !== "/hmr") return socket.destroy();
  const accept = createHash("sha1")
    .update(
      request.headers["sec-websocket-key"] +
        "258EAFA5-E914-47DA-95CA-C5AB0DC85B11",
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
const hmrMessage = (msg) => {
  const body = Buffer.from(msg);
  assert.equal(sockets.size, 1);
  for (const socket of sockets)
    socket.write(Buffer.concat([Buffer.from([0x81, body.length]), body]));
};
const listen = (server, port = 0) =>
  new Promise((resolve, reject) =>
    server
      .once("error", reject)
      .listen(port, "127.0.0.1", () => resolve(server.address().port)),
  );
const port = await listen(server);
const origin = "http://127.0.0.1:" + port;
const dead = createServer((_, res) => res.end("local service restored"));
const deadPort = await listen(dead);
await new Promise((resolve) => dead.close(resolve));
let tls,
  tlsPort,
  tlsConnections = 0;
const testPublic = process.env.CLEW_BROWSER_TEST_PUBLIC === "1";
const privateAlias = "cba-preview-private.invalid";
const cases = [];
const mark = (name) => {
  cases.push(name);
  console.log("PASS", name);
};
const until = async (fn, label) => {
  for (let i = 0; i < 120; i++) {
    const r = await fn();
    if (r) return r;
    await new Promise((resolve) => setTimeout(resolve, 55));
  }
  assert.fail("Timed out: " + label);
};
let app;
try {
  app = await _electron.launch({
    executablePath: packaged || createRequire(import.meta.url)("electron"),
    args: [
      ...(packaged ? [] : [desktop]),
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      ...(testPublic
        ? ["--host-resolver-rules=MAP " + privateAlias + " 127.0.0.1"]
        : []),
    ],
    env: f.env,
    cwd: f.repo,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(8000);
  const rendererErrors = [];
  page.on("pageerror", (error) => rendererErrors.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog, ipcMain, shell }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      let picks = 0;
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [picks++ ? f.worktree : f.repo],
      });
      globalThis.previewExternal = 0;
      globalThis.homeReviewReads = 0;
      const changeChannel = "cba:reviewFiles";
      const original = ipcMain._invokeHandlers.get(changeChannel);
      if (!original) throw Error("real Changes handler missing");
      ipcMain.removeHandler(changeChannel);
      ipcMain.handle(changeChannel, (...args) => {
        globalThis.homeReviewReads++;
        return original(...args);
      });
      globalThis.previewExtraWindows = 0;
      app.on("browser-window-created", () => globalThis.previewExtraWindows++);
      shell.openExternal = () => {
        globalThis.previewExternal++;
        return Promise.resolve();
      };
      BrowserWindow.getAllWindows()[0].setContentSize(1320, 840);
    },
    { userData: f.userData, repo: f.repo, worktree: f.worktree },
  );
  const by = (id) => page.getByTestId(id);
  const right = by("right-workspace"),
    viewport = by("browser-preview-viewport").filter({ visible: true });
  const toggle = by("right-workspace-toggle");
  const address = by("browser-preview-address").filter({ visible: true });
  const tab = (n, selected) =>
    right.getByRole("tab", { name: "浏览器 " + n, exact: true, selected });
  const rb = (name) => right.getByRole("button", { name, exact: true });
  const alert = right.getByRole("alert");
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  const views = () =>
    app.evaluate(({ BrowserWindow, session }) => {
      const win = BrowserWindow.getAllWindows()[0];
      return win.contentView.children
        .filter(
          (view) => view.webContents && view.webContents !== win.webContents,
        )
        .map((view) => ({
          id: view.webContents.id,
          url: view.webContents.getURL(),
          bounds: view.getBounds(),
          shown: view.getVisible(),
          isolated: view.webContents.session !== session.defaultSession,
          preferences: view.webContents.getLastWebPreferences(),
        }));
    });
  const visible = async () => (await views()).find((view) => view.shown);
  const hostGeometry = async () => {
    const box = await viewport.boundingBox();
    assert(box);
    const bounds = {
      x: Math.round(box.x),
      y: Math.round(box.y),
      width: Math.round(box.x + box.width) - Math.round(box.x),
      height: Math.round(box.y + box.height) - Math.round(box.y),
    };
    await until(
      async () =>
        JSON.stringify((await visible())?.bounds) === JSON.stringify(bounds),
      "guest bounds align with actual content",
    );
    return bounds;
  };
  const js = (id, code) =>
    app.evaluate(
      ({ webContents }, [id, code]) =>
        webContents.fromId(id).executeJavaScript(code),
      [id, code],
    );
  const guestKey = (id, keyCode) =>
    app.evaluate(
      ({ webContents }, [id, keyCode]) => {
        const wc = webContents.fromId(id);
        wc.focus();
        wc.sendInputEvent({ type: "keyDown", keyCode });
        if (keyCode.length === 1)
          wc.sendInputEvent({ type: "char", keyCode: keyCode.toLowerCase() });
        wc.sendInputEvent({ type: "keyUp", keyCode });
      },
      [id, keyCode],
    );
  const guestClick = (id, element) =>
    app.evaluate(
      async ({ webContents }, [id, element]) => {
        const wc = webContents.fromId(id);
        const [x, y] = await wc.executeJavaScript(
          `(()=>{const d=document.getElementById(${JSON.stringify(element)});d.scrollIntoView({block:"nearest"});const r=d.getBoundingClientRect();return [Math.round(r.x + r.width / 2),Math.round(r.y + r.height / 2)]})()`,
        );
        wc.focus();
        wc.sendInputEvent({ type: "mouseMove", x, y });
        wc.sendInputEvent({
          type: "mouseDown",
          x,
          y,
          button: "left",
          clickCount: 1,
        });
        wc.sendInputEvent({
          type: "mouseUp",
          x,
          y,
          button: "left",
          clickCount: 1,
        });
      },
      [id, element],
    );
  const go = async (url) => {
    await address.fill(url);
    await address.press("Enter");
  };
  const urlShows = async (url) => {
    await until(
      async () => (await address.inputValue()) === url,
      "matching address " + url,
    );
    return await until(
      async () => (await visible())?.url === url && (await visible()),
      "loaded native web contents " + url,
    );
  };
  const blocked = async (pattern) =>
    alert.filter({ hasText: pattern }).waitFor();
  const launch = async (n) => {
    const before = (await views()).length;
    await by("workspace-add-tab").click();
    await right
      .getByRole("tab", { name: "新标签页", selected: true, exact: true })
      .waitFor();
    assert.equal(
      (await views()).length,
      before,
      "+ must never construct a browser",
    );
    const cards = right
      .locator(".right-workspace-launches")
      .getByRole("button");
    assert.deepEqual(await cards.allTextContents(), ["文件", "终端", "浏览器"]);
    await rb("浏览器").click();
    await address.waitFor();
    await tab(n, true).waitFor();
  };
  const screenshot = async (name) => {
    const dir = process.env.CLEW_BROWSER_OUTPUT;
    if (!dir) return;
    await mkdir(dir, { recursive: true });
    // The two native surfaces capture independently; a renderer screenshot is
    // not proof of guest placement. hostGeometry separately checks alignment.
    const images = await app.evaluate(async ({ BrowserWindow }) => {
      const win = BrowserWindow.getAllWindows()[0];
      const guest = win.contentView.children.find(
        (view) =>
          view.webContents &&
          view.webContents !== win.webContents &&
          view.getVisible(),
      );
      return {
        frame: [...(await win.capturePage()).toPNG()],
        page: guest && [...(await guest.webContents.capturePage()).toPNG()],
      };
    });
    for (const [surface, bytes] of Object.entries(images))
      if (bytes)
        await writeFile(
          path.join(dir, name + "-" + surface + ".png"),
          Buffer.from(bytes),
        );
  };

  await by("project-open").click();
  await by("composer-input").fill("Browser state scope A");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await by("composer-input").fill("draft untouched");
  await toggle.click();
  await by("workspace-add-tab").click();
  const homeInput = right.getByRole("textbox", {
    name: "查找文件、路径:行号或网址",
    exact: true,
  });
  await homeInput.fill("untracked-large");
  await right.locator('[data-file-result="untracked-large.txt"]').waitFor();
  await homeInput.fill(origin + "/one");
  await right.getByRole("button", { name: /打开网页/ }).waitFor();
  assert.deepEqual(requests, []);
  assert.deepEqual(await views(), []);
  assert.equal(
    await app.evaluate(() => globalThis.homeReviewReads),
    0,
    "the homepage must not query Git changes when typing or submitting non-URLs",
  );
  await homeInput.press("Enter");
  await tab(1, true).waitFor();
  const a = await urlShows(origin + "/one");
  assert(a.isolated);
  assert.equal(a.preferences.sandbox, true);
  assert.equal(a.preferences.contextIsolation, true);
  assert.equal(a.preferences.nodeIntegration, false);
  assert.equal(a.preferences.webSecurity, true);
  assert.equal(a.preferences.preload, undefined);
  assert.equal(
    await js(a.id, "typeof require + '/' + typeof window.clew"),
    "undefined/undefined",
  );
  await guestClick(a.id, "increment");
  await until(
    async () => (await js(a.id, "window.count")) === 1,
    "native guest mouse click",
  );
  await guestClick(a.id, "note");
  await guestKey(a.id, "A");
  await until(
    async () =>
      (
        await js(a.id, "document.getElementById('note').value")
      ).toLowerCase() === "a",
    "native guest key input",
  );
  assert.equal(
    await js(a.id, "fetch('/ping').then(r=>r.text())"),
    "local-only",
  );
  await hostGeometry();
  await screenshot("split");
  mark(
    "combined homepage, no Git/web request before valid submission, sandboxed page and guest input",
  );

  await guestClick(a.id, "two");
  await urlShows(origin + "/two");
  await guestClick(a.id, "anchor");
  await urlShows(origin + "/two#note");
  await rb("后退").click();
  await urlShows(origin + "/two");
  await rb("后退").click();
  await urlShows(origin + "/one");
  await rb("前进").click();
  await urlShows(origin + "/two");
  await guestClick(a.id, "history");
  await urlShows(origin + "/two?via=history-api");
  await rb("后退").click();
  await urlShows(origin + "/two");
  await rb("前进").click();
  await urlShows(origin + "/two?via=history-api");
  await go(origin + "/local-redirect");
  const routed = origin + "/two?via=redirect#readme";
  await urlShows(routed);
  const beforeReload = requests.filter((item) => item === "/two").length;
  await rb("刷新网页").click();
  await until(
    async () =>
      requests.filter((item) => item === "/two").length > beforeReload,
    "actual HTTP reload",
  );
  await urlShows(routed);
  mark("back, forward, reload, hash/History API, and final redirected URL");

  for (const bad of [
    "file:///preview-denied",
    "http://127.0.0.1@example.invalid/",
    "http://demo:password@127.0.0.1:" + port + "/",
    "127.0.0.1:" + port,
  ]) {
    await go(bad);
    await blocked(/输入完整网址/);
    assert.equal((await visible())?.url, routed);
  }
  await go("http://example.org/");
  await blocked(/公网网站只支持 HTTPS/);
  assert.equal((await visible())?.url, routed);
  await go("https://169.254.169.254/");
  await blocked(/已阻止访问内网/);
  assert.equal((await visible())?.url, routed);
  // From an already committed page, all blocked actions keep the real page recoverable.
  // Keyboard submit clears accepted edits but preserves malformed input for correction.
  await guestClick(a.id, "outside");
  await blocked(/已阻止网页跨公网与本机跳转/);
  assert.equal((await visible())?.url, routed);
  await guestClick(a.id, "popup");
  await blocked(/已阻止网页打开新窗口/);
  await guestClick(a.id, "download");
  await blocked(/不支持下载/);
  assert.equal(await app.evaluate(() => globalThis.previewExtraWindows), 0);
  assert.equal(requests.includes("/popup"), false);
  assert.equal(await app.evaluate(() => globalThis.previewExternal), 0);
  assert.equal(
    await js(
      a.id,
      "fetch('https://example.invalid/blocked', {mode:'no-cors'}).then(()=>false,()=>true)",
    ),
    true,
  );
  assert.equal(
    await js(
      a.id,
      "navigator.geolocation.getCurrentPosition ? new Promise((r)=>navigator.geolocation.getCurrentPosition(()=>r(false),e=>r(e.code===1))) : false",
    ),
    true,
  );
  assert.equal(await js(a.id, "document.fullscreenEnabled"), false);
  await guestClick(a.id, "fullscreen");
  await until(
    async () => (await js(a.id, "window.full")) === "denied",
    "guest cannot enter top-level fullscreen",
  );
  await go(origin + "/outside-redirect");
  await blocked(/已阻止网页跨公网与本机跳转/);
  await go(origin + "/auth");
  await blocked(/不支持浏览器认证/);
  const retry = "http://127.0.0.1:" + deadPort + "/offline";
  await go(retry);
  await blocked(/无法加载/);
  await listen(dead, deadPort);
  await rb("刷新网页").click();
  await urlShows(retry);
  await alert.waitFor({ state: "hidden" });
  if (testPublic || process.env.CLEW_BROWSER_TEST_TLS === "1") {
    const tlsDir = path.join(f.userData, "tls-test");
    await mkdir(tlsDir, { recursive: true });
    execFileSync(
      "openssl",
      [
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        "key.pem",
        "-out",
        "cert.pem",
        "-days",
        "1",
        "-subj",
        "/CN=127.0.0.1",
        "-addext",
        "subjectAltName=IP:127.0.0.1",
      ],
      { cwd: tlsDir, stdio: "ignore" },
    );
    tls = createTlsServer(
      {
        key: await readFile(path.join(tlsDir, "key.pem")),
        cert: await readFile(path.join(tlsDir, "cert.pem")),
      },
      (_, res) => res.end("untrusted certificate must not load"),
    );
    tls.on("connection", () => tlsConnections++);
    tlsPort = await listen(tls);
    await go("https://127.0.0.1:" + tlsPort + "/");
    await blocked(/HTTPS 证书无效或不受信任/);
    console.log(
      "PASS a real self-signed HTTPS endpoint is not trusted or bypassed",
    );
  }
  await go(origin + "/one");
  await urlShows(origin + "/one");
  mark(
    "explicit URL, navigation/redirect, permissions, popup, downloads, lockout and offline recovery",
  );

  // Hold page-local state, cookie and scroll while native visibility changes.
  await js(
    a.id,
    "window.marker = 72; document.cookie = 'fixture=tab-a'; scrollTo(0,210);",
  );
  await js(
    a.id,
    `document.getElementById("note").value = "keep this input";
    window.hmr = new WebSocket("ws://" + location.host + "/hmr");
    window.hmr.onmessage = (e) => window.hotMessage = e.data; true;`,
  );
  await until(
    async () => sockets.size === 1 && (await js(a.id, "hmr.readyState")) === 1,
    "actual local HMR socket",
  );
  const split = await hostGeometry();
  const separator = page.locator(".splitter.review");
  await separator.focus();
  await page.keyboard.press("Shift+ArrowLeft");
  await until(
    async () => (await visible())?.bounds.x < split.x,
    "real workspace resize",
  );
  await hostGeometry();
  await rb("扩大工作区").click();
  await rb("退出全屏视图").waitFor();
  const big = await hostGeometry();
  assert(big.width > split.width);
  assert.equal(await by("composer-input").isVisible(), false);
  await screenshot("expanded");
  await by("settings").click();
  await by("settings-page").waitFor();
  await until(async () => !(await visible()), "preview yields to settings");
  await page.keyboard.press("Escape");
  await by("settings-page").waitFor({ state: "hidden" });
  await urlShows(origin + "/one");
  const searchShortcut = process.platform === "darwin" ? "Meta+k" : "Control+k";
  await page.keyboard.press(searchShortcut);
  await page.locator("[data-ui=dialog-content][data-state=open]").waitFor();
  await until(
    async () => !(await visible()),
    "preview yields to workbench modal",
  );
  await page.keyboard.press("Escape");
  await page
    .locator("[data-ui=dialog-content][data-state=open]")
    .waitFor({ state: "hidden" });
  await urlShows(origin + "/one");
  await guestKey(a.id, "Escape");
  await rb("扩大工作区").waitFor();
  await hostGeometry();
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(690, 820),
  );
  await right.waitFor({ state: "hidden" });
  await until(async () => !(await visible()), "resize auto-hides native guest");
  const closeDrawer = page.getByRole("button", {
    name: "关闭侧栏",
    exact: true,
  });
  if (await closeDrawer.isVisible()) await closeDrawer.click();
  await toggle.click();
  await until(
    () => right.evaluate((d) => d.matches(":modal")),
    "explicit native narrow modal",
  );
  await hostGeometry();
  await guestKey(a.id, "Escape");
  await right.waitFor({ state: "hidden" });
  await until(
    async () => !(await visible()),
    "guest Escape closes narrow workbench, not page",
  );
  hmrMessage("hot-update-while-hidden");
  await until(
    async () =>
      (await js(a.id, "window.hotMessage")) === "hot-update-while-hidden",
    "same HMR socket receives update while hidden",
  );
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1320, 840),
  );
  await toggle.click();
  await urlShows(origin + "/one");
  assert.deepEqual(await js(a.id, "[window.marker,document.cookie,scrollY]"), [
    72,
    "fixture=tab-a",
    210,
  ]);
  assert.deepEqual(
    await js(a.id, "[hmr.readyState, document.getElementById('note').value]"),
    [1, "keep this input"],
  );
  assert.equal(await by("composer-input").inputValue(), "draft untouched");
  mark(
    "split resize, fullscreen, settings and modal focus, narrow overlay, and hidden form/scroll/WebSocket state",
  );

  await launch(2);
  await go(origin + "/one");
  const b = await urlShows(origin + "/one");
  assert.notEqual(a.id, b.id);
  assert.equal(await js(b.id, "document.cookie"), "");
  assert.equal(await js(b.id, "typeof window.marker"), "undefined");
  await tab(1).click();
  assert.equal((await urlShows(origin + "/one")).id, a.id);
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("new-thread").first().click();
  await right.waitFor({ state: "hidden" });
  await until(
    async () => !(await visible()),
    "guest hidden on conversation switch",
  );
  await toggle.click();
  assert.equal(await tab(1).count(), 0, "no inherited tab in conversation B");
  await launch(1);
  await go(origin + "/two");
  const c = await urlShows(origin + "/two");
  assert.notEqual(c.id, a.id);
  await js(c.id, "document.cookie = 'removed_project_guest=keep'");
  assert.match(await js(c.id, "document.cookie"), /removed_project_guest=keep/);
  await by("project-open").click();
  await right.waitFor({ state: "hidden" });
  await toggle.click();
  assert.equal(await tab(1).count(), 0, "no tab inherited by linked worktree");
  await nav.getByText("Browser state scope A", { exact: true }).click();
  await toggle.click();
  assert.equal((await urlShows(origin + "/one")).id, a.id);
  await rb("关闭此标签页: 浏览器 1").click();
  await until(
    async () =>
      !(await views()).some((v) => v.id === a.id) &&
      (await app.evaluate(
        ({ webContents }, id) => !webContents.fromId(id),
        a.id,
      )),
    "closed view and web contents disposed",
  );
  await tab(2, true).waitFor();
  await rb("关闭此标签页: 新标签页").click();
  await rb("关闭此标签页: 浏览器 2").click();
  await right.waitFor({ state: "hidden" });
  await until(
    async () => !(await views()).some((v) => v.id === b.id),
    "last browser tab actually closed",
  );
  await toggle.click();
  await right
    .getByRole("tab", { name: "新标签页", selected: true, exact: true })
    .waitFor();
  if (testPublic) {
    // One-off public HTTPS acceptance, no sign-in or production credential.
    await homeInput.fill("https://www.iana.org/domains/");
    await right.getByRole("button", { name: /打开网页/ }).waitFor();
    assert.equal(
      await tab(3).count(),
      0,
      "typing a full public URL must not create a guest",
    );
    await homeInput.press("Enter");
    await tab(3, true).waitFor();
    await urlShows("https://www.iana.org/domains");
    await rb("关闭此标签页: 浏览器 3").click();
    await tab(3).waitFor({ state: "hidden" });
    // The bare-host path uses a real same-field chooser, not the browser card.
    await homeInput.fill("www.iana.org");
    const hostResult = right.getByRole("button", {
      name: /打开网页.*www\.iana\.org/,
    });
    await hostResult.waitFor();
    assert.equal(
      await tab(4).count(),
      0,
      "typing a bare domain should not start a guest",
    );
    await hostResult.click();
    await tab(4, true).waitFor();
    await urlShows("https://www.iana.org/");
    await go(origin + "/web-device");
    const local = await urlShows(origin + "/web-device");
    await js(
      local.id,
      "document.cookie='isolated=local'; localStorage.setItem('owned', 'local'); true",
    );
    await go("https://www.iana.org/domains/");
    const publicPage = await urlShows("https://www.iana.org/domains");
    assert.notEqual(publicPage.id, local.id);
    assert(publicPage.isolated);
    assert.equal(publicPage.preferences.preload, undefined);
    assert.equal(
      await js(publicPage.id, "typeof require + '/' + typeof window.clew"),
      "undefined/undefined",
    );
    assert.match(await js(publicPage.id, "document.title"), /Domain Name/);
    assert.equal(
      await rb("后退").isDisabled(),
      true,
      "local history cannot follow the tab into a public guest",
    );
    await until(
      () =>
        js(
          publicPage.id,
          "Array.from(document.styleSheets).some(s=>s.href?.startsWith('https://'))",
        ),
      "real public HTTPS stylesheet loaded",
    );
    await go("https://www.rfc-editor.org/");
    assert.equal(
      (await urlShows("https://www.rfc-editor.org/")).id,
      publicPage.id,
    );
    assert.equal(
      await rb("后退").isEnabled(),
      true,
      "one public guest retains its own history",
    );
    // IANA's CSP does not allow arbitrary connect-src requests; verify the
    // CDN from a neutral public page whose own policy allows this stylesheet.
    const publicAsset = await js(
      publicPage.id,
      `new Promise(resolve=>{ const css = document.createElement("link");
        css.rel="stylesheet";
        css.href="https://cdn.jsdelivr.net/npm/normalize.css@8.0.1/normalize.css";
        css.onload=()=>resolve(true); css.onerror=()=>resolve(false);
        document.head.append(css);
      })`,
    );
    assert.equal(
      publicAsset,
      true,
      "cross-origin HTTPS CDN stylesheet receives a usable response",
    );
    const initialConnections = tlsConnections;
    const initialLocal = requests.filter(
      (route) => route === "/deny-from-public",
    ).length;
    const literal = "https://127.0.0.1:" + tlsPort + "/deny-from-public";
    const alias =
      "https://" + privateAlias + ":" + tlsPort + "/deny-from-public";
    for (const url of [literal, alias]) {
      const failed = await js(
        publicPage.id,
        `fetch(${JSON.stringify(url)}, {mode:"no-cors"}).then(()=>false,()=>true)`,
      );
      assert.equal(failed, true);
    }
    const wss = alias.replace("https:", "wss:");
    assert.equal(
      await js(
        publicPage.id,
        `new Promise(resolve => {
        const ws = new WebSocket(${JSON.stringify(wss)});
        ws.onerror = () => resolve(true);
        ws.onopen = () => { ws.close(); resolve(false); };
      })`,
      ),
      true,
    );
    await js(
      publicPage.id,
      `(()=>{ const el = document.createElement("a");
        el.id="try-local"; el.href=${JSON.stringify(origin + "/deny-from-public")};
        el.textContent="Local test"; document.body.prepend(el); return true;
      })()`,
    );
    await guestClick(publicPage.id, "try-local");
    await blocked(/已阻止网页跨公网与本机跳转/);
    assert.equal((await visible())?.id, publicPage.id);
    await go(alias);
    await blocked(/已阻止访问内网/);
    assert.equal(
      tlsConnections,
      initialConnections,
      "public address fixtures must not reach the local TLS socket, even by DNS alias",
    );
    assert.equal(
      requests.filter((route) => route === "/deny-from-public").length,
      initialLocal,
      "public programmatic link cannot hit local HTTP",
    );
    await go(origin + "/web-device");
    const returned = await urlShows(origin + "/web-device");
    assert.notEqual(returned.id, publicPage.id);
    assert.notEqual(returned.id, local.id);
    assert.equal(await js(returned.id, "document.cookie"), "");
    assert.equal(await js(returned.id, "localStorage.getItem('owned')"), null);
    assert.equal(await rb("后退").isDisabled(), true);
    for (const id of [local.id, publicPage.id])
      await until(
        () =>
          app.evaluate(({ webContents }, id) => !webContents.fromId(id), id),
        "replaced guest was destroyed",
      );
    mark(
      "full public URL Enter + bare-domain chooser, real HTTPS redirects and CDN, private-network refusal and guest isolation",
    );
  }
  // The real finished turn still owns an open sidecar connection. Release it
  // through the normal conversation menu before attempting project removal.
  await releaseState(page, "ready").waitFor();
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });

  // Scope B's guest was hidden, not destroyed, when we went back to A.
  assert.ok(
    (await views()).some((view) => view.id === c.id && !view.shown),
    "project removal must start with a live hidden guest",
  );
  const originalProject = await page.evaluate(
    async (repo) => (await window.clew.projects()).find((p) => p.path === repo),
    f.repo,
  );
  assert.ok(originalProject);
  await by("project-menu-" + originalProject.id).click();
  await page.getByRole("menuitem", { name: "从桌面移除", exact: true }).click();
  const removal = page.getByRole("dialog", { name: "从桌面移除项目" });
  await removal.getByTestId("project-remove-confirm").click();
  await by("project-" + originalProject.id)
    .waitFor({ state: "hidden" })
    .catch(async (cause) => {
      throw Error(
        "project removal did not complete: " +
          (await removal.getByRole("alert").allTextContents()).join("; "),
        { cause },
      );
    });
  await until(
    async () =>
      !(await views()).some((view) => view.id === c.id) &&
      (await app.evaluate(
        ({ webContents }, id) => !webContents.fromId(id),
        c.id,
      )),
    "project removal destroys old hidden guest, not just detaches it",
  );
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
  }, f.repo);
  await by("project-open").click();
  await by("project-" + originalProject.id).waitFor();
  await toggle.click();
  assert.equal(
    await tab(1).count(),
    0,
    "reopened project has no stale preview tab",
  );
  await launch(1);
  await go(origin + "/two");
  const reopened = await urlShows(origin + "/two");
  assert.notEqual(
    reopened.id,
    c.id,
    "reopened project uses a new native guest",
  );
  assert.equal(await js(reopened.id, "document.cookie"), "");
  mark(
    "project removal destroys hidden guest; re-register creates a clean preview",
  );
  assert.equal(await app.evaluate(() => globalThis.previewExtraWindows), 0);
  assert.equal(f.seen.length, 1, "no web data or actions sent to Agent");
  assert.deepEqual(rendererErrors, []);
  assert.deepEqual(f.errors, []);
  await app.close();
  app = undefined;
  mark(
    "tab/session/worktree isolation; direct and last-tab release; native app exits with another guest attached",
  );
  console.log(JSON.stringify({ cases, packaged: !!packaged }));
} finally {
  if (app) await app.close();
  if (tls) {
    tls.closeAllConnections();
    await new Promise((resolve) => tls.close(resolve));
  }
  if (dead.listening) {
    dead.closeAllConnections();
    await new Promise((resolve) => dead.close(resolve));
  }
  for (const socket of sockets) socket.destroy();
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await f.clean();
}
