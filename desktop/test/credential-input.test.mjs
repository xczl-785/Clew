import assert from "node:assert/strict";
import test from "node:test";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

// No Electron app, OS credential store, filesystem fixture, account or network.
const fakeElectron = `
import { EventEmitter } from 'node:events';
class FakeContents extends EventEmitter {
  constructor() { super(); this.ipc = new EventEmitter(); this.mainFrame = {url:''}; this.sent=[]; this.destroyed=false; this.zoom=1;
    this.session={setPermissionRequestHandler:(fn)=>this.permissions=fn,setPermissionCheckHandler:(fn)=>this.checkPermission=fn,
      webRequest:{onBeforeRequest:(fn)=>this.request=fn},on:(name,fn)=>this.download=fn}; }
  isDestroyed(){return this.destroyed} setWindowOpenHandler(fn){this.open=fn}
  loadURL(url){this.mainFrame.url=url;const pending=FakeContents.nextLoad;FakeContents.nextLoad=undefined;return pending??Promise.resolve()}
  off(event,listener){if(this.destroyed)throw new TypeError('Object has been destroyed');return super.off(event,listener)}
  send(channel,...args){this.sent.push([channel,...args])} focus(){this.focused=true}
  getZoomFactor(){return this.zoom} setZoomFactor(value){this.zoom=value}
  close(){if(this.destroyed)throw new TypeError('Object has been destroyed');this.destroyed=true;this.emit('destroyed')}
  event(){return {sender:this,senderFrame:this.mainFrame}}
}
export class BrowserWindow extends EventEmitter {
  constructor(){super();this.contents=new FakeContents();this.children=[];this.destroyed=false;
    this.view={addChildView:(view)=>this.children.push(view),removeChildView:(view)=>this.children=this.children.filter(v=>v!==view)};}
  get webContents(){if(this.destroyed)throw new TypeError('Object has been destroyed');return this.contents}
  get contentView(){if(this.destroyed)throw new TypeError('Object has been destroyed');return this.view}
  isDestroyed(){return this.destroyed} getContentSize(){return [1000,700]} isVisible(){return true} isMinimized(){return false}
  close(){
    if(this.destroyed)return;
    let prevented=false;
    this.emit('close',{preventDefault(){prevented=true}});
    if(prevented)return;
    // Electron marks BaseWindow destroyed before delivering 'closed'.
    this.destroyed=true;
    this.children=[];
    this.contents.close();
    this.emit('closed');
  }
}
export class WebContentsView {
  constructor(options){this.options=options;this.contents=new FakeContents();this.visible=false;}
  // Destroyed guest WebContents is no longer accessible via the native view.
  get webContents(){return this.contents.isDestroyed()?null:this.contents}
  setVisible(value){this.visible=value} setBounds(value){this.bounds=value}
}
globalThis.__protectedInputFixture={BrowserWindow,pauseNextLoad:(pending)=>FakeContents.nextLoad=pending};
`;
const built = await build({
  entryPoints: [
    fileURLToPath(new URL("../src/main/credential-input.ts", import.meta.url)),
  ],
  bundle: true,
  write: false,
  platform: "node",
  format: "esm",
  target: "node22",
  define: { "process.platform": '"win32"' },
  banner: { js: 'const __dirname="/synthetic/packaged-dist";' },
  plugins: [
    {
      name: "synthetic-electron",
      setup(build) {
        build.onResolve({ filter: /^electron$/ }, () => ({
          path: "electron",
          namespace: "synthetic",
        }));
        build.onLoad({ filter: /.*/, namespace: "synthetic" }, () => ({
          contents: fakeElectron,
          loader: "js",
        }));
      },
    },
  ],
});
const { ProtectedKeyInput, checkedProtectedBounds, validProtectedFieldId } =
  await import(
    "data:text/javascript;base64," +
      Buffer.from(built.outputFiles[0].text).toString("base64")
  );
