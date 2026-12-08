// macOS Dev Electron + real Rust + loopback. Intercepts Notification.show in
// this test process; does NOT exercise macOS permission, banners, or delivery.
// From an independent development checkout with npm dependencies installed:
//   CLEW_QA_ALLOW_DEV_BUILD=1 CLEW_QA_TMPDIR=/absolute/scratch/runs \
//   CLEW_QA_CARGO_HOME=/absolute/isolated/cargo-cache \
//   CLEW_QA_RUST_BIN=/absolute/native/toolchain/bin \
//   node test/e2e/desktop-notifications-check.mjs [--artifacts /absolute/scratch/results]
// Cargo cache must already contain the locked registry and Git dependencies.
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { chmod, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createServer, request } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { _electron } from "playwright-core";
import { beforeText, newFixture, question, receipt } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const scratch = process.env.CLEW_QA_TMPDIR;
const cargo = process.env.CLEW_QA_CARGO_HOME;
const rustBin = process.env.CLEW_QA_RUST_BIN;
const npm =
  process.env.CLEW_QA_NPM ?? path.join(path.dirname(process.execPath), "npm");
const arg = process.argv.indexOf("--artifacts");
const artifacts = arg < 0 ? undefined : process.argv[arg + 1];
assert.equal(
  process.platform,
  "darwin",
  "this fixture qualifies the macOS Dev app only",
);
assert.equal(
  process.env.CLEW_QA_ALLOW_DEV_BUILD,
  "1",
  "npm run dev builds ignored output in this independent development checkout",
);
for (const p of [
  scratch,
  cargo,
  rustBin,
  npm,
  ...(arg < 0 ? [] : [artifacts]),
]) {
  assert(path.isAbsolute(p ?? ""), "set the absolute QA paths described above");
}
assert(
  !path
    .resolve(cargo)
    .startsWith(path.resolve(process.env.HOME, ".cargo") + path.sep),
);
assert.notEqual(path.resolve(cargo), path.resolve(process.env.HOME, ".cargo"));
await mkdir(scratch, { recursive: true });
if (artifacts) await mkdir(artifacts, { recursive: true });
const f = await newFixture();
const calls = [],
  gates = new Map(),
  fixtureErrors = [],
  pageErrors = [],
  checks = [];
const quiet = 300;
const initialPrompt = "QA NOTICE PRIVATE TITLE: opt-in was never enabled.";
const foregroundPrompt =
  "QA NOTICE PRIVATE TITLE: front window suppresses delivery.";
const modalPrompt =
  "QA NOTICE PRIVATE TITLE: owned native modal suppresses delivery.";
const backgroundPrompt =
  "QA NOTICE PRIVATE TITLE: second project handles the successful turn.";
const failurePrompt = "QA NOTICE PRIVATE TITLE: backend refused the turn.";
const failureCanary = "QA_RESPONDER_FAILURE_PRIVATE_CANARY";
const configPath = path.join(f.home, ".clew", "config.json");
const localPath = path.join(f.userData, "desktop-state-v1.json");
let gateway, app, page;
const note = (name, evidence = {}) => {
  checks.push({ name, ...evidence });
  console.log("PASS", name, JSON.stringify(evidence));
};
const by = (id) => page.getByTestId(id);
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const history = () => page.getByLabel("会话记录", { exact: true });
const ask = () =>
  page.getByRole("group", { name: "待审批的操作", exact: true });
