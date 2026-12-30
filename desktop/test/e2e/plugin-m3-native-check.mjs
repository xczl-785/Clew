// Real Desktop and Rust with isolated settings and invalid client fixtures.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
assert.equal(process.platform, "darwin");
assert(
  path.isAbsolute(out ?? "") &&
    path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
);
await mkdir(out, { recursive: true });
const f = await newFixture();
let app;
try {
  const backgroundWindow = process.env.CLEW_QA_BACKGROUND_WINDOW === "1";
  let entry = desktop;
  if (backgroundWindow) {
    // Only the synthetic test process uses this launcher. Keep the real
    // Electron window hidden, with normal renderer painting and IPC available.
    entry = path.join(f.root, "background-electron.cjs");
    const content = [
      'const { app } = require("electron");',
      "app.setAppPath(" + JSON.stringify(desktop) + ");",
      'app.on("will-finish-launching", () => app.setActivationPolicy("accessory"));',
      'app.on("browser-window-created", (_, window) => {',
      "  window.show = () => {};",
      "  window.webContents.setBackgroundThrottling(false);",
      "});",
      "require(" +
        JSON.stringify(path.join(desktop, "dist", "main.cjs")) +
        ");",
    ].join("\n");
    await writeFile(entry, content);
  }
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      entry,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: f.env,
  });
  const page = await app.firstWindow();
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 990);
  }, f.repo);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(13000);
  const by = (value) => page.getByTestId(value);
  const extensions = by("extension-settings");
  const details = by("plugin-details");
  const guide = by("google-workspace-setup");
  const options = by("plugin-option-section");
  const card = (id) => by("plugin-catalog-" + id);
  const action = (name) => details.getByRole("button", { name, exact: true });
  const tab = (name) => extensions.getByRole("tab", { name, exact: true });
  const back = () => action("返回扩展与插件").click();
  const screenshot = async (name) => {
    await by("settings-scroll").evaluate((node) => {
      node.scrollTop = 0;
    });
    await page.screenshot({
      path: path.join(out, name),
      animations: "disabled",
    });
  };
  await by("project-open").click();
  await page
    .getByText(path.basename(f.repo), { exact: true })
    .first()
    .waitFor();
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-display").click();
  await by("settings-page")
    .getByRole("button", { name: "浅色", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  for (const [id, label] of [
    ["context7", "免配置查阅最新官方文档和代码示例"],
    ["github", "查看仓库、Issue 和 PR"],
    ["notion", "搜索和读取 Notion 工作区"],
    ["google-workspace", "搜索和读取 Drive 文件与 Gmail 邮件"],
  ])
    await card(id).getByText(label, { exact: true }).waitFor();
  await screenshot("clew-m3-plugin-list.png");

  for (const [id, skillTitle, translated] of [
    ["github", "GitHub 工作流技能", "查看仓库、排查 Issue 和处理 PR。"],
    [
      "notion",
      "Notion 使用指南",
      "搜索并阅读 Notion 工作区内容，也可在用户批准后更新。",
    ],
  ]) {
    await card(id).click();
    await action("安装插件").click();
    await action("停用插件").waitFor();
    const summary = details
      .locator(".cba-settings-row")
      .filter({ hasText: skillTitle });
    await summary.getByText(translated, { exact: true }).waitFor();
    if (id === "github") await screenshot("clew-m3-github-skill-zh.png");
    await back();
  }
  await tab("技能").click();
  for (const [name, translated] of [
    ["github-workflow", "查看仓库、排查 Issue 和处理 PR。"],
    [
      "notion-workspace",
      "搜索并阅读 Notion 工作区内容，也可在用户批准后更新。",
    ],
  ]) {
    const skill = extensions.getByRole("listitem").filter({
      has: page.getByText(name, { exact: true }),
    });
    await skill.getByText(translated, { exact: true }).waitFor();
  }
  await tab("插件").click();

  await card("google-workspace").click();
  await details
    .getByRole("heading", { name: "Google Workspace", exact: true })
    .waitFor();
  await action("安装插件").click();
  await action("停用插件").waitFor();
  await guide
    .getByText("http://127.0.0.1:42863/api/handoff/google/callback")
    .waitFor();
  await guide.getByRole("button", { name: "创建个人模式客户端" }).waitFor();
  await guide
    .locator('input[type="file"]')
    .setInputFiles({
      name: "test.json",
      mimeType: "application/json",
      buffer: Buffer.from(
        JSON.stringify({ installed: { client_id: "fixture" } }),
      ),
    });
  await guide
    .getByRole("alert")
    .getByText(/Web 应用/)
    .waitFor();
  for (const service of ["gmail", "drive"]) {
    const toggle = by("guided-option-" + service + "_write").getByRole(
      "switch",
    );
    assert.equal(await toggle.getAttribute("aria-checked"), "false");
    await toggle.click();
    await by("guided-option-" + service + "_write")
      .getByText("写入待授权")
      .waitFor();
    await toggle.click();
    await by("guided-option-" + service + "_write")
      .getByRole("switch", { checked: false })
      .waitFor();
  }
  await options.waitFor();
  await screenshot("clew-google-workspace-write-settings.png");
  await action("卸载插件").click();
  await action("确认卸载").click();
  await tab("MCP 服务").click();
  await by("mcp-server-clew_github").waitFor();
  assert.equal(await by("mcp-server-clew_google_workspace").count(), 0);
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify({
      nativeElectron: true,
      actualRust: true,
      backgroundWindow,
      writeDefaultsOff: true,
      rejectedDesktopClient: true,
      realGoogleAccountAccessed: false,
    }),
  );
  console.log(
    "PASS Google settings, Web client validation, per-service defaults and uninstall",
  );
} finally {
  await app?.close();
  await f.clean();
}