const { BrowserWindow, pauseNextLoad } = globalThis.__protectedInputFixture;
delete globalThis.__protectedInputFixture;
const id = "test-field-00000001";
const bounds = { x: 100, y: 200, width: 480, height: 38 };
const scope = JSON.stringify([
  "synthetic-project",
  "version1",
  "service1",
  "custom",
  "https://example.invalid/v1",
]);
async function fixture(fn) {
  const parent = new BrowserWindow();
  const field = new ProtectedKeyInput(parent);
  try {
    await field.mount(scope, id, bounds);
    await fn({
      parent,
      field,
      view: parent.children[0],
      wc: parent.children[0].webContents,
    });
  } finally {
    field.dispose();
  }
}

test("only a finite input-size rectangle wholly inside the owning window is accepted", () => {
  assert.deepEqual(
    checkedProtectedBounds(bounds, { width: 1000, height: 700 }),
    bounds,
  );
  assert.deepEqual(
    checkedProtectedBounds(bounds, { width: 2000, height: 1400 }, 2),
    { x: 200, y: 400, width: 960, height: 76 },
  );
  for (const malformed of [
    null,
    {},
    { ...bounds, x: -1 },
    { ...bounds, y: NaN },
    { ...bounds, width: Infinity },
    { ...bounds, width: 1300 },
    { ...bounds, width: 90 },
    { ...bounds, height: 100 },
    { ...bounds, x: 600 },
    { ...bounds, y: 680 },
    { ...bounds, script: "alert(1)" },
  ])
    assert.throws(
      () => checkedProtectedBounds(malformed, { width: 1000, height: 700 }),
      /invalid_credential_bounds/,
    );
  assert.equal(validProtectedFieldId("short"), false);
  assert.equal(validProtectedFieldId("<script>arbitrary-ui</script>"), false);
  assert.equal(validProtectedFieldId(id), true);
});

test("isolated sandboxed partition blocks network, popup and permission requests", async () =>
  fixture(({ view, wc }) => {
    assert.equal(view.options.webPreferences.sandbox, true);
    assert.equal(view.options.webPreferences.nodeIntegration, false);
    assert.equal(view.options.webPreferences.contextIsolation, true);
    assert.equal(view.options.webPreferences.devTools, false);
    assert.match(
      view.options.webPreferences.partition,
      /^cba-protected-inline-/,
    );
    assert.ok(!view.options.webPreferences.partition.startsWith("persist:"));
    assert.deepEqual(wc.open(), { action: "deny" });
    assert.equal(wc.checkPermission(), false);
    let answer;
    wc.request(
      { url: "https://example.invalid/exfil" },
      (value) => (answer = value),
    );
    assert.deepEqual(answer, { cancel: true });
    wc.request({ url: "file:///etc/passwd" }, (value) => (answer = value));
    assert.deepEqual(answer, { cancel: true });
    wc.request(
      { url: wc.mainFrame.url.split("#")[0] },
      (value) => (answer = value),
    );
    assert.deepEqual(answer, { cancel: false });
  }));

