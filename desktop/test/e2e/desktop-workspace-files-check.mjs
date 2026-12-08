import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, rm, symlink, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const out = process.env.CLEW_RENDERER_OUTPUT;
const f = await newFixture();
const plain = path.join(f.root, "Plain workspace");
const markdown =
  "# Local handbook\n\n[Chinese document](notes/%E4%B8%AD%E6%96%87%20%E8%AF%B4%E6%98%8E.txt)\n\n[External reference](https://example.org/passive)\n\n[Outside file](../outside.txt)\n\n![test media](https://example.org/no-network)\n\n<div>raw HTML must not render</div>\n";
const lineText =
  Array.from({ length: 180 }, (_, i) =>
    i === 141 ? "" : `# 源码第 ${i + 1} 行`,
  ).join("\r\n") + "\r\n";
const html = '<html><script>document.title="this must not run"</script></html>';
let app, page;
const errors = [];
const by = (id) => page.getByTestId(id);
const right = () => by("right-workspace");
const active = () => right().getByRole("tabpanel").filter({ visible: true });
const tabs = () => right().getByRole("tab");
const tab = (label) => right().getByRole("tab", { name: label, exact: true });
const rb = (label) => right().getByRole("button", { name: label, exact: true });
const tree = () => active().getByTestId("workspace-tree");
const row = (s) =>
  tree()
    .locator("[data-tree-path]")
    .filter({
      has: page.locator("bdi", { hasText: new RegExp("^" + s + "$", "u") }),
    });
const entry = (s) =>
  active()
    .locator("[data-file-result]")
    .filter({ has: page.getByText(s, { exact: true }) });
