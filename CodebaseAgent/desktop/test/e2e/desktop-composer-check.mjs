import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import {
  mkdir,
  readFile,
  readdir,
  realpath,
  writeFile,
} from "node:fs/promises";
import { createRequire } from "node:module";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import path from "node:path";

const optName = (flag) =>
  process.argv.includes(flag)
    ? process.argv[process.argv.indexOf(flag) + 1]
    : "";
const fixtures = optName("--fixtures"),
  executablePath = optName("--packaged"),
  bin = optName("--cli"),
  artifacts = optName("--artifacts");
assert.equal(process.platform, "darwin");
assert(
  [fixtures, executablePath, bin, process.env.CBA_QA_TMPDIR].every(
    (v) => v && path.isAbsolute(v),
  ),
);
assert.notEqual(
  await realpath(bin),
  await realpath(
    path.resolve(executablePath, "../../Resources/bin/codebase-agent"),
  ),
);
const { _electron } = createRequire(
  path.resolve(fixtures, "../../package.json"),
)("playwright-core");
const from = (name) => pathToFileURL(path.join(fixtures, name));
const { newFixture, receipt } = await import(from("fixture.mjs"));
const { deadline } = await import(from("sidecar-check.mjs"));
const f = await newFixture();
const configPath = path.join(f.home, ".cba", "config.json");
const config = async () => JSON.parse(await readFile(configPath, "utf8"));
const observed = [],
  errors = [],
  results = [];
const altModel = "qa-distinct-beta-model",
  declaredProfile = "qa-reasoning";
