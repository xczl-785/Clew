// One real product journey: renderer + preload + production main IPC + Rust sidecars.
// Only Electron's OS surface and the remote model are replaced. No native window.
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdtemp, mkdir, writeFile, rm } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { EventEmitter } from "node:events";
import { createHash } from "node:crypto";

const ownDesktop = fileURLToPath(new URL("../..", import.meta.url));
const desktop = process.env.CLEW_QA_DESKTOP_SOURCE || ownDesktop;
const root = process.env.CLEW_QA_SCRATCH;
if (!root) throw Error("CLEW_QA_SCRATCH must name the task scratch root");
const run = await mkdtemp(path.join(root, "product-e2e-"));
const evidence =
  process.env.CLEW_QA_EVIDENCE ||
  path.join(root, "evidence", path.basename(run));
await mkdir(evidence, { recursive: true });
const home = path.join(run, "home"),
  userData = path.join(run, "desktop-user-data");
const source = path.join(run, "source"),
  target = path.join(run, "first", "same-name");
const registered = path.join(run, "second", "same-name"),
  denied = path.join(run, "denied"),
  stopped = path.join(run, "stopped"),
  removed = path.join(run, "removed");
for (const d of [
  home,
  userData,
  source,
  target,
  registered,
  denied,
  stopped,
  removed,
  path.join(home, ".clew"),
])
  await mkdir(d, { recursive: true });
for (const d of [source, target, registered, denied, stopped, removed]) {
  execFileSync("git", ["init", "-q", d]);
  await writeFile(
    path.join(d, "README.md"),
    "QA_TARGET_FILE 合成项目文件。只读验证。\n",
  );
}
for (const k of [
  "HOME",
  "USERPROFILE",
  "XDG_DATA_HOME",
  "XDG_CONFIG_HOME",
  "LOCALAPPDATA",
  "APPDATA",
])
  process.env[k] = home;
process.env.NO_PROXY = "127.0.0.1,localhost";
process.env.GIT_CONFIG_GLOBAL = path.join(home, "no-global-config");
process.env.GIT_CONFIG_NOSYSTEM = "1";
for (const k of Object.keys(process.env))
  if (/^(OPENAI|ANTHROPIC|GEMINI|GOOGLE|CLEW_CONFIG|CBA_CONFIG)/.test(k))
    delete process.env[k];
const frames = [],
  calls = [],
  requests = [],
  checks = [],
  osCalls = [],
  errors = [];
