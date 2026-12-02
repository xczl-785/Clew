// Run from the desktop package after build + sidecar. --packaged is the actual app executable.
import { settingsSection, settingsSurface } from "./settings-navigation.mjs";
import assert from "node:assert/strict";
import { observeConfirmations } from "./confirmation.mjs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import {
  mkdir,
  readFile,
  readdir,
  stat,
  writeFile,
  access,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { _electron } from "playwright-core";
import {
  newFixture,
  question,
  deniedQuestion,
  longQuestion,
  nextQuestion,
  beforeText,
  afterText,
  receipt,
} from "./fixture.mjs";
import { sameProject } from "../../src/main/identity.ts";
import { deadline } from "./sidecar-check.mjs";
const here = path.dirname(fileURLToPath(import.meta.url)),
  desktop = path.resolve(here, "../..");
const packageIdx = process.argv.indexOf("--packaged"),
  executable =
    packageIdx < 0
      ? createRequire(import.meta.url)("electron")
      : process.argv[packageIdx + 1];
const artifactsIdx = process.argv.indexOf("--artifacts"),
  artifacts =
    artifactsIdx < 0 ? null : path.resolve(process.argv[artifactsIdx + 1]);
const mode = packageIdx < 0 ? "dev" : "packaged";
const visualBaseline = process.argv.includes("--visual-baseline");
const verifyPolish = process.argv.includes("--verify-polish");
const verifyTerminal =
  process.platform !== "win32" && !process.argv.includes("--skip-terminal");
const cliIdx = process.argv.indexOf("--cli"),
  installedCLI = cliIdx < 0 ? null : path.resolve(process.argv[cliIdx + 1]);
