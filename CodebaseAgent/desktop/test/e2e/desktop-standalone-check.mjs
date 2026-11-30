import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createServer } from "node:http";
import {
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rm,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { _electron } from "playwright-core";
import { setTimeout as sleep } from "node:timers/promises";

const arg = (key) => {
  const i = process.argv.indexOf(key);
  assert(i >= 0 && process.argv[i + 1], key);
  return path.resolve(process.argv[i + 1]);
};
// Real packaged-app smoke: a fresh synthetic HOME (never the user's) and
// no external CLI/credentials. The test can write only to its own temporary
// subdirectory and the explicitly requested disposable screenshot directory.
assert.equal(process.platform, "darwin", "macOS graphical session required");
const bin = arg("--packaged");
const out = arg("--artifacts");
const recovery = process.argv.includes("--project-first");
const P = "/usr/bin:/bin:/usr/sbin:/sbin";
const scratch = process.env.CBA_QA_TMPDIR;
assert(
  scratch && path.isAbsolute(scratch),
  "Set an absolute disposable CBA_QA_TMPDIR",
);
const root = await mkdtemp(path.join(scratch, "cold-native-"));
const home = path.join(root, "home"),
  gitRepo = path.join(root, "solo-demo"),
  appData = path.join(root, "app-data"),
  temp = path.join(root, "tmp"),
  conf = path.join(home, ".cba", "config.json"),
  review = path.join(gitRepo, "review.txt");
const env = {
  HOME: home,
  PATH: P,
  TMPDIR: temp,
  TMP: temp,
  TEMP: temp,
  USER: "fixture-isolated",
  SHELL: "/bin/zsh",
  LANG: "en_US.UTF-8",
  GIT_CONFIG_NOSYSTEM: "1",
};
const readConf = () =>
  readFile(conf, "utf8").catch((e) => {
    if (e.code === "ENOENT") return null;
    throw e;
  });
const fixedDraft = "QA request review before changing one fixture file.";
const restoredDraft =
  "QA continue the original durable conversation after restoring it.";
const before = "before approved change\n",
  after = "after approved change\n";
const modelName = "Desktop Isolated Fixture Model",
  serviceName = "Desktop Isolated Fixture Service";
const serverFaults = [],
  rendererFaults = [],
  wire = [],
  results = [];
let app, page;
let probePass = false;
function mark(name, details = {}) {
  results.push(name);
  console.log("PASS", name, JSON.stringify(details));
}
async function wait(check, label, ms = 9500) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const r = await check();
    if (r) return r;
    await sleep(40);
  }
  throw Error("Waiting for " + label);
}
function cmd(...args) {
  const r = spawnSync(args[0], args.slice(1), {
    cwd: gitRepo,
    env,
    encoding: "utf8",
  });
  assert.equal(r.status, 0, r.stderr);
  return r.stdout;
}
const git = (...args) => cmd("/usr/bin/git", ...args);
const server = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert.equal(req.headers.authorization, undefined);
    assert.equal(req.url, "/v1/chat/completions");
    assert.equal(req.method, "POST");
    let raw = "";
    for await (const part of req) {
      raw += part;
      assert(raw.length < 4 * 1024 * 1024);
    }
    const body = JSON.parse(raw);
    assert.equal(body.model, "fixture-first-model");
    const user = body.messages?.findLast((m) => m.role === "user")?.content;
    const toolReply = body.messages?.at(-1)?.role === "tool";
    assert.equal(typeof user, "string");
    const isProbe = user.includes("17乘23");
    wire.push({ isProbe, user, toolReply });
    const wrap = (delta, fin) => ({
      id: "fixture",
      object: "chat.completion.chunk",
      created: 1,
      model: body.model,
      choices: [{ index: 0, delta, finish_reason: fin }],
    });
    let delta,
      reason = "stop";
    if (isProbe) {
      assert(!body.tools || body.tools.length === 0);
      assert(
        !raw.includes(fixedDraft) &&
          !raw.includes(restoredDraft) &&
          !raw.includes("review.txt"),
        "probe is isolated from conversations and project",
      );
      delta = {
        role: "assistant",
        content: probePass ? "391" : "incorrect synthetic answer",
      };
    } else if (user === fixedDraft && !toolReply) {
      assert(body.tools?.some((t) => t.function?.name === "apply_patch"));
      const patch =
        "*** Begin Patch\n*** Update File: review.txt\n@@\n-before approved change\n+after approved change\n*** End Patch";
      delta = {
        role: "assistant",
        tool_calls: [
          {
            index: 0,
            id: "qa-one-file",
            type: "function",
            function: {
              name: "apply_patch",
              arguments: JSON.stringify({
                patch,
                sandbox_permissions: "use_additional",
                justification:
                  "QA: explicit review of this one isolated local edit before writing; no network needed.",
              }),
            },
          },
        ],
      };
      reason = "tool_calls";
    } else if (user === fixedDraft && toolReply) {
      delta = { role: "assistant", content: "QA approved file was updated." };
    } else if (user === restoredDraft) {
      assert(
        raw.includes(fixedDraft),
        "original history is sent when reopening",
      );
      delta = {
        role: "assistant",
        content: "QA restored original conversation answered.",
      };
    } else throw Error("unexpected loopback prompt");
    if (body.stream === true) {
      res.setHeader("Content-Type", "text/event-stream");
      res.end(
        "data: " + JSON.stringify(wrap(delta, reason)) + "\n\ndata: [DONE]\n\n",
      );
    } else {
      assert(!delta.tool_calls, "actual selected chat tool path should stream");
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          id: "fixture",
          object: "chat.completion",
          created: 1,
          model: body.model,
          choices: [{ index: 0, message: delta, finish_reason: reason }],
        }),
      );
    }
  } catch (e) {
    serverFaults.push(e.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});

