// Real Electron and shared Rust, disposable Git worktrees + loopback fixture.
import { openThreadMenu } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { _electron } from "playwright-core";
import { afterText, newFixture, question, receipt } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const out = process.env.CLEW_RENDERER_OUTPUT;
const errors = [];
let app, page;
const by = (id) => page.getByTestId(id);
const panel = () => by("right-workspace");
const tab = (title) => panel().getByRole("tab", { name: title, exact: true });
const active = (title) =>
  panel().getByRole("tab", { name: title, selected: true, exact: true });
const closeTab = (title) =>
  panel().getByRole("button", { name: "关闭此标签页: " + title, exact: true });
const plus = () => panel().getByTestId("workspace-add-tab").click();
const composer = () => by("composer-input");
const expand = () =>
  panel().getByRole("button", { name: "扩大工作区", exact: true });
const exitExpanded = () =>
  panel().getByRole("button", { name: "退出全屏视图", exact: true });
const collapse = () =>
  panel().getByRole("button", { name: /^(关闭右侧工作区|关闭审阅)$/ });
const code = () => panel().getByLabel("文件差异", { exact: true });
const checkDiffIcon = async () => {
  const entry = by("review-toggle");
  assert.equal(await entry.innerText(), "", "header diff entry is icon-only");
  assert.equal(await entry.getAttribute("title"), "查看差异");
  assert.equal(
    await page.getByRole("button", { name: "查看差异", exact: true }).count(),
    1,
  );
  const bounds = await entry.boundingBox();
  const peer = await by("right-workspace-toggle").boundingBox();
  const icon = await entry.locator("svg[aria-hidden=true]").boundingBox();
  assert(bounds && peer && icon);
  assert.deepEqual([bounds.width, bounds.height], [peer.width, peer.height]);
  assert(bounds.width >= 32 && bounds.height >= 32);
  assert.deepEqual([icon.width, icon.height], [16, 16]);
  assert(bounds.x < peer.x, "diff control stays before workspace toggle");
  return entry;
};
const headerRule = () =>
  page.locator(".conversation .thread-head").evaluate((e) => {
    const r = e.getBoundingClientRect();
    const css = getComputedStyle(e);
    return [r.top, r.height, css.borderBottomWidth, css.borderBottomColor];
  });
const tabCloseReturnsToChat = async (title) => {
  await closeTab(title).click();
  await panel().waitFor({ state: "hidden", timeout: 2500 });
  assert.equal(await panel().locator('[role="tab"]').count(), 0);
  assert.equal(await composer().isVisible(), true);
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("data-testid") ===
      "right-workspace-toggle",
    null,
    { timeout: 2500 },
  );
};
const repo = (file) => path.join(f.repo, file);
const cases = [];
function mark(name) {
  cases.push(name);
  console.log("PASS", name);
}
async function shot(name) {
  if (!out) return;
  await mkdir(out, { recursive: true });
  await page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
  });
}
async function setView(width, color) {
  await app.evaluate(
    ({ BrowserWindow }, width) =>
      BrowserWindow.getAllWindows()[0].setContentSize(width, 840),
    width,
  );
  await page.emulateMedia({ colorScheme: color });
  await page.waitForFunction((wish) => innerWidth === wish, width);
}
async function note(text) {
  await panel()
    .getByRole("button", { name: /给第 .*行写反馈/ })
    .first()
    .click();
  await panel().getByRole("textbox", { name: /反馈/ }).fill(text);
  await panel()
    .getByRole("button", { name: "加入对话草稿", exact: true })
    .click();
}
const selectedFile = (file) =>
  panel().getByTestId("review-file").filter({ hasText: file });