async function cli(bin, f, id, locked, hold = false) {
  const child = spawn(
    "python3",
    [
      path.join(here, "cli-handoff.py"),
      bin,
      id,
      f.repo,
      ...(locked ? ["--locked"] : []),
      ...(hold ? ["--hold"] : []),
    ],
    { cwd: f.repo, env: f.env },
  );
  let data = "";
  child.stdout.on("data", (b) => {
    data += b;
  });
  child.stderr.on("data", (b) => {
    data += b;
  });
  try {
    const [code] = await deadline(once(child, "exit"), 26000, "real CLI PTY");
    assert.equal(code, 0, data);
  } finally {
    if (child.exitCode === null) child.kill();
  }
}
async function threadOf(f, msg) {
  const root = path.join(f.home, ".cba", "threads");
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const name of await readdir(path.join(root, shard.name))) {
      if (!name.endsWith(".jsonl")) continue;
      const raw = await readFile(path.join(root, shard.name, name), "utf8");
      if (raw.includes(msg)) return JSON.parse(raw.split("\n")[0]).thread_id;
    }
  }
  throw Error("no durable thread for fixture input");
}
const f = await newFixture();
let app, page;
const milestones = [];
const mark = (name, details = {}) => {
  milestones.push({ name, ...details });
  console.log("PASS", name, JSON.stringify(details));
};
try {
  if (artifacts) await mkdir(artifacts, { recursive: true });
  const env = {
    ...f.env,
    PATH:
      process.platform === "darwin"
        ? "/usr/bin:/bin:/usr/sbin:/sbin"
        : f.env.PATH,
  };
  const launch = () =>
    _electron.launch({
      executablePath: executable,
      args: [
        ...(packageIdx < 0 ? [desktop] : []),
        "--user-data-dir=" + f.userData,
      ],
      env,
      cwd: f.repo,
      timeout: 22000,
    });
  app = await launch();
  const win = () => app.firstWindow({ timeout: 15000 });
  page = await win();
  page.setDefaultTimeout(9000);
  const pageErrors = [];
  page.on("pageerror", (e) => pageErrors.push(e.message));
  await app.evaluate(({ dialog }, dir) => {
    dialog.showOpenDialog = async () => ({ filePaths: [dir], canceled: false });
  }, f.repo);
  const by = (id) => page.getByTestId(id);
  const shot = async (name) => {
    if (artifacts)
      await page.screenshot({
        path: path.join(artifacts, mode + "-" + name + ".png"),
      });
  };
  const visualShot = async (name) => {
    if (!visualBaseline || !artifacts) return;
    await page.screenshot({
      path: path.join(artifacts, name + ".png"),
      animations: "disabled",
    });
    const viewport = await page.evaluate(() => ({
      width: innerWidth,
      height: innerHeight,
    }));
    console.log("VISUAL", name, JSON.stringify(viewport));
  };
  const isFocused = (locator) =>
    locator.evaluate(async (el) => {
      for (let i = 0; i < 20 && el !== el.ownerDocument.activeElement; i++)
        await new Promise((resolve) => requestAnimationFrame(resolve));
      return el === el.ownerDocument.activeElement;
    });
  const requireFocus = async (target, context) => {
    await target.waitFor();
    assert(
      await isFocused(target),
      context + ": focus did not land on the expected control",
    );
  };
  const checkModalKeys = async (dialog) => {
    for (const key of ["Tab", "Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab"]) {
      await page.keyboard.press(key);
      assert(
        await dialog.evaluate((el) =>
          el.contains(el.ownerDocument.activeElement),
        ),
        key + " escaped the active modal into the workspace",
      );
    }
  };
  await by("project-open").waitFor();
  await visualShot("01-empty-wide-light");
  await by("project-open").click();
  await page
    .getByText(path.basename(f.repo), { exact: true })
    .first()
    .waitFor();
  await by("new-thread").first().click();
  await visualShot("02-project-ready-wide-light");
  const send = async (msg) => {
    await by("composer-input").fill(msg);
    await by("send").click();
  };
  await send(question);
  await by("approve-once").waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    beforeText,
  );
  await by("review-toggle").click();
  await by("review-file").filter({ hasText: "untracked-large.txt" }).click();
  await page.getByLabel("文件差异").waitFor();
  assert(
    await page
      .getByLabel("文件差异")
      .innerText()
      .then((t) => t.includes("Independent diff row")),
  );
  assert(
    (await page.locator(".code-line").count()) <= 151,
    "diff UI must not mount every line",
  );
  await page.getByRole("button", { name: "下页" }).click();
  assert.match(
    await page.getByLabel("文件差异").innerText(),
    /Independent diff row 200/,
  );
  await shot("approval-and-review");
  await visualShot("03-approval-review-wide-light");
  const approvalCard = page.getByRole("group", { name: "待审批的操作" });
  await approvalCard.getByText("操作详情", { exact: true }).click();
  assert(
    (await approvalCard.innerText()).includes("review.txt"),
    "detail must name the actual patch target, not the selected file in Review",
  );
  await visualShot("04-approval-details-wide-light");
  await by("approve-once").click();
  await page.getByText(receipt, { exact: true }).first().waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    afterText,
  );
  await page.getByRole("button", { name: "刷新更改" }).click();
  await by("review-file").filter({ hasText: "review.txt" }).click();
  const code = page.getByLabel("文件差异");
  await page.waitForFunction(() =>
    document
      .querySelector('[aria-label="文件差异"]')
      ?.textContent.includes("+After independent review."),
  );
  assert.match(await code.innerText(), /-Before independent review/);
  assert.match(f.git("diff", "--", "review.txt"), /After independent review/);
  mark(
    "selected project, real Ask, concurrent large diff, single permitted patch, truthful Git preview",
  );
  await shot("turn-and-diff");
  await visualShot("05-completed-review-wide-light");
  if (visualBaseline) {
    const manageTrigger = verifyPolish
      ? page
          .locator(".thread-head")
          .getByRole("button", { name: /整理.*会话|会话.*操作/ })
      : page.getByRole("button", { name: "整理当前会话" });
    await manageTrigger.click();
    if (verifyPolish) {
      const menu = page.getByRole("menu", { name: "会话操作" });
      const rename = menu.getByRole("menuitem", { name: "重命名" });
      await requireFocus(rename, "conversation context menu entry");
      await visualShot("06a-conversation-popover-wide-light");
      await page.keyboard.press("ArrowDown");
      await requireFocus(
        menu.getByRole("menuitem", { name: "收藏会话" }),
        "conversation menu Down",
      );
      await page.keyboard.press("ArrowUp");
      await requireFocus(rename, "conversation menu Up");
      await page.keyboard.press("Enter");
    }
    const manage = page.getByRole("dialog", {
      name: verifyPolish ? "重命名会话" : "整理会话",
    });
    await manage.waitFor();
    await visualShot("06-manage-conversation-wide-light");
    if (verifyPolish) {
      await requireFocus(
        manage.getByRole("textbox"),
        "organize conversation keyboard entry",
      );
      await checkModalKeys(manage);
    }
    await page.keyboard.press("Escape");
    await manage.waitFor({ state: "hidden" });
    if (verifyPolish) {
      await requireFocus(manageTrigger, "after closing session management");
      await manageTrigger.click();
      await page.getByRole("menuitem", { name: "重命名" }).click();
      await manage.getByRole("textbox").fill("QA: renamed patch thread.");
      await manage.getByRole("button", { name: "保存名称" }).click();
      await manage.waitFor({ state: "hidden" });
      await page
        .getByRole("heading", {
          name: "QA: renamed patch thread.",
          exact: true,
        })
        .waitFor();
      await page
        .getByRole("navigation", { name: "项目与会话" })
        .getByRole("button", { name: "QA: renamed patch thread.", exact: true })
        .waitFor();
      mark(
        "saved shared title stays in sync between active thread and sidebar",
      );
    }
    await page.getByRole("button", { name: "设置", exact: true }).click();
    const settings = settingsSurface(page);
    await settings
      .getByRole("combobox", {
        name: verifyPolish ? /^(共享)?默认模型/ : /^默认模型配置/,
      })
      .waitFor();
    await visualShot("07-settings-wide-light");
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "hidden" });
  }
  if (verifyPolish) {
    const size = await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].getContentSize(),
    );
    const composer = by("composer-input");
    const priorDraft = "QA: existing unsent draft stays in the composer.";
    await composer.fill(priorDraft);
    const providerCallsBeforeFeedback = f.seen.length;
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].setContentSize(710, 530),
    );
    await page.waitForFunction(() => innerWidth <= 750);
    const reviewNavSwitch = page.getByRole("button", { name: "切换侧栏" });
    const restoreNav =
      (await reviewNavSwitch.getAttribute("aria-expanded")) === "true";
    if (restoreNav) await reviewNavSwitch.click();
    const review = page.getByRole("complementary", { name: "改动审阅" });
    await review
      .getByTestId("review-file")
      .filter({ hasText: "untracked-large.txt" })
      .click();
    const panel = review.getByLabel("文件差异");
    await panel.waitFor();
    const wrap = review.getByRole("button", { name: "长行换行" });
    await wrap.click();
    assert.equal(await wrap.getAttribute("aria-pressed"), "true");
    assert.equal(await panel.getAttribute("data-wrap"), "true");
    const filesToggle = review.locator(".review-files-toggle");
    await filesToggle.click();
    assert.equal(await filesToggle.getAttribute("aria-expanded"), "false");
    assert(
      await panel.isVisible(),
      "collapsing the list must leave the diff visible",
    );
    const lineAction = panel
      .getByRole("button", { name: /给第 .*写反馈/ })
      .first();
    await lineAction.press("Enter");
    const note = review.getByRole("textbox", { name: /对.*行的反馈/ });
    await note.fill("QA: dismiss this comment without touching the composer.");
    await visualShot("05a-inline-feedback-narrow-light");
    await page.keyboard.press("Escape");
    await note.waitFor({ state: "hidden" });
    await requireFocus(
      lineAction,
      "line comment cancellation returns to its anchor",
    );
    assert(
      await review.isVisible(),
      "Escape should cancel only local feedback, not close Review",
    );
    assert.equal(await composer.inputValue(), priorDraft);
    await visualShot("05b-collapsed-review-narrow-light");
    await lineAction.press("Enter");
    await note.fill("QA: send this line reference into the composer only.");
    await review.getByRole("button", { name: "加入对话草稿" }).click();
    assert.match(
      await composer.inputValue(),
      /untracked-large.txt.*QA: send this line reference/,
    );
    assert.equal(
      f.seen.length,
      providerCallsBeforeFeedback,
      "line feedback must only append to local draft",
    );
    await composer.fill("");
    await app.evaluate(
      ({ BrowserWindow }, prior) =>
        BrowserWindow.getAllWindows()[0].setContentSize(...prior),
      size,
    );
    if (
      restoreNav &&
      (await reviewNavSwitch.getAttribute("aria-expanded")) === "false"
    )
      await reviewNavSwitch.click();
    mark(
      "narrow actual Review wrap/list fold, scoped Escape, line feedback only to the draft",
    );
  }
  const id = await threadOf(f, question);
  const sidecarName =
    process.platform === "win32" ? "codebase-agent.exe" : "codebase-agent";
  const bundled =
    packageIdx < 0
      ? path.join(desktop, "resources", "bin", sidecarName)
      : process.platform === "darwin"
        ? path.resolve(executable, "../../Resources/bin", sidecarName)
        : path.join(path.dirname(executable), "resources", "bin", sidecarName);
  assert((await stat(bundled)).isFile());
  const terminal = installedCLI || bundled;
  if (installedCLI)
    assert.notEqual(
      installedCLI,
      bundled,
      "standalone CLI must not be the embedded sidecar",
    );
  if (verifyTerminal) await cli(terminal, f, id, true);
  await by("release-session").click();
  if (verifyTerminal) {
    const held = cli(terminal, f, id, false, true);
    held.catch(() => {});
    try {
      await deadline(
        (async () => {
          while (
            !(await access(path.join(f.root, "cli-holding")).then(
              () => true,
              () => false,
            ))
          )
            await new Promise((r) => setTimeout(r, 80));
        })(),
        9000,
        "normal TUI holds live session",
      );
      await by("thread-" + id)
        .first()
        .click();
      await page
        .getByText("QA: second session complete.", { exact: true })
        .first()
        .waitFor();
      await by("composer-input").fill("retain me on conflict");
      await by("send").click();
      await page
        .getByRole("alert")
        .filter({ hasText: /另一个客户端|thread_already_active/ })
        .waitFor();
      assert.equal(
        await by("composer-input").inputValue(),
        "retain me on conflict",
      );
    } finally {
      await writeFile(path.join(f.root, "cli-release"), "ok");
      await held;
    }
    mark(
      "normal CLI PTY: both writer-conflict directions; successful after-release turn + draft retained",
      { independentInstall: !!installedCLI },
    );
  }
  if (await page.getByRole("button", { name: "关闭审阅" }).isVisible())
    await page.getByRole("button", { name: "关闭审阅" }).click();
  await by("new-thread").first().click();
  await send(deniedQuestion);
  await by("approve-deny").waitFor();
  const largeSize = await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].getContentSize(),
  );
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(710, 530),
  );
  await page.waitForFunction(() => window.innerWidth <= 750);
  const navSwitch = page.getByRole("button", { name: "切换侧栏" });
  if ((await navSwitch.getAttribute("aria-expanded")) === "true")
    await navSwitch.click();
  await by("approve-deny").click({ trial: true });
  assert(
    await by("approve-deny").evaluate((button) => {
      const r = button.getBoundingClientRect();
      return button.contains(
        document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2),
      );
    }),
    "narrow-window pending action is occluded",
  );
  await visualShot("08-approval-narrow-light");
  if (verifyPolish) {
    const currentAsk = page.getByRole("group", { name: "待审批的操作" });
    await currentAsk.getByText("操作详情", { exact: true }).click();
    assert.match(await currentAsk.innerText(), /denied\.txt/);
    assert.doesNotMatch(
      await currentAsk.innerText(),
      /untracked-large\.txt|review\.txt/,
    );
    await by("approve-deny").click({ trial: true });
    await visualShot("08a-approval-expanded-narrow-light");
  }
  await by("approve-deny").click();
  await app.evaluate(
    ({ BrowserWindow }, size) =>
      BrowserWindow.getAllWindows()[0].setContentSize(...size),
    largeSize,
  );
  if ((await navSwitch.getAttribute("aria-expanded")) === "false")
    await navSwitch.click();
  await page.getByText(receipt, { exact: true }).first().waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "denied.txt"), "utf8"),
    beforeText,
  );
  const deniedId = await threadOf(f, deniedQuestion);
  assert.notEqual(
    deniedId,
    id,
    "new conversation after release reused the original transcript",
  );
  mark("denial resolved via UI without a new mutation");
  await by("new-thread").first().click();
  await send(longQuestion);
  await page
    .getByText("QA stream is active.", { exact: false })
    .first()
    .waitFor();
  const liveId = await threadOf(f, longQuestion);
  const t = performance.now();
  await by("settings").click();
  const queueSettings = by("settings-page");
  await queueSettings.getByRole("tab", { name: "通用", exact: true }).click();
  await by("settings-follow-up").selectOption("queue");
  await page.keyboard.press("Escape");
  await queueSettings.waitFor({ state: "hidden" });
  await by("composer-input").fill("QA: queued after the stream.");
  await by("send").click();
  await page.getByLabel("待发消息", { exact: true }).waitFor();
  assert.equal(
    f.seen.some((e) => e.user === "QA: queued after the stream."),
    false,
  );
  const draft = "unsent private draft A";
  await by("composer-input").fill(draft);
  await app.evaluate(({ dialog }, dir) => {
    dialog.showOpenDialog = async () => ({ filePaths: [dir], canceled: false });
  }, f.worktree);
  await by("project-open").click();
  await page
    .getByText(path.basename(f.worktree), { exact: true })
    .first()
    .waitFor();
  assert.equal(await by("composer-input").inputValue(), "");
  await send(nextQuestion);
  await page
    .getByText("QA: second session complete.", { exact: true })
    .first()
    .waitFor();
  assert(f.metrics.streamBytes >= 65536);
  mark("separate session submitted and answered while A is still streaming", {
    streamBytes: f.metrics.streamBytes,
    switchNewSendAnswerMs: Math.round(performance.now() - t),
  });
  f.releaseStream();
  await page
    .getByRole("button", { name: path.basename(f.repo), exact: true })
    .click();
  await by("thread-" + liveId)
    .first()
    .click();
  assert.equal(await by("composer-input").inputValue(), draft);
  const expand = page
    .getByRole("button", { name: /展开完整内容|继续显示/ })
    .first();
  await expand.waitFor();
  for (let i = 0; i < 12 && (await expand.isVisible()); i++)
    await expand.click();
  await page
    .getByText("QA stream finished.", { exact: false })
    .first()
    .waitFor();
  await page.getByText(receipt, { exact: true }).first().waitFor();
  assert(f.seen.some((e) => e.user === "QA: queued after the stream."));
  const legacyExtensionNav = await by("skills").isVisible();
  if (legacyExtensionNav) await by("skills").click();
  else {
    assert.equal(await by("child-agents").count(), 0);
    assert.equal(await by("thread-agents").count(), 0);
    await by("composer-add").click();
    await by("composer-skills").click();
  }
  await page
    .getByRole("dialog", { name: "技能" })
    .getByText("qa-workflow", { exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  if (legacyExtensionNav) {
    await by("child-agents").click();
    await page.getByText("此会话没有保存子代理记录。").waitFor();
  }
  // Seed a historical child (not a live worker). The sole patch intentionally
  // never appends to, overwrites or acquires the already-owned parent thread.
  const root = path.join(f.home, ".cba", "threads"),
    shards = await readdir(root, { withFileTypes: true });
  const shard = (
    await Promise.all(
      shards
        .filter((d) => d.isDirectory())
        .map(
          async (d) =>
            await access(path.join(root, d.name, liveId + ".jsonl")).then(
              () => d.name,
              () => null,
            ),
        ),
    )
  ).find(Boolean);
  assert(shard);
  const kids = path.join(root, shard, "subagents");
  await mkdir(kids, { recursive: true });
  const shortParent = JSON.parse(
    (await readFile(path.join(root, shard, deniedId + ".jsonl"), "utf8"))
      .trim()
      .split("\n")[0],
  );
  assert(sameProject(shortParent.repository_root, f.repo));
  const childId = "qa-saved-child",
    childFile = path.join(kids, childId + ".jsonl"),
    childMsg = "QA saved child observation.";
  const childHeader = {
    schema_version: 2,
    sequence: 1,
    thread_id: childId,
    event: "thread_created",
    repository_root: shortParent.repository_root,
    subagent_origin: {
      parent_thread_id: liveId,
      name: "qa-reader",
      fork_history: "all",
      background: [
        { role: "user", content: "private inherited fixture context" },
      ],
    },
  };
  const original = (
    await readFile(path.join(root, shard, deniedId + ".jsonl"), "utf8")
  )
    .trim()
    .split("\n")
    .map(JSON.parse);
  const body = original.slice(1).map((e) => ({
    ...e,
    schema_version: 2,
    thread_id: childId,
    ...(e.event === "assistant_message_committed" ? { content: childMsg } : {}),
  }));
  const seeded =
    [childHeader, ...body].map((x) => JSON.stringify(x)).join("\n") + "\n";
  await writeFile(childFile, seeded, { flag: "wx" });
  if (legacyExtensionNav)
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "刷新" })
      .click();
  else {
    // Explicitly selecting another durable parent may not reveal this child.
    // The original parent is reread on selection, not by a global poll.
    await by("thread-" + deniedId)
      .first()
      .click();
    assert.equal(await by("thread-agents").count(), 0);
    await by("thread-" + liveId)
      .first()
      .click();
    await by("thread-agents").click();
  }
  await page.getByRole("button", { name: /qa-reader/ }).click();
  await page.getByRole("dialog").getByText(childMsg, { exact: true }).waitFor();
  assert(
    !(await page.getByRole("dialog").innerText()).includes(
      "private inherited fixture context",
    ),
  );
  assert.equal(await readFile(childFile, "utf8"), seeded);
  await page.keyboard.press("Escape");
  const childDialog = page.getByRole("dialog", { name: "子代理" });
  if (verifyPolish) {
    await childDialog.getByRole("button", { name: /qa-reader/ }).waitFor();
    assert(
      !(await childDialog.getByText(childMsg, { exact: true }).isVisible()),
      "Escape should return to the child list",
    );
    await page.keyboard.press("Escape");
  } else if (await childDialog.isVisible()) {
    await page.keyboard.press("Escape");
  }
  await childDialog.waitFor({ state: "hidden" });
  await app.evaluate(
    ({ dialog }, file) => {
      dialog.showOpenDialog = async () => ({
        filePaths: [file],
        canceled: false,
      });
    },
    path.join(f.repo, "review.txt"),
  );
  await by("composer-input").fill("");
  // Preserve the frozen visual-integrated-1 reference workflow, but verify
  // the real Plus → reference path on builds with the current Composer.
  if (await by("composer-add").isVisible()) {
    await by("composer-add").click();
    await by("composer-reference").click();
  } else {
    await by("file-reference").click();
  }
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value.trim() ===
      "review.txt",
  );
  const nBefore = f.seen.length;
  await by("composer-input").fill("@rev");
  await page.getByRole("option", { name: "review.txt", exact: true }).waitFor();
  await by("composer-input").press("Enter");
  await page.waitForFunction(
    () =>
      document.querySelector('[data-testid="composer-input"]')?.value.trim() ===
      "review.txt",
  );
  assert.equal(
    f.seen.length,
    nBefore,
    "file completion submitted a model request",
  );
  mark(
    "queue after stream, skill discovery, empty & nonempty scoped read-only child log, file chooser and inline @file",
  );
  await page
    .getByRole("button", { name: path.basename(f.worktree), exact: true })
    .click();
  await page
    .getByRole("button", { name: nextQuestion, exact: true })
    .first()
    .click();
  await page
    .getByText("QA: second session complete.", { exact: true })
    .first()
    .waitFor();
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(840, 620),
  );
  await page.emulateMedia({ colorScheme: "dark" });
  await shot("narrow-dark");
  await visualShot("09-project-conversation-narrow-dark");
  if (visualBaseline) {
    if (verifyPolish) await by("composer-input").focus();
    await page.keyboard.press(
      process.platform === "darwin" ? "Meta+k" : "Control+k",
    );
    const search = page.getByRole("dialog", { name: "查找会话" });
    await search.waitFor();
    await visualShot("10-session-search-narrow-dark");
    if (verifyPolish) {
      const filter = search.getByRole("textbox");
      await requireFocus(filter, "session search keyboard entry");
      await checkModalKeys(search);
      await filter.fill("No such QA thread anywhere");
      await search.getByText(/没有匹配|未找到/).waitFor();
    }
    await page.keyboard.press("Escape");
    await search.waitFor({ state: "hidden" });
    if (verifyPolish) {
      await requireFocus(by("composer-input"), "after keyboard search close");
      mark(
        "modal Tab cycles, Escape returns focus, child detail back/list, empty search recovery",
      );
    }
  }
  assert(await by("composer-input").isVisible());
  assert.deepEqual(pageErrors, []);
  await page.keyboard.press(
    process.platform === "darwin" ? "Meta+," : "Control+,",
  );
  await settingsSurface(page).waitFor();
  await visualShot("11-settings-narrow-dark");
  const cfg = () =>
    readFile(path.join(f.home, ".cba", "config.json"), "utf8").then(JSON.parse);
  assert.equal((await cfg()).models.default_profile, "qa");
  const model = page.getByRole("combobox", {
    name: verifyPolish ? /^(共享)?默认模型/ : /^默认模型配置/,
  });
  const permission = page.getByRole("combobox", {
    name: visualBaseline && !verifyPolish ? /^新会话默认权限/ : /^默认权限/,
  });
  if (visualBaseline) {
    if (verifyPolish) {
      const candidates = await model.getByRole("option").allTextContents();
      assert.equal(
        new Set(candidates).size,
        candidates.length,
        "same-model configurations must still have distinct picker labels",
      );
    }
    await model.selectOption("qa-alternate");
    await page.waitForFunction(() =>
      Array.from(document.querySelectorAll("select")).some(
        (s) => s.value === "qa-alternate" && !s.disabled,
      ),
    );
    assert.equal((await cfg()).models.default_profile, "qa-alternate");
  } else {
    // The historical comparison has a global picker that was deliberately
    // removed from current Desktop. Explicit defaults are tested separately.
    assert.equal(await model.count(), 0);
    assert.equal((await cfg()).models.default_profile, "qa");
  }
  assert.equal((await cfg()).permissions.mode, "ask");
  await settingsSection(page, "权限与执行");
  if (visualBaseline) {
    const confirmation = await observeConfirmations(app, { legacy: true });
    await permission.selectOption("auto");
    const [cancel] = await confirmation.records();
    assert.equal(cancel.cancelId, 0);
    assert.equal(cancel.defaultId, 0);
    assert.deepEqual(cancel.buttons, ["取消", "更改默认权限"]);
  } else {
    const prompt = app.waitForEvent("window");
    await permission.selectOption("auto");
    const confirmation = await prompt;
    await confirmation.waitForURL("**/confirmation.html");
    const cancel = confirmation.locator("#confirmation-cancel");
    assert.deepEqual(
      [
        await cancel.innerText(),
        await confirmation.locator("#confirmation-accept").innerText(),
      ],
      ["取消", "更改默认权限"],
    );
    await confirmation.waitForFunction(
      () => document.activeElement?.id === "confirmation-cancel",
    );
    await cancel.click().catch((error) => {
      if (!confirmation.isClosed()) throw error;
    });
  }
  await page.waitForFunction(() =>
    Array.from(document.querySelectorAll("select")).some(
      (s) => s.value === "ask" && !s.disabled,
    ),
  );
  assert.equal(
    (await cfg()).permissions.mode,
    "ask",
    "cancel must not change shared permission",
  );
  mark(
    "opening model settings and cancelling permission changes keeps config",
    {
      historicalModelWrite: visualBaseline,
    },
  );
  await settingsSection(page, "桌面外观");
  await page.getByRole("button", { name: "浅色" }).click();
  await page.keyboard.press("Escape");
  await by("composer-input").click();
  assert.equal(await page.locator("html").getAttribute("data-theme"), "light");
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
    "unintended horizontal overflow",
  );
  assert.deepEqual(f.errors, []);
  mark("responsive/renderer sanity (not subjective visual parity)");
  await app.close();
  app = await launch();
  page = await win();
  for (const project of [f.repo, f.worktree]) {
    const rows = page.locator(".project-row").filter({
      has: page.getByText(path.basename(project), { exact: true }),
    });
    await rows.first().waitFor();
    assert.equal(
      await rows.count(),
      1,
      "each project appears once after restart",
    );
  }
  mark("cold restart deduplicates registered projects and Rust history roots");
  if (verifyPolish && visualBaseline) {
    const nav = page.getByRole("navigation", { name: "项目与会话" });
    const renamed = nav.getByRole("button", {
      name: "QA: renamed patch thread.",
      exact: true,
    });
    if (!(await renamed.isVisible()))
      await nav
        .getByRole("button", { name: path.basename(f.repo), exact: true })
        .click();
    await renamed.waitFor();
  }
  console.log(JSON.stringify({ mode, verifyTerminal, milestones }));
} catch (e) {
  if (page) {
    console.error(
      "UI at failure:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-3000),
    );
    if (artifacts)
      await page
        .screenshot({ path: path.join(artifacts, mode + "-failure.png") })
        .catch(() => {});
  }
  throw e;
} finally {
  f.releaseStream();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
