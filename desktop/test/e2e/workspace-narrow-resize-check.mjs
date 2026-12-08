// Real Mac Electron/PTY/Guest + matching Rust fixture. Windows caption geometry
// is simulated in the renderer, not proof of native Windows behavior.
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, question, receipt, longQuestion } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const output = process.env.CLEW_RENDERER_OUTPUT;
const errors = [],
  cases = [];
const server = createServer((_req, res) => {
  res.writeHead(200, { "content-type": "text/html" });
  res.end("<!doctype html><title>Resize fixture</title><h1>Stable Guest</h1>");
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const url = `http://127.0.0.1:${server.address().port}/`;
let app, page;
const by = (id) => page.getByTestId(id);
const panel = () => by("right-workspace");
const selected = (name) =>
  panel().getByRole("tab", { name, exact: true, selected: true });
const close = () =>
  panel()
    .getByRole("button", { name: /^(关闭右侧工作区|关闭审阅)$/ })
    .click();
const expand = () =>
  panel().getByRole("button", { name: "扩大工作区", exact: true }).click();
const show = () => by("right-workspace-toggle").click();
const mark = (name) => {
  cases.push(name);
  console.log("PASS", name);
};
const resize = async (width) => {
  await app.evaluate(
    ({ BrowserWindow }, width) =>
      BrowserWindow.getAllWindows()[0].setContentSize(width, 840),
    width,
  );
  await page.waitForFunction((w) => innerWidth === w, width);
};
const shot = async (name) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.screenshot({ path: path.join(output, name + ".png") });
};
const until = async (check, message) => {
  const end = Date.now() + 8000;
  while (Date.now() < end) {
    if (await check()) return;
    await new Promise((r) => setTimeout(r, 25));
  }
  assert.fail(message);
};
const guests = () =>
  app.evaluate(({ BrowserWindow }) => {
    const w = BrowserWindow.getAllWindows()[0];
    return w.contentView.children
      .filter((v) => v.webContents && v.webContents !== w.webContents)
      .map((v) => ({
        id: v.webContents.id,
        url: v.webContents.getURL(),
        visible: v.getVisible(),
        bounds: v.getBounds(),
      }));
  });
const closeDrawer = async () => {
  const button = page.getByRole("button", { name: "关闭侧栏", exact: true });
  if (await button.isVisible()) await button.click();
};
const assertSafe = async (caption) => {
  const header = await panel().locator(".right-workspace-bar").boundingBox();
  assert(
    header && header.y >= caption,
    `workspace header overlaps ${caption}px native caption: ${JSON.stringify(header)}`,
  );
  const buttons = await panel()
    .locator(".right-workspace-actions button")
    .evaluateAll((buttons) =>
      buttons.map((b) => {
        const r = b.getBoundingClientRect();
        return { y: r.y, right: r.right };
      }),
    );
  assert(
    buttons.every((b) => b.y >= caption && b.right <= 690),
    JSON.stringify(buttons),
  );
};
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
    env: { ...f.env, SHELL: "/bin/sh" },
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await by("project-open").waitFor();
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [f.repo],
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  await resize(1320);
  await by("project-open").click();
  await by("composer-input").fill("Narrow workspace A");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await show();
  await selected("新标签页").waitFor();
  await by("review-toggle").click();
  await selected("更改").waitFor();
  // Regression: formerly becoming narrow immediately promoted an open split
  // to a top-layer modal rather than temporarily hiding its existing contents.
  await resize(690);
  await shot("red-or-hidden-narrow");
  await panel().waitFor({ state: "hidden", timeout: 2500 });
  assert.equal(
    await page
      .getByRole("button", { name: "切换侧栏", exact: true })
      .getAttribute("aria-expanded"),
    "true",
    "resize must not change left-sidebar intent",
  );
  await closeDrawer();
  await by("composer-input").fill("draft kept while auto-hidden");
  await resize(1320);
  await selected("更改").waitFor();
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), false);
  assert.equal(
    await by("composer-input").inputValue(),
    "draft kept while auto-hidden",
  );
  assert.equal(
    await by("composer-input").evaluate((e) => e === document.activeElement),
    true,
    "automatic restore must not steal composer focus",
  );
  mark(
    "split auto-hides and restores exact selection without changing left-sidebar intent or chat focus",
  );
  await expand();
  await resize(690);
  await panel().waitFor({ state: "hidden" });
  await resize(1320);
  await selected("更改").waitFor();
  assert.equal(await panel().getAttribute("data-expanded"), "true");
  await panel()
    .getByRole("button", { name: "退出全屏视图", exact: true })
    .click();
  await close();
  await resize(690);
  await resize(1320);
  await panel().waitFor({ state: "hidden" });
  mark(
    "expanded workspace restores expanded; explicitly closed workspace never revives",
  );
  // Explicit narrow opening remains useful but the modal itself must respect
  // Windows' caption strip, including conservative fallback geometry.
  await resize(690);
  await closeDrawer();
  await page.evaluate(
    () => (document.documentElement.dataset.cbaWindowChrome = "inline"),
  );
  await page.addStyleTag({
    content:
      ":root[data-cba-window-chrome]{--cba-caption-bottom:48px;--cba-caption-right:138px}",
  });
  await show();
  // A deliberately opened narrow split uses the safe modal path.
  await assertSafe(48);
  assert.equal(await panel().evaluate((d) => d.matches(":modal")), true);
  await shot("explicit-narrow-windows-inline");
  await page.evaluate(
    () => (document.documentElement.dataset.cbaWindowChrome = "inset"),
  );
  await assertSafe(48);
  await panel().getByRole("tab", { name: "新标签页", exact: true }).click();
  await resize(1320);
  await selected("新标签页").waitFor();
  await resize(690);
  await panel().waitFor({ state: "hidden" });
  await show();
  await selected("新标签页").waitFor();
  await close();
  await resize(1320);
  await panel().waitFor({ state: "hidden" });
  await page.evaluate(
    () => delete document.documentElement.dataset.cbaWindowChrome,
  );
  mark(
    "explicit narrow open keeps Windows inline/fallback caption safe; close cancels restoration",
  );
  // Live resources belong to the tabs, not panel presentation.
  await show();
  await by("workspace-add-tab").click();
  await panel().getByRole("button", { name: "终端", exact: true }).click();
  await panel()
    .getByTestId("terminal-status")
    .getByText("运行中", { exact: true })
    .waitFor();
  const term = panel().locator(".local-terminal").filter({ visible: true });
  await term.locator("textarea.xterm-helper-textarea").focus();
  await page.keyboard.insertText(
    "echo $$ > resize-shell.pid; while [ ! -f resize-release ]; do sleep 0.1; done; printf 'RESIZE-PTY-%s\\n' 'SURVIVED'",
  );
  await page.keyboard.press("Enter");
  await until(
    async () =>
      !!(await readFile(path.join(f.repo, "resize-shell.pid"), "utf8").catch(
        () => "",
      )),
    "PTY PID marker",
  );
  const shellPid = Number(
    (await readFile(path.join(f.repo, "resize-shell.pid"), "utf8")).trim(),
  );
  await by("workspace-add-tab").click();
  await by("workspace-home-input").fill(url);
  await by("workspace-home-input").press("Enter");
  await selected("浏览器 1").waitFor();
  await until(
    async () => (await guests()).some((g) => g.url === url && g.visible),
    "native Guest created and visible",
  );
  const native = (await guests()).find((g) => g.url === url);
  // Synthetic page state proves this remains the same Guest, not a reload.
  await app.evaluate(
    ({ webContents }, id) =>
      webContents
        .fromId(id)
        .executeJavaScript("window.resizeMarker='retained'"),
    native.id,
  );
  await by("composer-input").fill(longQuestion);
  await by("send").click();
  await until(
    () => f.metrics.streamBytes > 0,
    "live Rust/model stream started",
  );
  const initialBytes = f.metrics.streamBytes;
  await resize(690);
  await panel().waitFor({ state: "hidden" });
  await until(
    async () => (await guests()).every((g) => !g.visible),
    "hidden Guest is not detached or destroyed",
  );
  assert.equal((await guests()).find((g) => g.url === url).id, native.id);
  process.kill(shellPid, 0);
  await writeFile(path.join(f.repo, "resize-release"), "release fixture only");
  await until(
    () => f.metrics.streamBytes > initialBytes,
    "model stream continues while right workspace hidden",
  );
  await resize(1320);
  await selected("浏览器 1").waitFor();
  await until(
    async () => (await guests()).some((g) => g.id === native.id && g.visible),
    "same Guest restored",
  );
  assert.equal(
    await app.evaluate(
      ({ webContents }, id) =>
        webContents.fromId(id).executeJavaScript("window.resizeMarker"),
      native.id,
    ),
    "retained",
  );
  await panel().getByRole("tab", { name: "终端 1", exact: true }).click();
  await term
    .locator(".xterm-rows")
    .getByText("RESIZE-PTY-SURVIVED", { exact: true })
    .waitFor();
  process.kill(shellPid, 0);
  f.releaseStream();
  await by("send").waitFor();
  mark(
    "same native Guest and live PTY survive auto-hide/restore while Rust model task continues",
  );

  // Settings and approvals remain foreground owners even across restoration.
  await panel().getByRole("tab", { name: "浏览器 1", exact: true }).click();
  await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("settings").click();
  await by("settings-page").waitFor();
  await resize(690);
  await resize(1320);
  await until(
    async () => (await guests()).every((g) => !g.visible),
    "settings keep native Guest hidden after resize restoration",
  );
  await by("settings-page").waitFor();
  await page.keyboard.press("Escape");
  await by("settings-page").waitFor({ state: "hidden" });
  await selected("浏览器 1").waitFor();
  await until(
    async () => (await guests()).some((g) => g.id === native.id && g.visible),
    "Guest returns only after settings closes",
  );
  await by("composer-input").fill(question);
  await by("send").click();
  await by("approve-once").waitFor();
  await by("approve-once").focus();
  await resize(690);
  await closeDrawer();
  await by("approve-once").focus();
  await resize(1320);
  assert.equal(
    await by("approve-once").evaluate((e) => e === document.activeElement),
    true,
    "resize cannot take approval focus",
  );
  assert.match(
    await readFile(path.join(f.repo, "review.txt"), "utf8"),
    /^Before/,
  );
  await by("approve-once").click();
  await by("send").waitFor();
  mark(
    "settings stay above native Guest and pending approval retains focus without auto-approval",
  );

  // Conversation switch cancels only panel intent, not the original resources.
  await resize(690);
  await panel().waitFor({ state: "hidden" });
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await by("new-thread").first().click();
  await resize(1320);
  await panel().waitFor({ state: "hidden" });
  await show();
  await selected("新标签页").waitFor();
  assert.equal(
    await panel().getByRole("tab", { name: "浏览器 1", exact: true }).count(),
    0,
  );
  await close();
  await by("composer-input").fill("Narrow workspace B");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByText("Narrow workspace A", { exact: true })
    .click();
  await panel().waitFor({ state: "hidden" });
  await show();
  await selected("浏览器 1").waitFor();
  assert.equal((await guests()).find((g) => g.url === url).id, native.id);
  // Existing-session A→B→A exercises selectView's effect, not just New thread.
  await resize(690);
  await panel().waitFor({ state: "hidden" });
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  for (const title of ["Narrow workspace B", "Narrow workspace A"]) {
    if (!(await nav.getByText(title, { exact: true }).isVisible()))
      await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
    await nav.getByText(title, { exact: true }).click();
    await page.getByRole("heading", { name: title, exact: true }).waitFor();
  }
  await resize(1320);
  await panel().waitFor({ state: "hidden" });
  await show();
  await selected("浏览器 1").waitFor();
  assert.equal((await guests()).find((g) => g.url === url).id, native.id);
  mark(
    "switching scope clears restoration intent; reopening source keeps original selected tab and Guest",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  if (output)
    await writeFile(
      path.join(output, "result.json"),
      JSON.stringify({ cases, errors }, null, 2),
    );
} finally {
  await app?.close();
  await new Promise((done) => server.close(done));
  await f.clean();
}