try {
  for (const dir of [home, gitRepo, appData, temp, out])
    await mkdir(dir, { recursive: true });
  assert.deepEqual(await readdir(home), []);
  const lookup = spawnSync(
    "/bin/sh",
    ["-c", "command -v codebase-agent || command -v cba"],
    { cwd: gitRepo, env },
  );
  assert.equal(lookup.status, 1);
  assert.equal(await readConf(), null);
  await writeFile(review, before);
  git("init", "-q");
  git("add", "review.txt");
  git(
    "-c",
    "user.name=Fixture QA",
    "-c",
    "user.email=fixture@example.invalid",
    "commit",
    "-qm",
    "Disposable fixture before the native test",
  );
  await new Promise((ok, bad) => {
    server.once("error", bad);
    server.listen(0, "127.0.0.1", ok);
  });
  const endpoint = "http://127.0.0.1:" + server.address().port + "/v1";
  const launch = async () => {
    app = await _electron.launch({
      executablePath: bin,
      args: ["--user-data-dir=" + appData],
      env,
      cwd: gitRepo,
      timeout: 22000,
    });
    page = await app.firstWindow({ timeout: 15000 });
    page.setDefaultTimeout(11000);
    page.on("pageerror", (e) => rendererFaults.push(e.message));
    await app.evaluate(({ dialog }, repo) => {
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [repo],
      });
      globalThis.qaNativeConfirm = { mode: "cancel", seen: [] };
      dialog.showMessageBox = async (_parent, opts) => {
        const row = {
          message: opts.message,
          title: opts.title,
          detail: opts.detail,
          buttons: opts.buttons,
          cancelId: opts.cancelId,
        };
        globalThis.qaNativeConfirm.seen.push(row);
        const [other] = opts.buttons
          .map((_, i) => i)
          .filter((i) => i !== opts.cancelId);
        return {
          response:
            globalThis.qaNativeConfirm.mode === "continue"
              ? other
              : opts.cancelId,
          checkboxChecked: false,
        };
      };
    }, gitRepo);
  };
  await launch();
  const by = (id) => page.getByTestId(id);
  const input = () => by("composer-input");
  const models = () => by("model-management");
  const form = () => by("model-setup-form");
  const save = () => by("model-setup-save");
  const notice = () => by("model-setup-notice");
  const row = () => by("model-setup-row").filter({ hasText: modelName });
  const close = async (el) => {
    await page.keyboard.press("Escape");
    await el.waitFor({ state: "hidden" });
  };
  const openProject = async () => {
    await by("project-open").click();
    await wait(() => input().isEnabled(), "actual chosen project");
  };
  const shot = (name) =>
    page.screenshot({
      path: path.join(out, name + ".png"),
      animations: "disabled",
    });
  const type = async (t) => {
    // Restore makes the old read-only textarea editable asynchronously.
    // Playwright fill waits for the actual state, unlike pressing raw keys
    // immediately after a selector starts disappearing.
    await input().fill(t);
    assert.equal(await input().inputValue(), t);
  };
  const confirmations = () =>
    app.evaluate(() => globalThis.qaNativeConfirm.seen.slice());
  const nativeChoice = (mode) =>
    app.evaluate((_electron, m) => {
      globalThis.qaNativeConfirm.mode = m;
    }, mode);
  async function nativeStep(message, mode, action, n) {
    await nativeChoice(mode);
    await action();
    const item = await wait(
      async () => (await confirmations()).at(n),
      message + " safe host confirmation",
    );
    assert.match(item.message + " " + item.title, message);
    assert.match(
      item.detail,
      new RegExp("127\\.0\\.0\\.1:" + server.address().port),
    );
    assert.match(item.detail, /\/v1/);
    assert.equal(item.buttons[item.cancelId], "取消");
    return item;
  }
  async function scanJournal(needle) {
    const dir = path.join(home, ".cba", "threads");
    const candidates = await readdir(dir, { recursive: true }).catch((e) => {
      if (e.code === "ENOENT") return [];
      throw e;
    });
    const matches = [];
    for (const f of candidates.filter((x) => x.endsWith(".jsonl"))) {
      const raw = await readFile(path.join(dir, f), "utf8");
      if (!needle || raw.includes(needle))
        matches.push({ raw, id: JSON.parse(raw.split("\n")[0]).thread_id });
    }
    return matches;
  }
  await by("project-open").waitFor();
  if (recovery) {
    await openProject();
    const settings = page.getByRole("dialog", { name: "设置", exact: true });
    await page
      .getByRole("navigation", { name: "项目与会话" })
      .getByRole("button", { name: "设置", exact: true })
      .click();
    await settings.getByRole("button", { name: "深色", exact: true }).click();
    const setupAction = settings.getByTestId("settings-manage-models");
    await setupAction.waitFor();
    assert.equal(await readConf(), null);
    await shot("00-cold-settings-with-ui-setup-same-dimensions");
    await close(settings);
    await type(fixedDraft);
    const send = by("send");
    if (await send.isEnabled()) await send.click();
    const inline = by("model-setup-error-action");
    const welcome = by("welcome-model-setup");
    const action = await wait(async () => {
      if (await models().isVisible()) return "auto";
      if (await inline.isVisible()) return "inline";
      // Direct setup entry also covers a build which prevents initial Send.
      if (!(await send.isEnabled()) && (await welcome.isVisible()))
        return "welcome";
      return null;
    }, "visible recovery entry for an actual unsent draft");
    assert.equal(await input().inputValue(), fixedDraft);
    assert.doesNotMatch(
      await page.locator("body").innerText(),
      /model_unavailable/,
    );
    assert.equal(wire.length, 0);
    assert.deepEqual(await scanJournal(), []);
    await shot("01-project-cold-draft-and-setup-entry");
    if (action === "inline") await inline.click();
    if (action === "welcome") await welcome.click();
    await models().waitFor();
  } else {
    await by("global-model-setup").waitFor();
    await shot("01-global-setup-before-project");
    await by("global-model-setup").click();
    await models().waitFor();
  }
  assert.equal(await readConf(), null);
  assert.equal(wire.length, 0);
  await by("model-management-add").click();
  await form().waitFor();
  await by("model-setup-backend").selectOption("custom");
  await by("model-setup-service-name").fill(serviceName);
  await by("model-setup-endpoint").fill(endpoint + "?fixture-invalid=true");
  await by("model-setup-auth").selectOption("none");
  await by("model-setup-model-id").fill("fixture-first-model");
  await by("model-setup-display-name").fill(modelName);
  await by("model-setup-protocol").selectOption("chat_completions");
  assert(await by("model-setup-make-default").isChecked());
  assert.equal(await page.locator("input[type=password]").count(), 0);
  await save().click();
  await wait(
    async () =>
      (await form().getByRole("status").count())
        ? form().getByRole("status").innerText()
        : null,
    "invalid URL is rejected without persisting it",
  );
  assert.equal((await confirmations()).length, 0);
  assert.equal(wire.length, 0);
  assert.equal(await readConf(), null);
  assert.equal(
    await by("model-setup-model-id").inputValue(),
    "fixture-first-model",
  );
  await by("model-setup-endpoint").fill(endpoint);
  await shot("02-custom-model-form-no-credential");
  await nativeStep(/保存模型设置/, "cancel", () => save().click(), 0);
  await wait(
    () => save().isEnabled(),
    "confirmation cancelled without wiping the form",
  );
  assert.equal(await readConf(), null);
  assert.equal(wire.length, 0);
  assert.equal(await by("model-setup-endpoint").inputValue(), endpoint);
  await nativeStep(/保存模型设置/, "continue", () => save().click(), 1);
  await row().waitFor();
  assert(await row().getByText("默认", { exact: true }).isVisible());
  const configAtSave = await readConf();
  assert(configAtSave);
  const cfg = JSON.parse(configAtSave);
  const defaultId = cfg.models.default_profile;
  const saved = cfg.models.profiles[defaultId];
  assert.equal(saved.model, "fixture-first-model");
  assert.equal(cfg.models.services[saved.service].base_url, endpoint);
  assert.equal(cfg.models.services[saved.service].auth.type, "none");
  assert.deepEqual(await scanJournal(), []);
  assert.equal(wire.length, 0);
  await shot("03-ui-created-first-default-model-no-requests");
  mark(
    "Clean isolated Desktop creates the first actual default Custom model; invalid/cancelled saves write nothing and a confirmed save sends nothing",
    { recoveryEntry: recovery },
  );

  const testButton = row().getByRole("button", { name: "测试", exact: true });
  await nativeStep(
    /测试这个已保存的模型/,
    "cancel",
    () => testButton.click(),
    2,
  );
  await wait(
    () => testButton.isEnabled(),
    "cancelled probe leaves buttons usable",
  );
  assert.equal(wire.length, 0);
  await nativeStep(
    /测试这个已保存的模型/,
    "continue",
    () => testButton.click(),
    3,
  );
  await wait(() => wire.length === 1, "unsuccessful real one-shot probe");
  await wait(
    async () =>
      (await notice().isVisible()) &&
      /未改动|失败|没有可确认/.test(await notice().innerText()),
    "failed probe feedback",
  );
  assert.equal(await readConf(), configAtSave);
  assert.deepEqual(await scanJournal(), []);
  await shot("04-explicit-failed-probe-preserves-config");
  probePass = true;
  await nativeStep(
    /测试这个已保存的模型/,
    "continue",
    () => testButton.click(),
    4,
  );
  await wait(
    async () =>
      (await notice().isVisible()) &&
      /收到有效回复/.test(await notice().innerText()),
    "actual loopback probe validated exact reply",
  );
  assert.equal(wire.length, 2);
  assert(wire.every((e) => e.isProbe));
  assert.equal(await readConf(), configAtSave);
  assert.deepEqual(await scanJournal(), []);
  await shot("05-explicit-successful-probe-not-a-session");
  mark(
    "Native destination confirmation cancels with no request; failed and passed actual test requests never change config, transmit the composer draft or create a session",
  );

  await close(models());
  if (!recovery) await openProject();
  if (recovery) assert.equal(await input().inputValue(), fixedDraft);
  else await type(fixedDraft);
  await by("send").click();
  await by("approve-once").waitFor();
  assert.equal(await readFile(review, "utf8"), before);
  assert.equal(git("diff", "--", "review.txt"), "");
  await shot("06-real-disposable-patch-awaiting-approval");
  await by("approve-once").click();
  await page
    .getByText("QA approved file was updated.", { exact: true })
    .waitFor();
  assert.equal(await readFile(review, "utf8"), after);
  assert.match(git("diff", "--", "review.txt"), /\+after approved change/);
  await by("review-toggle").click();
  await by("review-file").filter({ hasText: "review.txt" }).click();
  const diff = page.getByLabel("文件差异");
  await diff.waitFor();
  assert.match(await diff.innerText(), /after approved change/);
  assert.equal(
    wire.filter((e) => !e.isProbe && e.user === fixedDraft && !e.toolReply)
      .length,
    1,
  );
  await shot("07-real-approved-file-and-git-diff");
  mark(
    "Same untouched first draft, explicit approval before actual patch, real Git and rendered diff, one user turn and no external CLI",
  );

  const tid = await wait(async () => {
    const t = await scanJournal(fixedDraft);
    return t.length === 1 ? t[0].id : null;
  }, "exact saved original thread");
  const release = by("release-session");
  await release.click();
  await release.waitFor({ state: "hidden" });
  const nav = () => page.getByRole("navigation", { name: "项目与会话" });
  const project = async () =>
    page.evaluate(async () => {
      const items = await window.cba.projects();
      return items.find((x) => x.name === "solo-demo").id;
    });
  const pid = await project();
  const threadMenu = () =>
    nav().getByRole("button", { name: /整理会话 .*QA request review/ });
  await threadMenu().click();
  await page.getByRole("menuitem", { name: "归档会话", exact: true }).click();
  await by("thread-" + tid).waitFor({ state: "hidden" });
  await app.close();
  app = undefined;
  await launch();
  // The continuity feature should reopen read-only history without additional
  // project, row, or menu navigation.
  await by("archived-readonly").waitFor();
  await by("thread-" + tid).waitFor();
  await page
    .getByText("QA approved file was updated.", { exact: true })
    .waitFor();
  assert(await input().isDisabled());
  await shot("08a-cold-restart-directly-restored-archive-view");
  await threadMenu().click();
  await page.getByRole("menuitem", { name: "恢复会话", exact: true }).click();
  await by("archived-readonly").waitFor({ state: "hidden" });
  await by("project-menu-" + pid).click();
  await page
    .getByRole("menuitem", { name: "返回会话列表", exact: true })
    .click();
  await by("thread-" + tid).click();
  await type(restoredDraft);
  await by("send").click();
  await page
    .getByText("QA restored original conversation answered.", { exact: true })
    .waitFor();
  const records = await scanJournal(restoredDraft);
  assert.equal(records.length, 1);
  assert.equal(records[0].id, tid);
  assert(records[0].raw.includes(fixedDraft));
  assert.equal(await readConf(), configAtSave);
  assert.equal(wire.filter((e) => e.user === restoredDraft).length, 1);
  await shot("08-cold-restart-restored-original-thread");
  mark(
    "Configured provider, real filesystem diff, archive/read-only and same-ID restore/continue all survive packaged GUI restart with no CLI",
  );
  assert.deepEqual(serverFaults, []);
  assert.deepEqual(rendererFaults, []);
  await writeFile(
    path.join(out, "summary.json"),
    JSON.stringify(
      { mode: "packaged native Mac / disposable loopback", results },
      null,
      2,
    ),
  );
} catch (e) {
  console.error(
    "fixture faults",
    JSON.stringify({ serverFaults, rendererFaults }),
  );
  if (page) {
    console.error(
      "UI",
      await page
        .locator("body")
        .innerText()
        .catch(() => ""),
    );
    await page
      .screenshot({ path: path.join(out, "failure.png") })
      .catch(() => {});
  }
  throw e;
} finally {
  if (app) await app.close().catch(() => {});
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await rm(root, { recursive: true, force: true });
}