const provenance = {
  nativeElectron: false,
  osFacade: true,
  actualRenderer: true,
  actualPreload: true,
  actualMainIPC: true,
  actualRust: true,
  provider: "loopback Chat SSE",
  sha: execFileSync("git", ["-C", ownDesktop, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim(),
  productDiffSha256: createHash("sha256")
    .update(
      execFileSync("git", ["-C", ownDesktop, "diff", "--", "src", "../src"]),
    )
    .digest("hex"),
};
let callId = 0,
  page,
  browser,
  exited = false,
  model,
  firstToolReady = false,
  releaseFirstTool;
const firstToolGate = new Promise((r) => (releaseFirstTool = r));
const events = () =>
  frames.filter(
    (f) => f.channel === "cba:frame" && f.value?.frame?.kind === "event",
  );
const lastState = (id) =>
  events()
    .filter(
      (f) =>
        f.value.id === id &&
        ["turn_started", "turn_result", "turn_stopped"].includes(
          f.value.frame.event.type,
        ),
    )
    .at(-1)?.value.frame.event.type;
const check = (name, ok, details = {}) => {
  checks.push({ name, ok, ...details });
  console.log((ok ? "PASS " : "FAIL ") + name, JSON.stringify(details));
};
const wait = async (fn, label, ms = 10000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const v = await fn();
    if (v) return v;
    await new Promise((r) => setTimeout(r, 40));
  }
  throw Error("timeout: " + label);
};
const content = (m) =>
  typeof m?.content === "string" ? m.content : JSON.stringify(m?.content || "");
const sendText = (res, text) => sse(res, { content: text }, "stop");
const sse = (res, delta, finish) => {
  res.writeHead(200, { "Content-Type": "text/event-stream" });
  res.end(
    "data: " +
      JSON.stringify({
        id: "fixture",
        object: "chat.completion.chunk",
        created: 1,
        model: "fixture",
        choices: [
          {
            index: 0,
            delta: { role: "assistant", ...delta },
            finish_reason: finish,
          },
        ],
      }) +
      "\n\ndata: [DONE]\n\n",
  );
};
model = createServer(async (req, res) => {
  let raw = "";
  for await (const chunk of req) raw += chunk;
  let body;
  try {
    body = JSON.parse(raw);
  } catch {
    res.writeHead(400);
    res.end();
    return;
  }
  requests.push({ url: req.url, body });
  const last = [...(body.messages || [])]
    .reverse()
    .find((m) => m.role === "user" || m.role === "tool");
  const txt = content(last);
  if (
    last?.role === "user" &&
    txt === "QA_TARGET_HUMAN 请确认这是人工下一轮。"
  ) {
    sendText(res, "TARGET_HUMAN_NEXT_ROUND_OK");
    return;
  }
  if (last?.role === "tool") {
    if (txt.includes("QA_TARGET_FILE") && !firstToolReady) {
      firstToolReady = true;
      await firstToolGate;
    }
    sendText(
      res,
      txt.includes("QA_TARGET_FILE")
        ? "TARGET_REAL_ANSWER"
        : "SOURCE_DISPATCH_RECORDED",
    );
    return;
  }
  if (
    txt.includes("[Peer Thread") ||
    txt.includes("PeerThread") ||
    txt.includes("peer_thread")
  ) {
    if (txt.includes("[Peer Thread completion"))
      sendText(res, "SOURCE_NOTIFY_ACK");
    else
      sse(
        res,
        {
          tool_calls: [
            {
              index: 0,
              id: "call-" + ++callId,
              type: "function",
              function: {
                name: "read_file",
                arguments: JSON.stringify({
                  path: "README.md",
                  start_line: 1,
                  end_line: 1,
                }),
              },
            },
          ],
        },
        "tool_calls",
      );
    return;
  }
  const routes = {
    FIRST: target,
    REGISTERED: registered,
    DENIED: denied,
    STOPPED: stopped,
    REMOVED: removed,
  };
  const marker = Object.keys(routes).find((k) => txt.includes("QA_" + k));
  if (marker) {
    sse(
      res,
      {
        tool_calls: [
          {
            index: 0,
            id: "call-" + ++callId,
            type: "function",
            function: {
              name: "create_thread",
              arguments: JSON.stringify({
                cwd: routes[marker],
                message:
                  "QA_TARGET_" +
                  marker +
                  " 请确认工作区并回答：TARGET_REAL_ANSWER。不要修改文件。",
                notify_on_complete: marker === "FIRST",
              }),
            },
          },
        ],
      },
      "tool_calls",
    );
    return;
  }
  sendText(res, "SOURCE_SEED_OK");
});
await new Promise((r) => model.listen(0, "127.0.0.1", r));
const config = {
  permissions: { mode: "ask", include_temp: false },
  models: {
    default_profile: "fixture",
    services: {
      fixture: {
        base_url: `http://127.0.0.1:${model.address().port}/v1`,
        auth: { type: "none" },
      },
    },
    profiles: {
      fixture: {
        service: "fixture",
        model: "fixture",
        protocol: "chat_completions",
        context_window_tokens: 65536,
        max_output_tokens: 1024,
        output_reserve_tokens: 1024,
        compact_threshold_tokens: 40960,
        connect_timeout_seconds: 2,
        wait_notice_seconds: 1,
        read_timeout_seconds: 30,
        request_deadline_seconds: 40,
      },
    },
  },
};
await writeFile(path.join(home, ".clew/config.json"), JSON.stringify(config));
await writeFile(
  path.join(userData, "desktop-state-v1.json"),
  JSON.stringify({
    projects: [],
    removedProjects: [],
    ui: { drafts: {}, theme: "light" },
  }),
);
const handlers = new Map(),
  app = new EventEmitter();
app.isPackaged = true;
app.getPath = () => userData;
app.getAppPath = () => desktop;
app.requestSingleInstanceLock = () => true;
app.whenReady = () => Promise.resolve();
app.commandLine = { hasSwitch: () => false };
app.dock = { setIcon() {} };
app.quit = () => {
  exited = true;
};
let window;
class Contents extends EventEmitter {
  constructor() {
    super();
    this.mainFrame = { url: "" };
  }
  getURL() {
    return this.mainFrame.url;
  }
  isDestroyed() {
    return false;
  }
  isCrashed() {
    return false;
  }
  isLoadingMainFrame() {
    return false;
  }
  getZoomFactor() {
    return 1;
  }
  setWindowOpenHandler() {}
  setZoomFactor() {}
  send(channel, value) {
    frames.push({ channel, value });
    if (page && !page.isClosed())
      void page
        .evaluate(({ channel, value }) => window.__emit?.(channel, value), {
          channel,
          value,
        })
        .catch(() => {});
  }
  async executeJavaScript(code) {
    return page?.evaluate(code);
  }
  focus() {
    osCalls.push("webContents.focus");
  }
}
class Window extends EventEmitter {
  constructor(options) {
    super();
    window = this;
    this.options = options;
    this.webContents = new Contents();
    this.contentView = { addChildView() {}, removeChildView() {} };
  }
  async loadFile(file) {
    this.webContents.mainFrame.url = new URL("file://" + file).href;
  }
  async loadURL(url) {
    this.webContents.mainFrame.url = url;
  }
  isDestroyed() {
    return false;
  }
  isVisible() {
    return true;
  }
  isMinimized() {
    return false;
  }
  isFocused() {
    return false;
  }
  getContentBounds() {
    return { x: 0, y: 0, width: 1330, height: 870 };
  }
  getBounds() {
    return this.getContentBounds();
  }
  getContentSize() {
    return [1330, 870];
  }
  show() {
    osCalls.push("show");
  }
  focus() {
    osCalls.push("focus");
  }
  restore() {
    osCalls.push("restore");
  }
  setTitle() {}
  setTitleBarOverlay() {}
  hide() {
    osCalls.push("hide");
  }
  static getAllWindows() {
    return window ? [window] : [];
  }
  static fromWebContents() {
    return window;
  }
}
const session = new EventEmitter();
session.setPermissionRequestHandler = () => {};
session.setPermissionCheckHandler = () => {};
const selectedDirectories = [];
globalThis.__clewQA = {
  app,
  BrowserWindow: Window,
  WebContentsView: class {
    constructor() {
      throw Error("unexpected native child view");
    }
  },
  ipcMain: {
    handle: (k, v) => handlers.set(k, v),
    on() {},
    removeHandler: (k) => handlers.delete(k),
  },
  dialog: {
    showOpenDialog: async () => ({
      canceled: false,
      filePaths: [selectedDirectories.shift()],
    }),
    showErrorBox: (...x) => errors.push(x.join(":")),
  },
  Menu: { setApplicationMenu() {}, buildFromTemplate: (x) => x },
  nativeTheme: Object.assign(new EventEmitter(), {
    shouldUseDarkColors: false,
    shouldUseHighContrastColors: false,
  }),
  Notification: class {
    static isSupported() {
      return false;
    }
  },
  session: { defaultSession: session },
  shell: {
    showItemInFolder() {
      throw Error("unexpected shell open");
    },
  },
  systemPreferences: { getColor: () => "" },
  protocol: { registerSchemesAsPrivileged() {} },
};
const mainFile = path.join(run, "main.cjs");
Object.defineProperty(process, "resourcesPath", {
  value: path.join(run, "resources"),
  configurable: true,
});
await mkdir(path.join(run, "resources/bin"), { recursive: true });
const bin = process.env.CLEW_QA_SIDECAR;
if (!bin) throw Error("CLEW_QA_SIDECAR required");
const { symlink } = await import("node:fs/promises");
await symlink(bin, path.join(run, "resources/bin/clew"));
const electronExports = [
  "app",
  "BrowserWindow",
  "WebContentsView",
  "ipcMain",
  "dialog",
  "Menu",
  "nativeTheme",
  "Notification",
  "session",
  "shell",
  "systemPreferences",
  "protocol",
];
const osPlugin = {
  name: "explicit-electron-os-facade",
  setup(b) {
    b.onResolve({ filter: /^electron$/ }, () => ({
      path: "electron",
      namespace: "os",
    }));
    b.onLoad({ filter: /.*/, namespace: "os" }, () => ({
      contents: electronExports
        .map((k) => `export const ${k}=globalThis.__clewQA.${k};`)
        .join("\n"),
      loader: "js",
    }));
    b.onResolve({ filter: /^node-pty$/ }, () => ({
      path: "node-pty",
      namespace: "pty",
    }));
    b.onLoad({ filter: /.*/, namespace: "pty" }, () => ({
      contents:
        'export function spawn(){throw Error("terminal not part of this journey")}',
      loader: "js",
    }));
  },
};
const prePlugin = {
  name: "electron-preload-bridge",
  setup(b) {
    b.onResolve({ filter: /^electron$/ }, () => ({
      path: "electron",
      namespace: "pre",
    }));
    b.onLoad({ filter: /.*/, namespace: "pre" }, () => ({
      contents: `const listeners=new Map();window.__emit=(c,v)=>(listeners.get(c)||[]).forEach(f=>f({},v)); export const contextBridge={exposeInMainWorld:(k,v)=>window[k]=v}; export const ipcRenderer={invoke:(c,...args)=>window.__invoke(c,args),on:(c,f)=>listeners.set(c,[...(listeners.get(c)||[]),f]),off:(c,f)=>listeners.set(c,(listeners.get(c)||[]).filter(x=>x!==f)),removeListener:(c,f)=>listeners.set(c,(listeners.get(c)||[]).filter(x=>x!==f))};`,
      loader: "js",
    }));
  },
};
const invoke = async (channel, args = []) => {
  const h = handlers.get(channel);
  if (!h) throw Error("missing IPC " + channel);
  const entry = { channel, args };
  calls.push(entry);
  try {
    const reply = await h(
      { sender: window.webContents, senderFrame: window.webContents.mainFrame },
      ...args,
    );
    entry.reply = reply;
    return reply;
  } catch (e) {
    entry.error = e.message;
    throw e;
  }
};
const save = async () => {
  await writeFile(
    path.join(evidence, "journey.json"),
    JSON.stringify(
      {
        run,
        desktop,
        provenance,
        checks,
        osCalls,
        errors,
        frames,
        calls,
        requests,
      },
      null,
      2,
    ),
  );
};
try {
  await build({
    entryPoints: [path.join(desktop, "src/main/index.ts")],
    bundle: true,
    platform: "node",
    format: "cjs",
    outfile: mainFile,
    plugins: [osPlugin],
    external: ["electron", "node-pty"],
    logLevel: "silent",
  });
  createRequire(import.meta.url)(mainFile);
  await wait(() => window && handlers.size, "main startup");
  if (errors.length) throw Error(errors.join("\n"));
  const render = await build({
    entryPoints: [path.join(desktop, "src/renderer/index.tsx")],
    bundle: true,
    write: false,
    outdir: desktop,
    jsx: "automatic",
    logLevel: "silent",
  });
  const pre = await build({
    entryPoints: [path.join(desktop, "src/preload.ts")],
    bundle: true,
    write: false,
    platform: "browser",
    plugins: [prePlugin],
    logLevel: "silent",
  });
  browser = await chromium.launch({
    headless: true,
    executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
    args: ["--disable-background-networking", "--clew-qa-run=" + run],
  });
  const mount = async () => {
    page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 1330, height: 870 },
      colorScheme: "light",
    });
    page.on("pageerror", (e) => errors.push(e.message));
    await page.exposeFunction("__invoke", invoke);
    await page.route("**/*", (r) =>
      r.request().url() === "http://peer.fixture.localhost/"
        ? r.fulfill({
            contentType: "text/html",
            body: '<!doctype html><meta charset="utf-8"><div id="root"></div>',
          })
        : r.abort(),
    );
    await page.goto("http://peer.fixture.localhost/");
    await page.addScriptTag({ content: pre.outputFiles[0].text });
    for (const f of render.outputFiles)
      if (f.path.endsWith(".css")) await page.addStyleTag({ content: f.text });
    await page.addScriptTag({
      content: render.outputFiles.find((f) => f.path.endsWith(".js")).text,
    });
    await page.getByTestId("project-open").waitFor();
  };
  await mount();
  selectedDirectories.push(registered);
  await page.getByTestId("project-open").click();
  await page.getByTestId("composer-input").waitFor();
  selectedDirectories.push(source);
  await page.getByTestId("project-open").click();
  await page.getByTestId("composer-input").waitFor();
  await wait(
    async () =>
      (await page
        .locator('.nav-project-row[aria-current="true"]')
        .innerText()) === "source",
    "source selected",
  );
  await page.getByText("fixture", { exact: true }).first().waitFor();
  const input = () => page.getByTestId("composer-input");
  const submit = async (text) => {
    await input().fill(text);
    await wait(() => page.getByTestId("send").isEnabled(), "send enabled");
    await page.getByTestId("send").click();
  };
  await submit("QA_SEED 这是源会话");
  await page.getByText("SOURCE_SEED_OK", { exact: true }).waitFor();
  const sourceTurn = frames.find(
    (f) => f.value?.frame?.event?.type === "turn_started",
  );
  console.log("SEED", JSON.stringify(sourceTurn));
  const sourceThread = await page
    .locator('.thread-row[aria-current="page"]')
    .getAttribute("data-testid");
  const sourceConnection = sourceTurn.value.id;
  const idle = () =>
    wait(
      () =>
        lastState(sourceConnection) === "turn_result" ||
        lastState(sourceConnection) === "turn_stopped",
      "source idle",
    );
  await submit("QA_FIRST 请在另一个目录处理任务并通知我。");
  await page.getByRole("region", { name: "跨会话目录审批" }).waitFor();
  await page.screenshot({ path: path.join(evidence, "approval-light.png") });
  await page.getByRole("button", { name: "登记并创建", exact: true }).click();
  const dispatch = await wait(
    () =>
      frames.find(
        (f) => f.value?.frame?.event?.type === "peer_thread_dispatched",
      ),
    "dispatch",
  );
  console.log("DISPATCH", JSON.stringify(dispatch));
  const event = dispatch.value.frame.event,
    targetId = event.target_thread_id || event.target_thread || event.thread_id;
  await wait(
    () =>
      requests.find((r) =>
        JSON.stringify(r.body.messages).includes("QA_TARGET_FIRST"),
      ),
    "target actual model request",
    15000,
  );
  await wait(
    () => firstToolReady,
    "target actual read_file result and follow-up request",
  );
  await wait(
    () => lastState(sourceConnection) === "turn_result",
    "source dispatch turn finished",
  );
  check(
    "target row visible while target still working",
    await page.getByTestId("thread-" + targetId).isVisible(),
  );
  check(
    "source remains selected before any target navigation",
    (await page
      .locator('.thread-row[aria-current="page"]')
      .getAttribute("data-testid")) === sourceThread,
  );
  const destination = page
    .locator('.peer-destination[data-testid="peer-target-open"]')
    .first();
  await destination.waitFor();
  check(
    "reply-adjacent target link usable without opening tool log",
    await destination.isVisible(),
  );
  check(
    "pending destination does not invent final preview",
    (await destination.locator("small").innerText()) === "已投递 · 暂无结果",
  );
  await input().fill("QA_UNSENT_DRAFT");
  await destination.click();
  await page
    .getByTestId("peer-thread-message")
    .filter({ hasText: "QA_TARGET_FIRST" })
    .waitFor();
  const midCounts = await page
    .locator(".turn-work > [data-ui=disclosure-trigger] > small")
    .allTextContents();
  check(
    "one tool action while final sample pending",
    midCounts.length === 1 && midCounts[0] === "1 项操作",
    { counts: midCounts },
  );
  await page.screenshot({
    path: path.join(evidence, "target-working-light.png"),
  });
  await page
    .getByTestId("peer-thread-message")
    .getByRole("button", { name: "打开来源会话", exact: true })
    .click();
  await wait(
    async () =>
      (await page
        .locator('.thread-row[aria-current="page"]')
        .getAttribute("data-testid")) === sourceThread,
    "source selected before releasing target",
  );
  check(
    "source draft survives target navigation",
    (await input().inputValue()) === "QA_UNSENT_DRAFT",
  );
  releaseFirstTool();
  await wait(
    () =>
      events().some(
        (f) =>
          f.value.frame.event.type === "turn_result" &&
          f.value.frame.event.content === "TARGET_REAL_ANSWER",
      ),
    "target actual final",
    15000,
  );
  await wait(
    () =>
      events().some(
        (f) =>
          f.value.frame.event.type === "turn_result" &&
          f.value.frame.event.content === "SOURCE_NOTIFY_ACK",
      ),
    "one completion receipt resumed source",
    15000,
  );
  await idle();
  await page.waitForTimeout(1200);
  console.log(
    "TARGET_ID",
    targetId,
    "BODY",
    (await page.locator("body").innerText()).slice(-2200),
  );
  const targetRow = page.getByTestId("thread-" + targetId);
  check(
    "approval auto-discovers target row without refresh/navigation",
    await targetRow.isVisible(),
    { targetId },
  );
  check(
    "source selection remains unchanged",
    (await page
      .locator('.thread-row[aria-current="page"]')
      .getAttribute("data-testid")) === sourceThread,
  );
  check(
    "source draft survives background completion",
    (await input().inputValue()) === "QA_UNSENT_DRAFT",
  );
  await page.screenshot({
    path: path.join(evidence, "after-approval-light.png"),
  });
  if (await targetRow.isVisible()) {
    const link = page
      .locator('.peer-destination[data-testid="peer-target-open"]')
      .first();
    check(
      "completed destination shows actual reply preview",
      (await link.innerText()).includes("TARGET_REAL_ANSWER"),
    );
    await link.click();
  } else {
    // Diagnostic continuation is explicit: this does not pass auto-discovery.
    const projects = await invoke("cba:projects");
    const p = projects.find((p) => p.path === target);
    if (!p) throw Error("target absent even main project catalog");
    await page.getByTestId("project-" + p.id).click();
    await targetRow.waitFor();
    await targetRow.click();
  }
  await page.getByText("TARGET_REAL_ANSWER", { exact: true }).first().waitFor();
  await page.waitForTimeout(400);
  const incoming = page
    .getByTestId("peer-thread-message")
    .filter({ hasText: "QA_TARGET_FIRST" });
  check(
    "one incoming durable dispatch visible",
    (await incoming.count()) === 1,
    { count: await incoming.count() },
  );
  await page.screenshot({ path: path.join(evidence, "target-light.png") });
  check(
    "target actually reads its own file",
    requests.some((r) =>
      r.body.messages?.some(
        (m) => m.role === "tool" && content(m).includes("QA_TARGET_FILE"),
      ),
    ),
  );
  check(
    "single actual final answer in target",
    (await page.getByText("TARGET_REAL_ANSWER", { exact: true }).count()) === 1,
  );
  check(
    "incoming body reuses user bubble",
    await incoming
      .first()
      .evaluate(
        (e) =>
          e.matches(".msg.user,.message.user") ||
          !!e.closest(".msg.user,.message.user") ||
          !!e.querySelector(".message.user"),
      ),
  );
  // The target was opened while its Peer turn was still running. A later
  // explicit human turn must acquire ordinary Desktop display eligibility;
  // the earlier Peer turn must never inherit it from being viewed.
  const displayToolNames = [
    "open_in_clew",
    "browser_control",
    "workspace_control",
  ];
  const names = (r) => (r.body.tools || []).map((t) => t.function?.name);
  const firstPeerRequests = requests.filter((r) => {
    const u = [...r.body.messages].reverse().find((m) => m.role === "user");
    return (
      content(u).startsWith("[Peer Thread message;") &&
      content(u).includes("QA_TARGET_FIRST")
    );
  });
  check(
    "viewed Peer turn has no manual Desktop display tools",
    firstPeerRequests.length >= 2 &&
      firstPeerRequests.every((r) =>
        displayToolNames.every((n) => !names(r).includes(n)),
      ),
  );
  await submit("QA_TARGET_HUMAN 请确认这是人工下一轮。");
  const humanNext = await wait(
    () =>
      requests.find((r) => {
        const u = [...r.body.messages].reverse().find((m) => m.role === "user");
        return content(u) === "QA_TARGET_HUMAN 请确认这是人工下一轮。";
      }),
    "explicit human next turn model request",
  );
  check(
    "explicit next human turn has normal Desktop display tools",
    displayToolNames.every((n) => names(humanNext).includes(n)),
    { tools: names(humanNext) },
  );
  await page.getByText("TARGET_HUMAN_NEXT_ROUND_OK", { exact: true }).waitFor();
  check(
    "explicit next human turn visibly completes in same target",
    (await page
      .locator('.thread-row[aria-current="page"]')
      .getAttribute("data-testid")) ===
      "thread-" + targetId,
  );
  await page.screenshot({
    path: path.join(evidence, "target-human-next-light.png"),
  });
  await incoming
    .first()
    .getByRole("button", { name: "打开来源会话", exact: true })
    .click();
  await wait(
    async () =>
      (await page
        .locator('.thread-row[aria-current="page"]')
        .getAttribute("data-testid")) === sourceThread,
    "source navigation",
  );
  check("source jump resolves exact original ID", true);
  const receipts = page
    .getByTestId("peer-thread-message")
    .filter({ hasText: "Peer task completed." });
  check(
    "one completion receipt visible in source",
    (await receipts.count()) === 1,
    { count: await receipts.count() },
  );
  check(
    "completion wakes source exactly once",
    events().filter(
      (f) =>
        f.value.frame.event.type === "peer_thread_message" &&
        f.value.frame.event.is_result,
    ).length === 1,
  );
  check(
    "notification model turn truly sampled",
    requests.some((r) =>
      content(
        [...r.body.messages].reverse().find((m) => m.role === "user"),
      ).includes("[Peer Thread completion receipt;"),
    ),
  );
  await page.getByText("SOURCE_NOTIFY_ACK", { exact: true }).waitFor();
  check("source completion response is also visibly finalized", true);
  // Normal UI theme setting, not a CSS injection.
  await page.getByTestId("settings").click();
  await page.getByRole("tab", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "深色", exact: true }).click();
  await page.getByTestId("settings-back").click();
  await page.screenshot({
    path: path.join(evidence, "source-receipt-dark.png"),
  });
  await idle();
  await submit("QA_REGISTERED 请在已登记目录完成另一任务。");
  const reg = await wait(
    () =>
      events().find(
        (f) =>
          f.value.frame.event.type === "peer_thread_dispatched" &&
          f.value.frame.event.target_repo === registered,
      ),
    "registered dispatch",
  );
  const regId = reg.value.frame.event.target_thread_id;
  await wait(
    () =>
      events().some(
        (f) =>
          f.value.frame.event.type === "turn_result" &&
          f.value.frame.event.peer_dispatch_id ===
            reg.value.frame.event.dispatch_id,
      ),
    "registered final",
  );
  await idle();
  check(
    "registered directory needs no approval",
    (await page.getByRole("region", { name: "跨会话目录审批" }).count()) === 0,
  );
  check(
    "registered target auto-appears",
    await page.getByTestId("thread-" + regId).isVisible(),
  );
  const named = await page.locator(".nav-project-row").allTextContents();
  check(
    "same-name workspaces remain distinct",
    named.filter((n) => n === "same-name").length === 2,
    { labels: named },
  );
  const hints = await page
    .locator(".nav-project-row")
    .evaluateAll((es) =>
      es.filter((e) => e.textContent === "same-name").map((e) => e.title),
    );
  check(
    "same-name workspace exact paths discoverable",
    hints.some((t) => t.includes(target)) &&
      hints.some((t) => t.includes(registered)),
    { hints },
  );
  await page.getByTestId("thread-" + regId).click();
  await page.getByText("TARGET_REAL_ANSWER", { exact: true }).waitFor();
  check(
    "second target correct exact ID and body",
    (await page
      .locator('.thread-row[aria-current="page"]')
      .getAttribute("data-testid")) ===
      "thread-" + regId &&
      (await page
        .getByTestId("peer-thread-message")
        .filter({ hasText: "QA_TARGET_REGISTERED" })
        .count()) === 1,
  );
  await page
    .getByTestId("peer-thread-message")
    .getByRole("button", { name: "打开来源会话", exact: true })
    .click();
  await wait(
    async () =>
      (await page
        .locator('.thread-row[aria-current="page"]')
        .getAttribute("data-testid")) === sourceThread,
    "source selected after second target",
  );
  await page
    .getByText("QA_REGISTERED 请在已登记目录完成另一任务。", { exact: true })
    .waitFor();
  await idle();
  await submit("QA_DENIED 请在新目录完成任务。");
  await page.getByRole("region", { name: "跨会话目录审批" }).waitFor();
  await page.getByRole("button", { name: "拒绝", exact: true }).click();
  await idle();
  check(
    "denied directory not registered or visible",
    !(await invoke("cba:projects")).some((p) => p.path === denied) &&
      !events().some(
        (f) =>
          f.value.frame.event.type === "peer_thread_dispatched" &&
          f.value.frame.event.target_repo === denied,
      ),
  );
  check(
    "denial never starts target model",
    !requests.some((r) =>
      content(
        [...r.body.messages].reverse().find((m) => m.role === "user"),
      ).includes("QA_TARGET_DENIED"),
    ),
  );
  await submit("QA_STOPPED 请在新目录完成任务。");
  await page.getByRole("region", { name: "跨会话目录审批" }).waitFor();
  await page.getByTestId("stop").click();
  await page
    .getByRole("region", { name: "跨会话目录审批" })
    .waitFor({ state: "hidden" });
  check(
    "Stop cancels pending directory and no target dispatch",
    !(await invoke("cba:projects")).some((p) => p.path === stopped) &&
      !events().some(
        (f) =>
          f.value.frame.event.type === "peer_thread_dispatched" &&
          f.value.frame.event.target_repo === stopped,
      ),
  );
  // A user removed project must be re-admitted only by a new exact approval.
  selectedDirectories.push(removed);
  await page.getByTestId("project-open").click();
  await wait(
    async () =>
      (await page
        .locator('.nav-project-row[aria-current="true"]')
        .innerText()) === "removed",
    "removed candidate selected",
  );
  const removedProject = (await invoke("cba:projects")).find(
    (p) => p.path === removed,
  );
  await page.getByTestId("project-menu-" + removedProject.id).click();
  await page.getByRole("menuitem", { name: "从桌面移除", exact: true }).click();
  await page.getByTestId("project-remove-confirm").click();
  await page
    .getByTestId("project-" + removedProject.id)
    .waitFor({ state: "hidden" });
  await page.getByTestId(sourceThread).click();
  await wait(
    async () =>
      (await page
        .locator('.thread-row[aria-current="page"]')
        .getAttribute("data-testid")) === sourceThread,
    "source back from project remove",
  );
  await page
    .getByText("QA_STOPPED 请在新目录完成任务。", { exact: true })
    .waitFor();
  await submit("QA_REMOVED 请在此前移除的目录处理任务。");
  await page.getByRole("region", { name: "跨会话目录审批" }).waitFor();
  await page.getByRole("button", { name: "登记并创建", exact: true }).click();
  const readd = await wait(
    () =>
      events().find(
        (f) =>
          f.value.frame.event.type === "peer_thread_dispatched" &&
          f.value.frame.event.target_repo === removed,
      ),
    "re-admitted dispatch",
  );
  await wait(
    () =>
      events().some(
        (f) =>
          f.value.frame.event.type === "turn_result" &&
          f.value.frame.event.peer_dispatch_id ===
            readd.value.frame.event.dispatch_id,
      ),
    "re-admitted completed",
  );
  check(
    "exact approval re-admits user-removed project and target without refresh",
    (await page.getByTestId("project-" + removedProject.id).isVisible()) &&
      (await page
        .getByTestId("thread-" + readd.value.frame.event.target_thread_id)
        .isVisible()),
  );
  await page.getByTestId("thread-" + targetId).click();
  await page.getByText("TARGET_REAL_ANSWER", { exact: true }).waitFor();
  await page.screenshot({ path: path.join(evidence, "target-dark.png") });
  // Use the product's refresh affordance; a detached page without Electron's
  // destruction lifecycle is not a valid Desktop reload simulation.
  await page.getByTestId("projects-refresh").click();
  await page.getByText("TARGET_REAL_ANSWER", { exact: true }).waitFor();
  check(
    "sidebar refresh keeps one incoming and one answer",
    (await page
      .getByTestId("peer-thread-message")
      .filter({ hasText: "QA_TARGET_FIRST" })
      .count()) === 1 &&
      (await page.getByText("TARGET_REAL_ANSWER", { exact: true }).count()) ===
        1,
  );
  await page.screenshot({
    path: path.join(evidence, "sidebar-refreshed-dark.png"),
  });
  app.emit("before-quit", { preventDefault() {} });
  await wait(() => exited, "first main shutdown", 10000);
  await page.close();
  const requestCount = requests.length,
    frameCount = frames.length;
  app.removeAllListeners();
  handlers.clear();
  exited = false;
  const req = createRequire(import.meta.url);
  delete req.cache[req.resolve(mainFile)];
  req(mainFile);
  await wait(() => handlers.size > 0, "main cold restart");
  await mount();
  await page.getByText("TARGET_REAL_ANSWER", { exact: true }).waitFor();
  check(
    "app cold reopen keeps single incoming and answer",
    (await page
      .getByTestId("peer-thread-message")
      .filter({ hasText: "QA_TARGET_FIRST" })
      .count()) === 1 &&
      (await page.getByText("TARGET_REAL_ANSWER", { exact: true }).count()) ===
        1,
  );
  await page.waitForTimeout(400);
  check(
    "cold reopen does not resample finished or stopped work",
    requests.length === requestCount,
    { before: requestCount, after: requests.length },
  );
  check(
    "registered projects survive restart; denied and stopped absent",
    (await invoke("cba:projects")).filter((p) =>
      [source, target, registered].includes(p.path),
    ).length === 3 &&
      !(await invoke("cba:projects")).some((p) =>
        [denied, stopped].includes(p.path),
      ),
  );
  await page.screenshot({
    path: path.join(evidence, "app-cold-reopen-dark.png"),
  });
  check(
    "no native window activation requested",
    !osCalls.some((c) =>
      ["show", "focus", "restore", "webContents.focus"].includes(c),
    ),
    { osCalls },
  );
  check(
    "page has no horizontal overflow",
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  );
  check("renderer runtime has no JS exceptions", errors.length === 0, {
    errors,
  });
  await save();
} catch (e) {
  if (page && !page.isClosed()) {
    console.log("ERROR_BODY", await page.locator("body").innerText());
    await page.screenshot({ path: path.join(evidence, "failure.png") });
  }
  errors.push(e.stack || String(e));
  console.error(e);
  await save();
  process.exitCode = 1;
} finally {
  releaseFirstTool();
  try {
    app.emit("before-quit", { preventDefault() {} });
    await wait(() => exited, "main orderly quit", 10000);
  } catch (e) {
    errors.push("shutdown " + e.message);
  }
  await browser?.close().catch(() => {});
  model.closeAllConnections?.();
  await new Promise((r) => model.close(r));
  const owned = () =>
    execFileSync("ps", ["-axo", "pid=,ppid=,command="], { encoding: "utf8" })
      .split("\n")
      .filter((l) => l.includes(run) && !l.includes("ps -axo"));
  await wait(() => owned().length === 0, "task children drained", 10000).catch(
    (e) => errors.push(e.message),
  );
  const ps = owned();
  check("no task-owned process remains", ps.length === 0, { processes: ps });
  await save();
  if (!ps.length) await rm(run, { recursive: true, force: true });
}
console.log("EVIDENCE " + evidence);
if (errors.length || checks.some((c) => !c.ok)) process.exitCode = 1;