const settings = () => by("settings-page");
const pref = () => by("settings-background-notifications");
const tick = () => app.evaluate(() => globalThis.qaNotice.read());
const count = async () => (await tick()).length;
const rawPosts = () => calls.length;
async function until(fn, description, ms = 11000) {
  const deadline = Date.now() + ms;
  for (;;) {
    const value = await fn();
    if (value) return value;
    if (Date.now() >= deadline) throw Error("Timed out: " + description);
    await sleep(35);
  }
}
function trap(prompt, outcome = "forward") {
  assert(!gates.has(prompt), "one loopback gate per fixture prompt");
  const g = Promise.withResolvers();
  gates.set(prompt, { outcome, ...g });
  return () => g.resolve();
}
async function setupGateway() {
  const config = JSON.parse(await readFile(configPath, "utf8"));
  const upstream = new URL(config.models.services.qa.base_url);
  assert.equal(upstream.hostname, "127.0.0.1");
  gateway = createServer(async (req, res) => {
    try {
      assert.equal(req.socket.remoteAddress, "127.0.0.1");
      assert.equal(
        req.headers.authorization,
        undefined,
        "no authenticating data may enter this fixture",
      );
      assert(
        (req.method === "POST" && req.url === "/v1/chat/completions") ||
          (req.method === "GET" && req.url === "/v1/models"),
      );
      const chunks = [];
      let size = 0;
      for await (const chunk of req) {
        size += chunk.length;
        assert(size < 8 * 1024 * 1024);
        chunks.push(chunk);
      }
      const bytes = Buffer.concat(chunks);
      if (req.method === "POST") {
        const { messages } = JSON.parse(bytes);
        const prompt = messages.findLast((m) => m.role === "user")?.content;
        const tool = messages.at(-1)?.role === "tool";
        calls.push({ prompt, tool });
        const gate = !tool && gates.get(prompt);
        if (gate) {
          await gate.promise;
          if (res.destroyed) return;
          if (gate.outcome === "fail") {
            res.writeHead(400, { "Content-Type": "application/json" });
            res.end(
              JSON.stringify({
                error: {
                  message: failureCanary,
                  type: "invalid_request_error",
                  code: "invalid_request_error",
                },
              }),
            );
            return;
          }
        }
      }
      const proxy = request(
        new URL(req.url, upstream.origin),
        {
          method: req.method,
          headers: {
            ...(req.method === "POST"
              ? {
                  "Content-Type": "application/json",
                  "Content-Length": bytes.length,
                }
              : {}),
          },
        },
        (answer) => {
          if (res.destroyed) {
            answer.destroy();
            return;
          }
          res.writeHead(answer.statusCode, answer.headers);
          answer.pipe(res);
        },
      );
      proxy.on("error", (e) => {
        if (res.destroyed) return;
        fixtureErrors.push(e.message);
        if (!res.headersSent) res.writeHead(500);
        res.end();
      });
      res.on("close", () => proxy.destroy());
      proxy.end(bytes);
    } catch (e) {
      fixtureErrors.push(e.message);
      if (!res.headersSent) res.writeHead(500);
      res.end();
    }
  });
  await new Promise((resolve, reject) => {
    gateway.once("error", reject);
    gateway.listen(0, "127.0.0.1", resolve);
  });
  config.models.services.qa.base_url =
    "http://127.0.0.1:" + gateway.address().port + "/v1";
  const bytes = JSON.stringify(config);
  await writeFile(configPath, bytes);
  return bytes;
}
async function winState() {
  return app.evaluate(({ BrowserWindow }) => {
    const main = globalThis.qaNotice.main;
    const focused = BrowserWindow.getFocusedWindow();
    return {
      visible: main.isVisible(),
      focused: main.isFocused(),
      minimized: main.isMinimized(),
      ownedFocused: Boolean(focused?.isVisible() && !focused?.isMinimized()),
      modalFocused: focused === globalThis.qaNotice.modal && Boolean(focused),
    };
  });
}
async function front() {
  await app.evaluate(({ app }) => {
    const w = globalThis.qaNotice.main;
    if (w.isMinimized()) w.restore();
    w.show();
    app.focus({ steal: true });
    w.focus();
    w.webContents.focus();
  });
  await until(async () => {
    const w = await winState();
    return w.visible && w.focused && !w.minimized;
  }, "native main window foreground observed");
}
async function background() {
  await app.evaluate(() => globalThis.qaNotice.main.hide());
  await until(async () => {
    const w = await winState();
    return !w.visible && !w.focused && !w.ownedFocused;
  }, "native main window hidden and no app-owned foreground window");
}
async function modal() {
  await app.evaluate(async ({ BrowserWindow }) => {
    const q = globalThis.qaNotice;
    const owned = new BrowserWindow({
      parent: q.main,
      modal: true,
      show: false,
      width: 320,
      height: 150,
      webPreferences: {
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
      },
    });
    q.modal = owned;
    await owned.loadURL("data:text/plain,Clew%20QA%20isolated%20child%20window");
    owned.show();
    owned.focus();
  });
  await until(async () => {
    const w = await winState();
    return w.visible && w.ownedFocused && w.modalFocused;
  }, "actual owned native modal is foreground");
}
async function stopModal() {
  await app.evaluate(() => {
    globalThis.qaNotice.modal?.destroy();
    globalThis.qaNotice.modal = null;
  });
  await front();
}
async function installTap() {
  return app.evaluate(({ BrowserWindow, Notification, dialog }) => {
    const proto = Notification.prototype;
    const realShow = proto.show;
    if (typeof realShow !== "function")
      throw Error("Electron Notification.show unavailable");
    const supported = Notification.isSupported();
    const main = BrowserWindow.getAllWindows()[0];
    const rows = [],
      refs = [];
    const fields = [
      "title",
      "body",
      "subtitle",
      "silent",
      "sound",
      "hasReply",
      "replyPlaceholder",
      "closeButtonText",
      "urgency",
      "timeoutType",
      "toastXml",
      "groupTitle",
      "groupId",
      "id",
      "actions",
    ];
    const fakeShow = function () {
      const payload = {};
      for (const key of fields) {
        const v = this[key];
        if (
          typeof v === "string" ||
          typeof v === "boolean" ||
          typeof v === "number"
        )
          payload[key] = v;
        else if (key === "actions" && Array.isArray(v))
          payload[key] = v.map((a) => ({ type: a.type, text: a.text }));
      }
      if (typeof payload.title !== "string" || typeof payload.body !== "string")
        throw Error("not observing constructed notification text");
      const focused = BrowserWindow.getFocusedWindow();
      rows.push({
        payload,
        ownedFocused: Boolean(focused?.isVisible() && !focused?.isMinimized()),
        mainVisible: main.isVisible(),
        mainFocused: main.isFocused(),
      });
      refs.push(this);
      // Intentionally never call the native original or request OS permission.
    };
    proto.show = fakeShow;
    if (proto.show !== fakeShow)
      throw Error("could not replace Notification show safely");
    globalThis.qaNotice = {
      main,
      modal: null,
      nextFolder: null,
      read: () => rows,
      activate: (index) => {
        if (!refs[index]) throw Error("test notification does not exist");
        return refs[index].emit("click");
      },
    };
    dialog.showOpenDialog = async () => {
      const folder = globalThis.qaNotice.nextFolder;
      if (!folder) throw Error("no isolated directory fixture selected");
      return { canceled: false, filePaths: [folder] };
    };
    return { supported, tapInstalled: true };
  });
}
async function openProject(folder) {
  await app.evaluate((_electron, folder) => {
    globalThis.qaNotice.nextFolder = folder;
  }, folder);
  await by("project-open").click();
  const button = nav().getByRole("button", {
    name: path.basename(folder),
    exact: true,
  });
  await button.waitFor();
  const projectId = (await button.getAttribute("data-testid")).slice(
    "project-".length,
  );
  await until(
    async () => (await button.getAttribute("aria-current")) === "true",
    "fixture project selected",
  );
  return projectId;
}
async function openGeneral() {
  await by("settings").click();
  await settings()
    .locator('[aria-controls="cba-settings-panel-general"]')
    .click();
  await pref().waitFor();
}
async function leaveSettings() {
  await by("settings-back").click();
  await settings().waitFor({ state: "hidden" });
}
async function emitPrompt(prompt) {
  await by("new-thread").first().click();
  await by("composer-input").fill(prompt);
  await by("send").click();
  await until(
    () => calls.some((r) => r.prompt === prompt && !r.tool),
    "real model HTTP request gated: " + prompt,
  );
}
async function durable(prompt, terminal) {
  const root = path.join(f.home, ".clew", "threads");
  return until(
    async () => {
      for (const part of await readdir(root, { withFileTypes: true })) {
        if (!part.isDirectory()) continue;
        for (const file of await readdir(path.join(root, part.name))) {
          if (!file.endsWith(".jsonl")) continue;
          const s = await readFile(path.join(root, part.name, file), "utf8");
          let rows;
          try {
            rows = s.trimEnd().split("\n").filter(Boolean).map(JSON.parse);
          } catch (e) {
            if (e instanceof SyntaxError) continue; // live append has not finished
            throw e;
          }
          const input = rows.find((r) => r.content === prompt);
          if (
            !input ||
            (terminal &&
              !rows.some(
                (r) =>
                  r.event === terminal &&
                  r.turn_id === input.turn_id &&
                  r.session_id === input.session_id,
              ))
          )
            continue;
          return rows[0].thread_id;
        }
      }
      return false;
    },
    "Rust JSONL matches " + prompt + " / " + terminal,
  );
}
async function go(project, id, prompt) {
  await nav()
    .getByTestId("project-" + project)
    .click();
  await nav()
    .getByTestId("thread-" + id)
    .click();
  await history().getByText(prompt, { exact: true }).waitFor();
}
async function remain(n) {
  await sleep(quiet);
  assert.equal(
    await count(),
    n,
    "suppressed/history notification unexpectedly delivered",
  );
}
async function notice(index, body, privateValues) {
  const notices = await until(async () => {
    const rows = await tick();
    return rows.length > index && rows;
  }, "host emitted the native notification candidate");
  assert.equal(notices.length, index + 1);
  const { payload, ownedFocused, mainVisible, mainFocused } = notices[index];
  assert.deepEqual(
    [payload.title, payload.body, payload.silent],
    ["Clew Desktop", body, true],
  );
  assert.equal(ownedFocused, false);
  assert.equal(mainVisible, false);
  assert.equal(mainFocused, false);
  const raw = JSON.stringify(payload);
  for (const value of [
    ...privateValues,
    f.root,
    f.repo,
    f.worktree,
    "review.txt",
    question,
    failureCanary,
    "QA NOTICE PRIVATE TITLE",
  ]) {
    assert(
      !raw.includes(value),
      "private fixture content escaped into notification field",
    );
  }
  assert(
    !payload.hasReply && !payload.replyPlaceholder && !payload.actions?.length,
    "system notification must not expose approval or reply actions",
  );
}
async function activate(index, project, id, prompt) {
  const before = rawPosts();
  const listener = await app.evaluate(
    (_electron, index) => globalThis.qaNotice.activate(index),
    index,
  );
  assert(listener, "native instance has a click handler");
  await history().getByText(prompt, { exact: true }).waitFor();
  await until(async () => {
    const w = await winState();
    return w.visible && w.focused && !w.minimized;
  }, "click restores actual native foreground without QA refocus");
  await until(
    async () =>
      (await nav()
        .getByTestId("project-" + project)
        .getAttribute("aria-current")) === "true",
    "correct project opened",
  );
  assert.equal(
    await nav()
      .getByTestId("thread-" + id)
      .getAttribute("aria-current"),
    "page",
  );
  assert.equal(
    rawPosts(),
    before,
    "notification activation must not start or approve a turn",
  );
}