try {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      assertIsolated(app.getPath("userData"), f.userData);
      BrowserWindow.getAllWindows()[0].hide();
      let picks = 0;
      dialog.showOpenDialog = async () => ({
        filePaths: [picks++ ? f.worktree : f.repo],
        canceled: false,
      });
      function assertIsolated(path, expected) {
        if (path !== expected) throw Error("not isolated");
      }
    },
    { userData: f.userData, repo: f.repo, worktree: f.worktree },
  );
  await setView(1320, "light");
  await by("project-open").click();
  await composer().fill("Workspace scope A");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await composer().fill("unsent draft A");
  const toggle = by("right-workspace-toggle");
  const closedHeader = await headerRule();
  await shot("00-wide-workspace-hidden");
  const diffEntry = await checkDiffIcon();
  await toggle.click();
  await active("新标签页").waitFor();
  await shot("01-wide-home");
  assert.equal(
    await toggle.count(),
    0,
    "workspace opener must be absent in split",
  );
  assert.equal(await diffEntry.isVisible(), true);
  assert.equal(
    await panel().evaluate((d) => d.open && !d.matches(":modal")),
    true,
  );
  assert.deepEqual(
    await panel().locator(".right-workspace-launches button").allTextContents(),
    ["文件", "终端", "浏览器"],
  );
  const split = await panel().evaluate((e) => e.offsetWidth);
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  const sidebar = await nav.boundingBox();
  assert(sidebar);
  await expand().click();
  await shot("01a-expanded-home");
  assert.equal(
    await toggle.count(),
    0,
    "workspace opener is absent in full view",
  );
  assert.equal(
    await panel().evaluate((d) => d.open && !d.matches(":modal")),
    true,
    "explicit expansion must stay in the workbench, not a modal top layer",
  );
  assert.equal(await composer().isVisible(), false);
  assert.equal(await by("send").isVisible(), false);
  assert.equal(
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].isFullScreen(),
    ),
    false,
  );
  assert.equal(await page.evaluate(() => document.fullscreenElement), null);
  assert.deepEqual(await nav.boundingBox(), sidebar);
  const content = await panel().boundingBox();
  assert(content);
  assert.equal(content.x, sidebar.x + sidebar.width);
  assert.equal(content.x + content.width, 1320);
  assert.equal(content.y, sidebar.y);
  assert.equal(content.height, sidebar.height);
  assert.equal(
    await by("right-workspace-conversation-title").textContent(),
    "Workspace scope A",
  );
  await tabCloseReturnsToChat("新标签页");
  assert.equal(await composer().inputValue(), "unsent draft A");
  await toggle.click();
  await active("新标签页").waitFor();
  assert.equal(await panel().locator('[role="tab"]').count(), 1);
  assert.equal(await expand().isVisible(), true);
  await expand().click();
  await exitExpanded().waitFor();
  // Open Settings through the live sidebar, then return to the same full view.
  await by("settings").click();
  await by("settings-page").waitFor();
  await page.keyboard.press("Escape");
  await by("settings-page").waitFor({ state: "hidden" });
  await exitExpanded().waitFor();
  await exitExpanded().click();
  assert.equal(
    await toggle.count(),
    0,
    "returning to split does not show the opener",
  );
  assert.equal(await panel().evaluate((e) => e.offsetWidth), split);
  assert.equal(
    await expand().evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(await composer().inputValue(), "unsent draft A");
  const splitHeader = await headerRule();
  assert.deepEqual(splitHeader.slice(0, 3), closedHeader.slice(0, 3));
  assert.equal(closedHeader[3], "rgba(0, 0, 0, 0)");
  assert.notEqual(splitHeader[3], closedHeader[3]);
  assert.equal(
    splitHeader[3],
    await panel()
      .locator(".right-workspace-bar")
      .evaluate((e) => getComputedStyle(e).borderBlockEndColor),
  );
  await tabCloseReturnsToChat("新标签页");
  assert.deepEqual(await headerRule(), closedHeader);
  await toggle.click();
  await active("新标签页").waitFor();
  assert.equal(await panel().locator('[role="tab"]').count(), 1);
  const handle = page.getByRole("separator", { name: "审阅面板宽度" });
  const width = await panel().evaluate((e) => e.offsetWidth);
  await handle.focus();
  await handle.press("ArrowLeft");
  await page.waitForFunction(
    (width) => document.querySelector(".right-workspace").offsetWidth > width,
    width,
  );
  mark(
    "wide fullscreen uses the remaining grid with live sidebar, settings return, explicit exit and original draft; split still resizes",
  );

  await diffEntry.focus();
  assert.equal(
    await diffEntry.evaluate((e) => e.matches(":focus-visible")),
    true,
  );
  await page.keyboard.press("Enter");
  await active("更改").waitFor();
  await selectedFile("untracked-large.txt").click();
  await code().waitFor();
  assert.equal(
    await selectedFile("untracked-large.txt").getAttribute("aria-pressed"),
    "true",
  );
  await code().evaluate(
    (e) => (e.scrollTop = Math.min(180, e.scrollHeight - e.clientHeight)),
  );
  await page.waitForFunction(
    () => document.querySelector(".review-code").scrollTop > 0,
  );
  const y = await code().evaluate((e) => e.scrollTop);
  await expand().click();
  await active("更改").waitFor();
  assert.equal(await code().evaluate((e) => e.scrollTop), y);
  await page.keyboard.press("Escape");
  await expand().waitFor();
  assert.equal(
    await expand().evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(await code().evaluate((e) => e.scrollTop), y);
  await plus();
  await active("新标签页").waitFor();
  await plus();
  assert.equal(await tab("新标签页").count(), 1);
  await tab("新标签页").press("ArrowRight");
  await code().waitFor();
  assert.equal(await code().evaluate((e) => e.scrollTop), y);
  await collapse().focus();
  await page.keyboard.press("Enter");
  await panel().waitFor({ state: "hidden" });
  assert.equal(await toggle.getAttribute("aria-label"), "打开右侧工作区");
  await page.waitForFunction(() =>
    document.activeElement?.matches('[data-testid="right-workspace-toggle"]'),
  );
  await page.keyboard.press("Enter");
  await active("更改").waitFor();
  assert.equal(
    await active("更改").evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(await toggle.count(), 0);
  assert.equal(
    await selectedFile("untracked-large.txt").getAttribute("aria-pressed"),
    "true",
  );
  assert.equal(await code().evaluate((e) => e.scrollTop), y);
  await by("review-toggle").click();
  assert.equal(await tab("更改").count(), 1);
  assert.equal(
    await active("更改").evaluate((e) => e === document.activeElement),
    true,
  );
  await closeTab("新标签页").click();
  await active("更改").waitFor();
  assert.equal(await tab("新标签页").count(), 0);
  await plus();
  await active("新标签页").waitFor();
  await closeTab("新标签页").click();
  await active("更改").waitFor();
  await shot("02-wide-worktree");
  await note("inspect later");
  assert.match(
    await composer().inputValue(),
    /unsent draft A[\s\S]*untracked-large\.txt[\s\S]*inspect later/,
  );
  assert.equal(
    f.seen.length,
    1,
    "workspace feedback incorrectly sent the draft",
  );
  mark(
    "full-screen Escape returns to split focus with current tab and diff scroll; header diff icon supports keyboard and click, real file selection and scoped draft feedback work",
  );

  // Split → overlay must leave conversation geometry/draft and approvals safe.
  const beforeDraft = await composer().inputValue();
  await collapse().click();
  await setView(690, "dark");
  const drawerClose = page.getByRole("button", {
    name: "关闭侧栏",
    exact: true,
  });
  if (await drawerClose.isVisible()) await drawerClose.click();
  await checkDiffIcon();
  const geometry = await composer().boundingBox();
  await toggle.click();
  await active("更改").waitFor();
  assert.equal(
    await toggle.count(),
    0,
    "workspace opener is absent in overlay",
  );
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), true);
  assert.deepEqual(await composer().boundingBox(), geometry);
  await plus();
  await active("新标签页").waitFor();
  await shot("03-narrow-home-dark");
  await expand().click();
  await exitExpanded().waitFor();
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), false);
  assert.equal(await composer().isVisible(), false);
  await shot("03a-narrow-expanded-dark");
  const sidebarToggle = page.getByRole("button", {
    name: "切换侧栏",
    exact: true,
  });
  await sidebarToggle.click();
  await drawerClose.waitFor();
  assert.equal(await panel().evaluate((e) => e.inert), true);
  await page.keyboard.press("Escape");
  await drawerClose.waitFor({ state: "hidden" });
  await exitExpanded().waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), true);
  await expand().waitFor();
  await page.keyboard.press("Escape");
  await panel().waitFor({ state: "hidden" });
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("data-testid") ===
      "right-workspace-toggle",
  );
  assert.equal(await composer().inputValue(), beforeDraft);
  assert.deepEqual(await composer().boundingBox(), geometry);
  await toggle.click();
  await active("新标签页").waitFor();
  await closeTab("更改").click();
  await active("新标签页").waitFor();
  await tabCloseReturnsToChat("新标签页");
  assert.deepEqual(await composer().boundingBox(), geometry);
  assert.equal(await composer().inputValue(), beforeDraft);
  await toggle.click();
  await active("新标签页").waitFor();
  assert.equal(await panel().locator('[role="tab"]').count(), 1);
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), true);
  await page.keyboard.press("Escape");
  await panel().waitFor({ state: "hidden" });
  mark(
    "last tab closes split, enlarged and narrow workspaces; reopening creates precisely one home and preserves the draft and focus",
  );
  await setView(1320, "light");
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await toggle.click();
  await expand().click();
  await by("new-thread").first().click();
  await panel().waitFor({ state: "hidden" });
  assert.equal(await composer().inputValue(), "");
  await toggle.click();
  await active("新标签页").waitFor();
  assert.equal(
    await tab("更改").count(),
    0,
    "another conversation inherited worktree UI state",
  );
  await collapse().click();
  await nav.getByText("Workspace scope A", { exact: true }).click();
  await page
    .getByRole("heading", { name: "Workspace scope A", exact: true })
    .waitFor();
  assert.equal(await composer().inputValue(), beforeDraft);
  await by("new-thread").first().click();
  mark(
    "narrow explicit fullscreen differs from regular overlay; Escape returns each layer and preserves draft/focus",
  );

  await composer().fill(question);
  await by("send").click();
  await by("approve-once").waitFor();
  await setView(690, "light");
  if (await drawerClose.isVisible()) await drawerClose.click();
  await toggle.click();
  await panel()
    .getByRole("button", { name: /等待审批.*返回对话/ })
    .click();
  await panel().waitFor({ state: "hidden" });
  assert.notEqual(await readFile(repo("review.txt"), "utf8"), afterText);
  await setView(1320, "light");
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("approve-once").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  assert.equal(await readFile(repo("review.txt"), "utf8"), afterText);
  // New unrelated worktree edit must appear in workspace changes, never in recorded turn report.
  const after = "A later worktree-only edit.\n";
  await writeFile(repo("review.txt"), after);
  const call = page.locator(".timeline .message-activity").first();
  await call.locator("[data-ui=disclosure-trigger]").click();
  await by("open-turn-workspace").click();
  await active("本轮改动").waitFor();
  const report = panel().getByLabel("本轮差异文本", { exact: true });
  await report.waitFor();
  const captured = await report.textContent();
  assert(captured?.includes(afterText.trim()));
  assert(!captured?.includes("later worktree-only"));
  await by("review-toggle").click();
  await selectedFile("review.txt").click();
  await code()
    .getByText(/later worktree-only/)
    .waitFor();
  await tab("本轮改动").click();
  assert.equal(await report.textContent(), captured);
  await by("open-turn-workspace").click();
  assert.equal(await tab("本轮改动").count(), 1);
  await shot("04-recorded-turn-alongside-worktree");
  await closeTab("本轮改动").click();
  await active("更改").waitFor();
  mark(
    "exact recorded report coexists with repo review; reopening does not recompute from later worktree state",
  );
  await by("settings").click();
  await by("settings-page").waitFor();
  await by("settings-back").click();
  await active("更改").waitFor();
  assert.equal(
    await selectedFile("review.txt").getAttribute("aria-pressed"),
    "true",
  );

  await by("project-open").click();
  await page.getByRole("heading", { name: "新对话", exact: true }).waitFor();
  await by("right-workspace-toggle").click();
  await active("新标签页").waitFor();
  assert.equal(
    await tab("更改").count(),
    0,
    "a separate linked worktree inherited the prior selection",
  );
  await collapse().click();
  await nav.getByText(question, { exact: true }).click();
  await by("right-workspace-toggle").click();
  await active("更改").waitFor();
  assert.equal(
    await selectedFile("review.txt").getAttribute("aria-pressed"),
    "true",
  );

  await openThreadMenu(page);
  await page.getByRole("menuitem", { name: "归档会话", exact: true }).click();
  await page.getByRole("heading", { name: "新对话", exact: true }).waitFor();
  await by("settings").click();
  const settings = by("settings-page");
  await settings
    .locator('[aria-controls="cba-settings-panel-archives"]')
    .click();
  await by("settings-archive-project").click();
  await page
    .getByRole("option", { name: path.basename(f.repo), exact: true })
    .click();
  await by("settings-archive-list")
    .getByRole("listitem")
    .filter({ hasText: question })
    .getByTestId("settings-archive-open")
    .click();
  await by("archived-readonly").waitFor();
  const savedCall = page
    .locator('.timeline .message-activity[data-tool-state="success"]')
    .first();
  await savedCall.locator("[data-ui=disclosure-trigger]").click();
  await savedCall.getByLabel("审批结果", { exact: true }).waitFor();
  await savedCall.getByTestId("open-turn-workspace").click();
  await active("本轮改动").waitFor();
  await report.waitFor();
  assert.equal(await report.textContent(), captured);
  mark(
    "restored Rust history preserves the approval and the exact recorded diff",
  );
  await by("review-toggle").click();
  await selectedFile("review.txt").click();
  await code().waitFor();
  assert.equal(
    await panel()
      .getByRole("button", { name: /给第 .*行写反馈/ })
      .count(),
    0,
  );
  assert.equal(await composer().isDisabled(), true);
  assert.equal(await by("send").isDisabled(), true);
  assert.equal(await readFile(repo("review.txt"), "utf8"), after);
  mark(
    "settings preserves the workspace; worktree scope isolated; archived review is readable but cannot add feedback or send",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(JSON.stringify(cases));
} catch (error) {
  if (page) await shot("failure").catch(() => {});
  throw error;
} finally {
  if (app) await app.close();
  await f.clean();
}