let app, page, held;
const by = (id) => page.getByTestId(id);
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const input = () => by("composer-input");
const thread = (id) => nav().getByTestId("thread-" + id);
const timeline = () => page.getByLabel("会话记录", { exact: true });
const output = (name, extra = {}) => {
  results.push(name);
  console.log("PASS", name, JSON.stringify(extra));
};
const localReply = (user) => observed.filter((r) => r.user === user);
const primary = (user) => f.seen.filter((r) => r.user === user);
async function screenshot(label) {
  if (!artifacts) return;
  await mkdir(artifacts, { recursive: true });
  await page.screenshot({
    path: path.join(artifacts, label + ".png"),
    animations: "disabled",
  });
}
async function wait(condition, label, timeout = 9000) {
  const end = performance.now() + timeout;
  while (performance.now() < end) {
    if (await condition()) return;
    await new Promise((r) => setTimeout(r, 40));
  }
  throw Error("waited for " + label);
}
const picked = (control, id) => control.locator('[data-value="' + id + '"]');
const isSelect = (control) => control.evaluate((el) => el.tagName === "SELECT");
async function choose(control, id) {
  if (await isSelect(control)) await control.selectOption(id);
  else await picked(control, id).click();
}
async function assertChoice(control, id) {
  await control.waitFor();
  if (await isSelect(control)) {
    assert.equal(await control.inputValue(), id);
  } else {
    // Model uses aria-selected; small in-place setting controls use pressed.
    const chosen = picked(control, id);
    await chosen.waitFor();
    assert(
      (await chosen.getAttribute("aria-selected")) === "true" ||
        (await chosen.getAttribute("aria-pressed")) === "true" ||
        (await chosen.getAttribute("aria-checked")) === "true",
      "control didn't mark choice " + id,
    );
  }
}
async function selectModel(id) {
  await by("composer-model").click();
  const model = by("composer-start-profile");
  await model.waitFor();
  if (process.argv.includes("--layout-evidence"))
    assert.equal(await model.getAttribute("aria-label"), "下次续写时");
  const native = await isSelect(model);
  await choose(model, id);
  if (native) await page.keyboard.press("Escape");
  await model.waitFor({ state: "hidden" });
}
async function goto(repo) {
  await by("composer-project").click();
  await by("composer-project-option")
    .filter({ hasText: path.basename(repo) })
    .click();
  await wait(
    async () =>
      (await by("composer-project").getAttribute("title"))?.includes(
        path.basename(repo),
      ),
    "changed project",
  );
}
async function openProject(repo) {
  await app.evaluate((_electron, p) => {
    globalThis.qaProject = p;
  }, repo);
  await by("project-open").click();
  await nav()
    .getByRole("button", { name: path.basename(repo), exact: true })
    .waitFor();
}
async function finishUser(user) {
  await timeline().getByText(user, { exact: true }).waitFor();
  await timeline().getByText(receipt, { exact: true }).last().waitFor();
  await by("release-session").waitFor();
  await wait(() => by("release-session").isEnabled(), "closed normal turn");
}
async function durable(input) {
  const root = path.join(f.home, ".cba", "threads");
  for (const part of await readdir(root, { withFileTypes: true })) {
    if (!part.isDirectory()) continue;
    for (const filename of await readdir(path.join(root, part.name))) {
      if (!filename.endsWith(".jsonl")) continue;
      const file = path.join(root, part.name, filename);
      const data = await readFile(file, "utf8");
      if (data.includes(input)) {
        const h = JSON.parse(data.split("\n")[0]);
        return { id: h.thread_id, file, data };
      }
    }
  }
  throw Error("not saved in the disposable fixture: " + input);
}
async function holdThread(id) {
  const release = path.join(f.root, "qa-composer-release-cli");
  const child = spawn(
    "python3",
    [path.join(fixtures, "cli-lifecycle-pty.py"), bin, f.repo, "", id],
    {
      cwd: f.repo,
      env: { ...f.env, QA_TUI_RELEASE_FILE: release },
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const done = once(child, "exit");
  const lines = createInterface({ input: child.stdout });
  let stderr = "";
  child.stderr.on("data", (c) => (stderr += c));
  const [msg] = await deadline(
    once(lines, "line"),
    14000,
    "real separate CLI acquired saved thread",
  );
  const state = JSON.parse(msg);
  assert(state.realTui && state.ready && state.threadId === id);
  return {
    alive: () => child.exitCode === null && process.kill(state.pid, 0),
    exit: async () => {
      await writeFile(release, "1");
      const [code] = await deadline(done, 10000, "ordinary CLI exited");
      assert.equal(code, 0, stderr);
    },
  };
}

const alt = createServer(async (req, res) => {
  try {
    assert.equal(req.headers.authorization, undefined);
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    if (req.url === "/v1/models") {
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          object: "list",
          data: [{ id: altModel, object: "model" }],
        }),
      );
      return;
    }
    assert.equal(req.method, "POST");
    assert.equal(req.url, "/v1/chat/completions");
    let buf = "";
    for await (const b of req) {
      buf += b;
      assert(buf.length < 1024 * 1024);
    }
    const body = JSON.parse(buf);
    observed.push({
      model: body.model,
      user: body.messages.findLast((m) => m.role === "user")?.content || "",
    });
    assert.equal(body.model, altModel);
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.write(
      "data: " +
        JSON.stringify({
          id: "cba-qa-alt",
          object: "chat.completion.chunk",
          created: 1,
          model: altModel,
          choices: [
            {
              index: 0,
              delta: { role: "assistant", content: receipt },
              finish_reason: "stop",
            },
          ],
        }) +
        "\n\n",
    );
    res.end("data: [DONE]\n\n");
  } catch (e) {
    errors.push(e.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});

try {
  await new Promise((resolve, reject) => {
    alt.once("error", reject);
    alt.listen(0, "127.0.0.1", resolve);
  });
  const cfg = await config();
  cfg.models.services.beta = {
    base_url: "http://127.0.0.1:" + alt.address().port + "/v1",
    auth: { type: "none" },
  };
  cfg.models.profiles["qa-alternate"] = {
    ...cfg.models.profiles.qa,
    service: "beta",
    model: altModel,
  };
  cfg.models.profiles[declaredProfile] = {
    ...cfg.models.profiles.qa,
    model: "qa-local-reasoning-definition",
    protocol: "responses",
    reasoning: { mode: "enabled", effort: "medium" },
    responses_reasoning_levels: ["medium", "high"],
  };
  await writeFile(configPath, JSON.stringify(cfg));

  app = await _electron.launch({
    executablePath,
    args: ["--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow({ timeout: 18000 });
  page.setDefaultTimeout(10000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ dialog }, data) => {
      globalThis.qaProject = data.repo;
      globalThis.qaDialogs = [];
      dialog.showOpenDialog = async (_win, options) => {
        const isFile = options.properties?.includes("openFile");
        globalThis.qaDialogs.push({ kind: isFile ? "file" : "folder" });
        return {
          filePaths: [isFile ? data.file : globalThis.qaProject],
          canceled: false,
        };
      };
      dialog.showMessageBox = async (_win, options) => {
        globalThis.qaDialogs.push({
          kind: "confirm",
          labels: options.buttons,
          cancel: options.cancelId,
        });
        return { response: options.cancelId, checkboxChecked: false };
      };
    },
    { repo: f.repo, file: path.join(f.repo, "review.txt") },
  );
  await openProject(f.repo);
  const aDraft = "QA project A retains this exact draft.";
  const bDraft = "QA project B retains a different draft.";
  await input().fill(aDraft);
  await openProject(f.worktree);
  await input().fill(bDraft);
  await goto(f.repo);
  assert.equal(await input().inputValue(), aDraft);
  await goto(f.worktree);
  assert.equal(await input().inputValue(), bDraft);
  await goto(f.repo);
  assert.equal(await input().inputValue(), aDraft);
  assert.equal(f.seen.length + observed.length, 0);
  output(
    "composer picker opens the selected physical folder/worktree; two project drafts stay separate, without any send",
  );

  const caretText = "Inspect  please.";
  await input().click();
  await page.keyboard.press("Meta+a");
  await page.keyboard.type(caretText);
  await wait(async () => {
    const local = JSON.parse(
      await readFile(path.join(f.userData, "desktop-state-v1.json"), "utf8"),
    );
    return Object.values(local.ui.drafts).includes(caretText);
  }, "actual keyboard text committed to the isolated draft");
  assert.equal(await input().inputValue(), caretText);
  await page
    .getByRole("heading", { name: "从哪里开始？", exact: true })
    .click();
  assert.equal(
    await input().evaluate((el) => el === document.activeElement),
    false,
  );
  await input().click();
  assert.equal(await input().inputValue(), caretText);
  await input().evaluate((el) => el.setSelectionRange(8, 8));
  const beforeRef = await input().evaluate((el) => ({
    value: el.value,
    start: el.selectionStart,
    end: el.selectionEnd,
    focused: el === document.activeElement,
  }));
  assert.deepEqual(beforeRef, {
    value: caretText,
    start: 8,
    end: 8,
    focused: true,
  });
  await by("composer-add").click();
  await by("composer-reference").click();
  await wait(
    async () =>
      /Inspect\s+review\.txt\s+please\./.test(await input().inputValue()),
    "reference inserted at caret",
  );
  assert(
    !(await input().inputValue()).includes(f.root),
    "absolute fixture root should not be inserted",
  );
  assert.equal(f.seen.length + observed.length, 0);
  await by("composer-add").click();
  await by("composer-skills").click();
  const skills = page.getByRole("dialog", { name: "技能", exact: true });
  await skills
    .getByText(/qa-workflow/)
    .first()
    .waitFor();
  await page.keyboard.press("Escape");
  await skills.waitFor({ state: "hidden" });
  output(
    "plus menu inserts one relative path at the caret without upload, and opens genuine project skills",
    {
      priorProjectDraft: aDraft,
      beforeReference: beforeRef,
      afterReference: await input().inputValue(),
    },
  );

  await by("composer-permission").click();
  const perm = by("composer-default-permission");
  await perm.waitFor();
  await assertChoice(perm, "ask");
  await page
    .getByRole("dialog", { name: "新会话默认权限" })
    .getByText(/不改变当前连接或恢复的旧会话/)
    .waitFor();
  await choose(perm, "full_access");
  await wait(
    async () =>
      await app.evaluate(() =>
        globalThis.qaDialogs.some((d) => d.kind === "confirm"),
      ),
    "native confirmation rather than changing policy",
  );
  assert.equal((await config()).permissions.mode, "ask");
  await page.keyboard.press("Escape");
  await perm.waitFor({ state: "hidden" });

  await by("composer-model").click();
  const model = by("composer-start-profile");
  await model.waitFor();
  if (process.argv.includes("--layout-evidence")) {
    assert.equal(await model.getAttribute("aria-label"), "首次发送时");
    assert(
      await by("composer-permission")
        .getByText("需要时询问", { exact: true })
        .isVisible(),
    );
  }
  const nativePicker = await isSelect(model);
  await choose(model, declaredProfile);
  if (!nativePicker) {
    await model.waitFor({ state: "hidden" });
    await by("composer-model").click();
    await assertChoice(model, declaredProfile);
    const independentEffort = by("composer-reasoning");
    if (await independentEffort.isVisible()) {
      await page.keyboard.press("Escape");
      await model.waitFor({ state: "hidden" });
      await independentEffort.click();
    }
  }
  const effort = by("composer-effort");
  await effort.waitFor();
  await assertChoice(effort, "medium");
  await page.getByText(/不改正在执行的轮|不是当前轮的实际推理等级/).waitFor();
  await choose(effort, "high");
  await wait(
    async () =>
      (await config()).models.profiles[declaredProfile].reasoning.effort ===
      "high",
    "shared configured-profile effort on disk",
  );
  assert.equal((await config()).models.default_profile, "qa");
  if (await by("composer-reasoning").isVisible()) {
    await page.keyboard.press("Escape");
    await by("composer-model").click();
    await model.waitFor();
  }
  await choose(model, "qa-alternate");
  if (nativePicker) await page.keyboard.press("Escape");
  await model.waitFor({ state: "hidden" });
  output(
    "native permission cancel preserves Ask; effort saves only declared shared profile, not a made-up live-turn change",
  );

  await goto(f.worktree);
  await by("composer-model").click();
  await assertChoice(model, "");
  await page.keyboard.press("Escape");
  const defaultText = "QA default model from worktree, no override.";
  await input().fill(defaultText);
  await page.keyboard.press("Enter");
  await finishUser(defaultText);
  assert.equal(primary(defaultText).length, 1);
  assert.equal(localReply(defaultText).length, 0);
  assert.equal(await by("composer-project").count(), 0);
  assert.equal(await by("composer-permission").count(), 0);
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  await nav()
    .getByRole("button", { name: path.basename(f.repo), exact: true })
    .click();
  await by("composer-model").click();
  await assertChoice(model, "qa-alternate");
  await screenshot("01-wide-scoped-profile-controls");
  await page.keyboard.press("Escape");
  await input().fill("QA 中文输入先不发送，确认合成态。");
  const firstText = await input().inputValue();
  for (const mode of ["composition", "229"]) {
    await input().evaluate((el, m) => {
      const e = new KeyboardEvent("keydown", {
        key: "Enter",
        isComposing: m === "composition",
        bubbles: true,
        cancelable: true,
      });
      if (m === "229") Object.defineProperty(e, "keyCode", { get: () => 229 });
      el.dispatchEvent(e);
    }, mode);
  }
  assert.equal(localReply(firstText).length + primary(firstText).length, 0);
  assert.equal(await input().inputValue(), firstText);
  await page.keyboard.press("Enter");
  await finishUser(firstText);
  assert.deepEqual(localReply(firstText), [
    { model: altModel, user: firstText },
  ]);
  assert.equal(primary(firstText).length, 0);
  const first = await durable(firstText);
  await by("composer-model").click();
  await page.getByText(/不会立刻替换该连接/).waitFor();
  assert.equal(await model.count(), 0);
  await page.keyboard.press("Escape");
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  output(
    "synthetic IME composing Enter or 229 never submits; real subsequent Enter sends once to beta, independent project previously used default alpha; connected model is not replaced",
  );

  await thread(first.id).click();
  await timeline().getByText(firstText, { exact: true }).waitFor();
  await selectModel("qa-alternate");
  const before = await readFile(first.file);
  const resumed =
    "QA retry uses same old ID and chosen beta after external writer is gone.";
  held = await holdThread(first.id);
  await input().fill(resumed);
  await by("send").click();
  await by("writer-conflict").waitFor();
  assert.equal(await input().inputValue(), resumed);
  assert.equal(primary(resumed).length + localReply(resumed).length, 0);
  assert(held.alive());
  assert.deepEqual(await readFile(first.file), before);
  await held.exit();
  held = null;
  await by("send").click();
  await finishUser(resumed);
  assert.deepEqual(localReply(resumed), [{ model: altModel, user: resumed }]);
  assert.equal(primary(resumed).length, 0);
  assert.equal((await durable(resumed)).id, first.id);
  assert.equal((await config()).models.default_profile, "qa");
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  output(
    "actual CLI writer is not taken; retained immutable text retries once with chosen beta and original durable history ID without changing shared default",
  );

  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(710, 560),
  );
  await page.waitForFunction(() => innerWidth === 710);
  const sidebar = page.getByRole("button", { name: "切换侧栏", exact: true });
  if ((await sidebar.getAttribute("aria-expanded")) === "true")
    await sidebar.click();
  await by("composer-model").click();
  const dialog = page.getByRole("dialog", { name: "模型配置", exact: true });
  await dialog.waitFor();
  const bbox = await dialog.boundingBox();
  assert(bbox && bbox.x >= -1 && bbox.x + bbox.width <= 711);
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  await screenshot("02-narrow-profile-modal-in-viewport");
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  output(
    "model popup works in actual wide and 710 px layouts without viewport overflow",
  );
  if (process.argv.includes("--layout-evidence")) {
    const resize = async (width, height) => {
      await app.evaluate(
        ({ BrowserWindow }, [w, h]) =>
          BrowserWindow.getAllWindows()[0].setContentSize(w, h),
        [width, height],
      );
      await page.waitForFunction((w) => innerWidth === w, width);
    };
    const review = page.getByRole("complementary", { name: "改动审阅" });
    const tool = by("composer-add");
    const snapshot = async () => {
      const b = await tool.boundingBox();
      assert(
        b &&
          b.x >= 0 &&
          b.y >= 0 &&
          b.x + b.width <= (await page.evaluate(() => innerWidth)),
      );
      assert(await by("composer-model").isVisible());
      assert(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
    };
    await resize(820, 680);
    if ((await sidebar.getAttribute("aria-expanded")) !== "true")
      await sidebar.click();
    const file = review
      .getByTestId("review-file")
      .filter({ hasText: "untracked-large.txt" });
    await by("review-toggle").click();
    await file.click();
    await review.getByLabel("文件差异").waitFor();
    assert(await nav().isVisible());
    const sidebarBox = await nav().boundingBox(),
      reviewBox = await review.boundingBox();
    const conversationBox = await page.locator(".conversation").boundingBox();
    assert(sidebarBox && reviewBox && conversationBox);
    assert(
      sidebarBox.x + sidebarBox.width <= conversationBox.x + 1 &&
        conversationBox.x + conversationBox.width <= reviewBox.x + 1,
      "820px must be a real side-by-side multi-pane layout",
    );
    await snapshot();
    await screenshot("03-820-three-panes-with-composer");
    await nav().getByTestId("new-thread").click();
    if (!(await review.isVisible())) await by("review-toggle").click();
    if (!(await review.getByLabel("文件差异").isVisible())) await file.click();
    await review.getByLabel("文件差异").waitFor();
    await by("composer-permission")
      .getByText("需要时询问", { exact: true })
      .waitFor();
    await by("composer-model")
      .getByText("模型", { exact: true })
      .filter({ visible: true })
      .waitFor();
    await snapshot();
    await screenshot("05-820-three-panes-fresh-model-permission-labels");
    await thread(first.id).click();
    await timeline().getByText(firstText, { exact: true }).waitFor();
    if (!(await review.isVisible())) await by("review-toggle").click();
    if (!(await review.getByLabel("文件差异").isVisible())) await file.click();

    await resize(680, 680);
    if ((await sidebar.getAttribute("aria-expanded")) === "true")
      await sidebar.click();
    const dock = await review.boundingBox(),
      chat = await page.locator(".conversation").boundingBox();
    assert(
      dock && chat && dock.y + dock.height <= chat.y + 2,
      "680px Review should be stacked above rather than covering conversation",
    );
    await snapshot();
    await input().click();
    await page.keyboard.type("QA native 680px draft");
    assert.equal(await input().inputValue(), "QA native 680px draft");
    await by("composer-add").click();
    await by("composer-reference").waitFor();
    await page.keyboard.press("Escape");
    await by("composer-reference").waitFor({ state: "hidden" });
    await input().fill("");
    await screenshot("04-680-stacked-review-with-composer");
    output(
      "820px keeps three columns, model and permission labels on a new draft; 680px stacks Review and keeps the real toolbar and typing usable",
    );
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    JSON.stringify({
      mode: "packaged-native",
      results,
      ime: "synthetic DOM events; OS IME not certified",
    }),
  );
} catch (e) {
  if (page) {
    console.error(
      "UI:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-5300),
    );
    await screenshot("failure").catch(() => {});
  }
  throw e;
} finally {
  if (held) await held.exit().catch(() => {});
  if (app) await app.close().catch(() => {});
  if (alt.listening) {
    alt.closeAllConnections?.();
    await new Promise((resolve) => alt.close(resolve));
  }
  await f.clean();
}