test("Bearer layout is fixed before loading the private document and cannot be restyled with late IPC", async () =>
  fixture(async ({ field, parent, wc: apiContents }) => {
    const apiUrl = apiContents.mainFrame.url;
    assert.match(apiUrl, /credential\.html#inline$/);

    let completeLoad;
    pauseNextLoad(
      new Promise((resolve) => {
        completeLoad = resolve;
      }),
    );
    const pending = field.mount(scope, id, bounds, "bearer");
    const wc = parent.children[0].webContents;
    const expected = apiUrl + "-bearer";
    try {
      assert.equal(wc.mainFrame.url, expected);
      assert.equal(parent.children[0].visible, false);
    } finally {
      completeLoad();
      await pending;
    }
    assert.deepEqual(wc.sent, [], "no post-load label command");
    wc.mainFrame.url = apiUrl;
    wc.ipc.emit("cba-credential:inline-state", wc.event(), true);
    assert.equal(
      field.status(id).hasValue,
      false,
      "wrong mode is not authorized",
    );
    wc.mainFrame.url = expected;
    wc.ipc.emit("cba-credential:inline-state", wc.event(), true);
    assert.equal(field.status(id).hasValue, true);
  }));

test("coordinates have monotonic ordering and stale cleanup cannot remove another draft", async () =>
  fixture(async ({ field, parent, view }) => {
    field.position(id, bounds, 1);
    assert.equal(view.visible, true);
    field.position(id, null, 3);
    field.position(id, bounds, 2);
    assert.equal(view.visible, false);
    assert.throws(
      () => field.position(id, { ...bounds, height: 600 }, 4),
      /invalid_credential_bounds/,
    );
    assert.equal(view.visible, false);
    await field.mount(scope, "test-field-00000002", bounds);
    field.unmount(id);
    assert.equal(parent.children.length, 1);
    assert.equal(field.status("test-field-00000002").ready, true);
  }));

test("public state never contains secret text; only authenticated private frame may supply a matching pending reply", async () =>
  fixture(async ({ field, wc, parent }) => {
    wc.ipc.emit("cba-credential:inline-state", wc.event(), true);
    assert.deepEqual(field.status(id), { ready: true, hasValue: true });
    await assert.rejects(
      field.consume(scope + "changed"),
      /credential_scope_changed/,
    );
    const consuming = field.consume(scope);
    const command = wc.sent.at(-1)[1];
    assert.equal(command.kind, "read");
    await assert.rejects(field.consume(scope), /model_setup_busy/);
    assert.throws(() => field.clear(id), /model_setup_busy/);
    wc.ipc.emit(
      "cba-credential:inline-reply",
      parent.webContents.event(),
      command.nonce,
      "fake-untrusted",
    );
    wc.ipc.emit(
      "cba-credential:inline-reply",
      wc.event(),
      "stale-nonce",
      "fake-untrusted",
    );
    wc.ipc.emit(
      "cba-credential:inline-reply",
      wc.event(),
      command.nonce,
      "fake-only-test-key",
    );
    assert.equal(await consuming, "fake-only-test-key");
    assert.deepEqual(field.status(id), { ready: true, hasValue: true });
    assert.ok(
      !JSON.stringify(parent.webContents.sent).includes("fake-only-test-key"),
    );
    field.complete(scope, false);
    assert.deepEqual(wc.sent.at(-1)[1], { kind: "unlock" });
    assert.equal(field.status(id).hasValue, true);
    const retry = field.consume(scope);
    wc.ipc.emit(
      "cba-credential:inline-reply",
      wc.event(),
      wc.sent.at(-1)[1].nonce,
      "fake-only-test-key",
    );
    await retry;
    field.complete(scope, true);
    assert.deepEqual(wc.sent.at(-1)[1], { kind: "clear" });
    assert.equal(field.status(id).hasValue, false);
  }));

test("invalid private values are rejected, editable draft retained, and navigation rejects pending consumption", async () =>
  fixture(async ({ field, wc, parent }) => {
    const invalid = field.consume(scope);
    wc.ipc.emit(
      "cba-credential:inline-reply",
      wc.event(),
      wc.sent.at(-1)[1].nonce,
      "bad\nkey",
    );
    await assert.rejects(invalid, /invalid_protected_secret/);
    assert.deepEqual(wc.sent.at(-1)[1], { kind: "unlock" });
    const pending = field.consume(scope);
    parent.webContents.emit("did-start-navigation");
    await assert.rejects(pending, /credential_input_unavailable/);
    assert.equal(parent.children.length, 0);
    assert.equal(wc.isDestroyed(), true);
    assert.throws(() => field.status(id), /credential_input_unavailable/);
  }));

test("focus bridge carries only direction and current field identity", async () =>
  fixture(({ field, wc, parent }) => {
    field.position(id, bounds, 1);
    field.focus(id);
    assert.equal(wc.focused, true);
    assert.deepEqual(wc.sent.at(-1)[1], { kind: "focus" });
    wc.ipc.emit("cba-credential:inline-tab", wc.event(), false);
    assert.equal(parent.webContents.focused, true);
    assert.deepEqual(parent.webContents.sent.at(-1), [
      "cba:protectedKeyTab",
      { fieldId: id, backward: false },
    ]);
  }));

test("credential document has no script or network bridge and ordinary renderer owns no password DOM", async () => {
  const html = await readFile(
    new URL("../src/renderer/credential.html", import.meta.url),
    "utf8",
  );
  const preload = await readFile(
    new URL("../src/credential-preload.ts", import.meta.url),
    "utf8",
  );
  const component = await readFile(
    new URL("../src/renderer/ProtectedKeyField.tsx", import.meta.url),
    "utf8",
  );
  assert.match(html, /script-src 'none'/);
  assert.match(html, /connect-src 'none'/);
  assert.match(html, /type="password"/);
  assert.doesNotMatch(preload, /contextBridge|postMessage|console\./);
  assert.doesNotMatch(component, /<input|type="password"|\.value\s*=/);
  assert.doesNotMatch(component, /consume\(|complete\(/);
});

test("theme is a fixed enum and changing appearance never changes the credential draft", async () =>
  fixture(({ field, wc }) => {
    wc.ipc.emit("cba-credential:inline-state", wc.event(), true);
    for (const theme of ["light", "dark", "system"]) {
      field.theme(id, theme);
      assert.deepEqual(wc.sent.at(-1)[1], { kind: "theme", theme });
      assert.equal(field.status(id).hasValue, true);
    }
    assert.throws(
      () => field.theme(id, "url(https://example.invalid)"),
      /invalid_credential_theme/,
    );
    assert.equal(field.status(id).hasValue, true);
  }));

test("ordinary window close disposes the owner even when no protected field is mounted", () => {
  const parent = new BrowserWindow();
  const field = new ProtectedKeyInput(parent);
  assert.doesNotThrow(() => parent.close());
  assert.equal(parent.isDestroyed(), true);
  assert.doesNotThrow(() => field.dispose());
});

test("a closing parent rejects a pending read, releases its guest and ignores a late reply", async () =>
  fixture(async ({ field, wc, parent }) => {
    const frame = wc.event();
    const pending = field.consume(scope);
    const command = wc.sent.at(-1)[1];
    const rejected = assert.rejects(pending, /credential_input_unavailable/);
    assert.doesNotThrow(() => parent.close());
    await rejected;
    assert.equal(parent.children.length, 0);
    assert.equal(wc.isDestroyed(), true);
    wc.ipc.emit(
      "cba-credential:inline-reply",
      frame,
      command.nonce,
      "synthetic-late",
    );
    assert.throws(() => field.status(id), /credential_input_unavailable/);
    assert.doesNotThrow(() => field.dispose());
  }));

test("a guest destroyed first is detached exactly once without touching its dead contents", async () =>
  fixture(async ({ field, wc, parent }) => {
    const pending = field.consume(scope);
    const rejected = assert.rejects(pending, /credential_input_unavailable/);
    assert.doesNotThrow(() => wc.close());
    await rejected;
    assert.equal(parent.children.length, 0);
    assert.doesNotThrow(() => field.unmount(id));
    assert.doesNotThrow(() => parent.close());
  }));

test("shutdown cancels an in-flight load before the allowed close and cannot resurrect the field", async () => {
  const parent = new BrowserWindow();
  const contents = parent.webContents;
  const field = new ProtectedKeyInput(parent);
  let resolve;
  pauseNextLoad(new Promise((done) => (resolve = done)));
  const loading = assert.rejects(
    field.mount(scope, id, bounds),
    /credential_input_unavailable/,
  );
  const guest = parent.children[0].webContents;
  parent.once("close", (event) => event.preventDefault());
  parent.close();
  assert.equal(parent.isDestroyed(), false);
  field.dispose();
  field.dispose();
  assert.equal(parent.listenerCount("closed"), 0);
  assert.equal(contents.listenerCount("did-start-navigation"), 0);
  assert.equal(contents.listenerCount("render-process-gone"), 0);
  assert.equal(parent.children.length, 0);
  assert.equal(guest.isDestroyed(), true);
  assert.doesNotThrow(() => parent.close());
  resolve();
  await loading;
  assert.throws(() => field.status(id), /credential_input_unavailable/);
  await assert.rejects(
    field.mount(scope, id, bounds),
    /credential_input_unavailable/,
  );
});