const openWorkspace = () => by("right-workspace-toggle").click();
const home = () => by("workspace-add-tab").click();
const lookup = () => by("workspace-home-input");
const iconShape = async (button) => {
  const svg = button.locator("svg");
  assert.equal(await svg.getAttribute("width"), "16");
  assert.equal(await svg.getAttribute("height"), "16");
  assert.equal(await svg.getAttribute("aria-hidden"), "true");
  return await svg.innerHTML();
};
const selectFiles = async () => {
  await home();
  await rb("文件").click();
  await tree().waitFor();
};
const width = async (w, dark = false) => {
  await app.evaluate(
    ({ BrowserWindow }, w) =>
      BrowserWindow.getAllWindows()[0].setContentSize(w, 820),
    w,
  );
  await page.emulateMedia({ colorScheme: dark ? "dark" : "light" });
  await page.waitForFunction((w) => innerWidth === w, w);
};
async function shot(name) {
  if (!out) return;
  await mkdir(out, { recursive: true });
  await page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
    scale: "css",
  });
}
try {
  await mkdir(path.join(plain, "notes"), { recursive: true });
  await mkdir(path.join(plain, "second"));
  await mkdir(path.join(plain, "empty"));
  await mkdir(path.join(plain, ".svn"));
  await writeFile(path.join(plain, "README.md"), markdown);
  await writeFile(path.join(plain, "notes", "跳转 示例.md"), lineText);
  await writeFile(path.join(plain, "second", "跳转 示例.md"), "# wrong file");
  await mkdir(path.join(plain, "node_modules"));
  await writeFile(
    path.join(plain, "notes", "uncertain.txt"),
    "visible candidate",
  );
  await writeFile(
    path.join(plain, "node_modules", "uncertain.txt"),
    "unscanned same name",
  );

  await writeFile(
    path.join(plain, "notes", "中文 说明.txt"),
    "普通纯文本，不依赖 Git。",
  );
  await writeFile(path.join(plain, "second", "中文 说明.txt"), "另一副本");
  await writeFile(path.join(plain, "www.baidu.com"), "just a filename");
  await writeFile(path.join(plain, "site.html"), html);
  await writeFile(path.join(plain, "report.pdf"), "%PDF-1.0");
  await writeFile(path.join(plain, "big.txt"), Buffer.alloc(280 * 1024, 0x61));
  await writeFile(path.join(plain, "disappears.txt"), "disappears");
  await writeFile(
    path.join(plain, "image.png"),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jMioAAAAASUVORK5CYII=",
      "base64",
    ),
  );
  await writeFile(path.join(f.root, "outside.txt"), "outside the workspace");
  if (process.platform !== "win32") {
    for (const link of ["link.txt", "notes/link.txt"])
      await symlink(path.join(f.root, "outside.txt"), path.join(plain, link));
  }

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
    cwd: plain,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  page.on("pageerror", (e) => errors.push(e.message));
  const remote = [];
  page.on("request", (r) => {
    if (/^https?:/.test(r.url())) remote.push(r.url());
  });
  await app.evaluate(
    ({ app, BrowserWindow, dialog, shell, ipcMain }, paths) => {
      if (app.getPath("userData") !== paths[0]) throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].hide();
      const choices = paths.slice(1);
      dialog.showOpenDialog = async () => ({
        filePaths: [choices.shift()],
        canceled: false,
      });
      globalThis.revealedTestFile = "";
      shell.showItemInFolder = (location) => {
        globalThis.revealedTestFile = location;
      };
      globalThis.filesTestGitReads = 0;
      ipcMain.removeHandler("cba:reviewFiles");
      ipcMain.handle("cba:reviewFiles", () => {
        globalThis.filesTestGitReads++;
        throw Error("File browsing must not query Git");
      });
    },
    [f.userData, plain, f.worktree],
  );
  await width(1440);
  await by("project-open").click();
  await by("composer-input").fill("independent file test draft");
  await openWorkspace();
  await rb("文件").click();
  await tree().waitFor();
  await row("notes").click();
  await row("中文 说明.txt").waitFor();
  assert.equal(await row("notes").getAttribute("aria-expanded"), "true");
  assert.equal(await row("link.txt").count(), 0);
  await row("empty").click();
  await right().getByText("此文件夹为空", { exact: true }).waitFor();
  await shot("01-tree-split");
  await row("README.md").click();
  await page
    .getByRole("heading", { name: "Local handbook", exact: true })
    .waitFor();
  assert.equal(
    await active()
      .getByRole("button", { name: "Outside file", exact: true })
      .count(),
    0,
  );
  assert.equal(
    await active()
      .getByRole("button", { name: "External reference", exact: true })
      .count(),
    0,
  );
  assert.equal(await active().locator("img").count(), 0);
  await rb("源码").click();
  assert.equal(
    await active().getByTestId("workspace-file-source").textContent(),
    markdown,
  );
  await rb("渲染预览").click();
  await rb("扩大工作区").click();
  await tree().waitFor();
  await shot("02-wide-preview-with-tree");
  const previewBox = await active()
    .locator(".workspace-file-scroll")
    .boundingBox();
  const treeBox = await tree().boundingBox();
  assert(previewBox && treeBox && previewBox.x < treeBox.x);
  const hideTree = rb("隐藏文件目录");
  const shape = await iconShape(hideTree);
  assert.equal(
    await hideTree.locator("svg rect").count(),
    0,
    "directory icon must not be an outline of the workspace pane",
  );
  assert.equal(await hideTree.getAttribute("aria-expanded"), "true");
  assert.equal(await hideTree.getAttribute("title"), "隐藏文件目录");
  const openBounds = await hideTree.boundingBox();
  const activeBackground = await hideTree.evaluate(
    (e) => getComputedStyle(e).backgroundColor,
  );
  await hideTree.click();
  assert.equal(await tree().count(), 0);
  const showTree = rb("显示文件目录");
  await page.mouse.move(500, 125);
  const closedBounds = await showTree.boundingBox();
  assert(openBounds && closedBounds);
  assert.deepEqual(
    [openBounds.width, openBounds.height],
    [closedBounds.width, closedBounds.height],
  );
  assert.equal(await iconShape(showTree), shape);
  assert.equal(await showTree.getAttribute("aria-expanded"), "false");
  assert.equal(await showTree.getAttribute("title"), "显示文件目录");
  assert.notEqual(
    await showTree.evaluate((e) => getComputedStyle(e).backgroundColor),
    activeBackground,
  );
  await shot("02b-wide-preview-tree-folded");
  await showTree.click();
  await tree().waitFor();
  assert.equal(await row("notes").getAttribute("aria-expanded"), "true");
  await rb("Chinese document").click();
  await active()
    .getByText("普通纯文本，不依赖 Git。", { exact: true })
    .waitFor();
  await row("中文 说明.txt").click();
  assert.equal(await tab("中文 说明.txt").count(), 1);
  await rb("退出全屏视图").click();
  await page.waitForFunction(
    () =>
      !document.querySelector(
        '[role="tabpanel"]:not([hidden]) .workspace-file-body.with-tree',
      ),
  );
  await width(680, true);
  await right().waitFor({ state: "hidden" });
  const narrowDrawer = page.getByRole("button", {
    name: "关闭侧栏",
    exact: true,
  });
  if (await narrowDrawer.isVisible()) await narrowDrawer.click();
  await openWorkspace();
  await rb("显示文件目录").click();
  await rb("返回预览").waitFor();
  assert.notEqual(await iconShape(rb("返回预览")), shape);
  await tree().waitFor();
  assert.equal(
    await tree()
      .getByRole("searchbox")
      .evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(await row("notes").getAttribute("aria-expanded"), "true");
  assert.equal(await row("中文 说明.txt").getAttribute("aria-current"), "true");
  assert.equal(await active().getByTestId("workspace-file-source").count(), 0);
  await shot("03-narrow-tree");
  await page.keyboard.press("Escape");
  await active().getByTestId("workspace-file-source").waitFor();
  assert.equal(
    await rb("显示文件目录").evaluate((e) => e === document.activeElement),
    true,
  );
  await shot("04-narrow-preview");
  await rb("关闭右侧工作区").click();
  await right().waitFor({ state: "hidden" });
  const closeSidebar = page.getByRole("button", {
    name: "关闭侧栏",
    exact: true,
  });
  if (await closeSidebar.isVisible()) await closeSidebar.click();
  await openWorkspace();
  await active()
    .getByText("普通纯文本，不依赖 Git。", { exact: true })
    .waitFor();
  await width(1440);
  await tab("文件").click();
  assert.equal(await row("notes").getAttribute("aria-expanded"), "true");
  console.log(
    "PASS non-Git project tree; real Markdown/source/local link; independent wide tree, narrow single surface, focus, hide/scope state",
  );

  await home();
  await lookup().fill("中文 说明");
  await entry("notes/中文 说明.txt").waitFor();
  await entry("second/中文 说明.txt").waitFor();
  await shot("05-homonym-search");
  await lookup().press("Escape");
  assert.equal(await lookup().inputValue(), "");
  await lookup().fill("www.baidu.com");
  await entry("www.baidu.com").waitFor();
  await right()
    .getByRole("button", { name: /打开网页/ })
    .waitFor();
  await lookup().press("Enter");
  await tab("www.baidu.com").waitFor();
  assert.equal(
    await right()
      .getByRole("tab", { name: /浏览器 \d/ })
      .count(),
    0,
  );
  assert.equal(await app.evaluate(() => globalThis.filesTestGitReads), 0);
  assert.deepEqual(remote, []);
  console.log(
    "PASS keyboard file search; exact homonyms have relative paths; explicit and ambiguous URL behave without Git or speculative networking",
  );

  const lineTab = tab("跳转 示例.md");
  const targetLine = (line) => active().locator(`[data-source-line="${line}"]`);
  const jump = async (input, name, useMouse = false) => {
    await home();
    await lookup().fill(input);
    if (name) {
      await entry(name).waitFor({ timeout: 3000 });
      if (useMouse) {
        await entry(name).click();
        return;
      }
    }
    await lookup().press("Enter");
  };
  const assertLineVisible = async (line, expected) => {
    const target = targetLine(line);
    await target.waitFor();
    assert.equal(await target.textContent(), expected);
    await page.waitForFunction((number) => {
      const item = document.querySelector(
        `[role="tabpanel"]:not([hidden]) [data-source-line="${number}"]`,
      );
      const scroller = item?.closest(".workspace-file-scroll");
      if (!item || !scroller) return false;
      const rect = item.getBoundingClientRect();
      const viewport = scroller.getBoundingClientRect();
      return (
        rect.height > 0 &&
        rect.top >= viewport.top &&
        rect.bottom <= viewport.bottom + 1
      );
    }, line);
  };
  await jump("notes/跳转 示例.md:129", "notes/跳转 示例.md");
  await assertLineVisible(129, "# 源码第 129 行");
  assert.equal(
    await active().getByTestId("workspace-file-source").textContent(),
    lineText,
  );
  assert.equal(await lineTab.getAttribute("title"), "notes/跳转 示例.md");
  await shot("06-line-jump");
  await home();
  await lookup().fill("跳转 示例.md:142");
  await entry("notes/跳转 示例.md").waitFor();
  await entry("second/跳转 示例.md").waitFor();
  await lookup().press("Enter");
  assert.equal(await active().getByTestId("workspace-home-input").count(), 1);
  await entry("notes/跳转 示例.md").click();
  await assertLineVisible(142, "");
  assert.equal(await lineTab.count(), 1);
  await jump("uncertain.txt:1", "notes/uncertain.txt");
  assert.equal(
    await active().getByTestId("workspace-home-input").count(),
    1,
    "one partial result is not verified unique",
  );
  await lookup().press("ArrowDown");
  await lookup().press("Enter");
  await assertLineVisible(1, "visible candidate");
  await jump("notes/跳转 示例.md:181", "notes/跳转 示例.md");
  await assertLineVisible(181, "");
  await jump("notes/跳转 示例.md:182", "notes/跳转 示例.md");
  await active().getByText("文件没有第 182 行。").waitFor();
  assert.equal(await active().locator("[data-source-line]").count(), 0);
  await jump("notes/跳转 示例.md:0");
  await active().getByText("行号必须是从 1 开始的整数。").waitFor();
  await jump("report.pdf:2", "report.pdf", true);
  await active().getByText("此文件无法定位到指定行。").waitFor();
  assert.equal(await active().locator("[data-source-line]").count(), 0);
  await jump("notes/no-such.txt:2");
  await active().getByText("文件或文件夹已不存在。", { exact: true }).waitFor();
  if (process.platform !== "win32") {
    await jump("notes/link.txt:1");
    await active()
      .getByText("此路径不在可读取范围内。", { exact: true })
      .waitFor();
    assert.equal(await active().getByText("outside the workspace").count(), 0);
  }
  await width(680, true);
  await right().waitFor({ state: "hidden" });
  const lineDrawer = page.getByRole("button", {
    name: "关闭侧栏",
    exact: true,
  });
  if (await lineDrawer.isVisible()) await lineDrawer.click();
  await openWorkspace();
  await jump("notes/跳转 示例.md:30", "notes/跳转 示例.md");
  await assertLineVisible(30, "# 源码第 30 行");
  await shot("07-line-jump-narrow");
  await width(1440);
  assert.equal(
    await by("composer-input").inputValue(),
    "independent file test draft",
  );
  assert.deepEqual(remote, []);
  assert.equal(
    await readFile(path.join(plain, "notes", "跳转 示例.md"), "utf8"),
    lineText,
  );
  console.log(
    "PASS explicit file:line, disambiguation, CRLF/empty/last line, visible source, tab reuse, invalid/unsupported/missing, no requests or writes",
  );

  await tab("文件").click();
  await row("site\\.html").click();
  assert.equal(
    await active().getByTestId("workspace-file-source").textContent(),
    html,
  );
  assert.notEqual(await page.title(), "this must not run");
  await tab("文件").click();
  await row("report\\.pdf").click();
  await active().getByText("此文件无法在此预览", { exact: true }).waitFor();
  await rb("在文件管理器中显示").click();
  await app.evaluate(
    ({ BrowserWindow }, p) => {
      if (
        BrowserWindow.getAllWindows().length !== 1 ||
        globalThis.revealedTestFile !== p
      )
        throw Error("wrong reveal target");
    },
    path.join(plain, "report.pdf"),
  );
  await tab("文件").click();
  await row("big\\.txt").click();
  await active().getByText("文件太大，未加载预览", { exact: true }).waitFor();
  await tab("文件").click();
  await row("image\\.png").click();
  await page.waitForFunction(
    () => document.querySelector(".workspace-file-image")?.naturalWidth === 1,
  );
  await tab("文件").click();
  await row("disappears\\.txt").waitFor();
  await rm(path.join(plain, "disappears.txt"));
  await row("disappears\\.txt").click();
  await active().getByText("文件或文件夹已不存在。", { exact: true }).waitFor();
  await writeFile(path.join(plain, "disappears.txt"), "Restored");
  await rb("重试").click();
  await active().getByText("Restored", { exact: true }).waitFor();
  assert.equal(await readFile(path.join(plain, "README.md"), "utf8"), markdown);
  const project = (await page.evaluate(() => window.clew.projects())).find(
    (x) => x.name === "Plain workspace",
  );
  assert(project);
  await assert.rejects(
    page.evaluate(
      (p) => window.clew.workspaceFilesPreview(p, "../outside.txt"),
      project.id,
    ),
    /workspace_files_blocked/,
  );
  console.log(
    "PASS HTML is only escaped source, raster, PDF fallback and scoped reveal, bounded large files, missing/retry and no writes",
  );

  if (!(await by("project-open").isVisible())) {
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  }
  await by("project-open").click();
  await right().waitFor({ state: "hidden" });
  await openWorkspace();
  await selectFiles();
  await tree().getByText(path.basename(f.worktree), { exact: true }).waitFor();
  assert.equal(await row("notes").count(), 0);
  assert.equal(await tabs().count(), 2);
  assert.deepEqual(errors, []);
  assert.equal(f.seen.length, 0);
  console.log(
    "PASS actual linked worktree does not inherit another project's file paths, tabs or scope; no Agent call",
  );
} catch (error) {
  if (page && out) await shot("failure").catch(() => {});
  throw error;
} finally {
  await app?.close();
  await f.clean();
}