try {
  const configBytes = await setupGateway();
  const stagedHead = f.git("rev-parse", "HEAD");
  const stagedState = f.git("status", "--porcelain", "--untracked-files=all");
  const wrapper = path.join(f.root, "npm-dev");
  const quote = (s) => "'" + s.replace(/'/g, "'\\''") + "'";
  await writeFile(
    wrapper,
    "#!/bin/sh\nexec " + quote(npm) + ' run dev -- "$@"\n',
  );
  await chmod(wrapper, 0o755);
  app = await _electron.launch({
    executablePath: wrapper,
    args: ["--user-data-dir=" + f.userData],
    cwd: desktop,
    timeout: 260000,
    env: {
      ...f.env,
      CARGO_HOME: cargo,
      CARGO_NET_OFFLINE: "true",
      npm_config_offline: "true",
      npm_config_cache: path.join(f.root, "npm-cache"),
      PATH: [
        rustBin,
        path.dirname(npm),
        path.dirname(process.execPath),
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
      ].join(path.delimiter),
    },
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(9500);
  page.on("pageerror", (e) => pageErrors.push(e.message));
  const capability = await installTap();
  assert(
    capability.supported,
    "Dev Electron claims no notification support; no OS permission was changed and the native path cannot be established",
  );
  await front();
  const first = await openProject(f.repo);
  await openGeneral();
  assert.equal(
    await pref().isChecked(),
    false,
    "legacy/clean UI state defaults to off",
  );
  await leaveSettings();
  let release = trap(initialPrompt);
  await emitPrompt(initialPrompt);
  await background();
  release();
  const firstId = await durable(initialPrompt, "turn_completed");
  await history().getByText(receipt, { exact: true }).waitFor();
  await remain(0);
  await front();
  await openGeneral();
  await pref().click();
  await until(() => pref().isChecked(), "host confirmed true preference");
  await leaveSettings();
  await remain(0);
  note(
    "missing setting defaults off; authentic background completion never backfills on opt-in",
  );

  release = trap(foregroundPrompt);
  await emitPrompt(foregroundPrompt);
  // With another conversation selected, foreground is a property of the
  // actual app window, not the current conversation.
  await go(first, firstId, initialPrompt);
  assert((await winState()).focused);
  release();
  await durable(foregroundPrompt, "turn_completed");
  await history().getByText(receipt, { exact: true }).waitFor();
  await remain(0);
  release = trap(modalPrompt);
  await emitPrompt(modalPrompt);
  await modal();
  release();
  await durable(modalPrompt, "turn_completed");
  await remain(0);
  await stopModal();
  note(
    "opt-in still suppresses completion for actual focused main or owned native modal",
  );

  const second = await openProject(f.worktree);
  release = trap(backgroundPrompt);
  await emitPrompt(backgroundPrompt);
  const secondId = await durable(backgroundPrompt);
  assert.notEqual(firstId, secondId);
  await go(first, firstId, initialPrompt);
  await background();
  release();
  await durable(backgroundPrompt, "turn_completed");
  await notice(0, "本轮已完成", [
    first,
    second,
    firstId,
    secondId,
    backgroundPrompt,
  ]);
  await remain(1);
  await activate(0, second, secondId, backgroundPrompt);
  await until(
    () => releaseState(page, "ready").isVisible(),
    "successful native turn can release writer",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await go(first, firstId, initialPrompt);
  await go(second, secondId, backgroundPrompt);
  await remain(1);
  note(
    "gated real background success delivers once; click selects exact other project and original thread; rereading history cannot replay it",
  );

  release = trap(question);
  await go(first, firstId, initialPrompt);
  await emitPrompt(question);
  const askId = await durable(question);
  await go(second, secondId, backgroundPrompt);
  await background();
  release();
  await notice(1, "有操作等待审批", [first, second, askId]);
  assert(!calls.some((r) => r.prompt === question && r.tool));
  await activate(1, first, askId, question);
  await ask().waitFor();
  assert.match(
    await ask().getByRole("heading").first().innerText(),
    /review\.txt/,
  );
  assert.equal(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    beforeText,
  );
  assert(!calls.some((r) => r.prompt === question && r.tool));
  if (artifacts)
    await page.screenshot({
      path: path.join(
        artifacts,
        "01-native-click-returned-to-pending-approval.png",
      ),
      animations: "disabled",
    });
  await ask().getByTestId("approve-deny").click();
  await ask().waitFor({ state: "hidden" });
  await durable(question, "turn_completed");
  // Once denied, the resulting real turn may complete normally. It ended in
  // the foreground and must not add a second notice.
  await remain(2);
  note(
    "real background Ask has only generic silent payload; click returns to pending item without a tool decision or a file write",
  );

  release = trap(failurePrompt, "fail");
  await emitPrompt(failurePrompt);
  await background();
  release();
  await durable(failurePrompt, "turn_failed");
  await remain(2);
  await front();
  await openGeneral();
  assert(await pref().isChecked());
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "02-opt-in-in-general-settings.png"),
      animations: "disabled",
    });
  const local = JSON.parse(await readFile(localPath, "utf8"));
  assert(
    local.ui?.backgroundNotifications === true,
    "host persisted boolean state",
  );
  assert.equal(await readFile(configPath, "utf8"), configBytes);
  assert.equal(f.git("rev-parse", "HEAD"), stagedHead);
  assert.equal(
    f.git("status", "--porcelain", "--untracked-files=all"),
    stagedState,
  );
  assert.deepEqual(pageErrors, []);
  assert.deepEqual(f.errors, []);
  assert.deepEqual(fixtureErrors, []);
  note(
    "authentic background failure is not success; preference is persisted and no repository/provider configuration changed",
  );
  const summary = {
    realNpmDev: true,
    realRust: true,
    systemBannerVerified: false,
    nativePlatformSupported: capability.supported,
    checks,
  };
  if (artifacts)
    await writeFile(
      path.join(artifacts, "results.json"),
      JSON.stringify(summary, null, 2) + "\n",
    );
  console.log(JSON.stringify(summary));
} catch (e) {
  if (page) {
    console.error(
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-3200),
    );
    if (artifacts)
      await page
        .screenshot({ path: path.join(artifacts, "failure.png") })
        .catch(() => {});
  }
  throw e;
} finally {
  for (const gate of gates.values()) gate.resolve();
  if (app) await app.close().catch(() => {});
  if (gateway) {
    gateway.closeAllConnections();
    await new Promise((resolve) => gateway.close(resolve));
  }
  await f.clean();
}
