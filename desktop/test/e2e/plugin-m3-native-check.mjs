// The real Desktop + Rust settings flows, with a native fixture CLI that cannot
// connect to Google. Use an absolute isolated CLEW_QA_TMPDIR and evidence path.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { access, mkdir, readFile, rename, writeFile } from "node:fs/promises";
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
  const binDir = path.join(f.home, "bin");
  const cli = path.join(binDir, "gwscli");
  const compiled = path.join(f.root, "gwscli-fixture");
  const source = path.join(f.root, "gwscli.c");
  const mode = path.join(f.home, ".clew-gws-smoke-mode");
  const authHome = path.join(
    f.home,
    "Library",
    "Application Support",
    "gwscli",
  );
  const token = path.join(authHome, "token.json");
  const client = path.join(authHome, "client_credentials.json");
  await mkdir(binDir);
  await writeFile(
    source,
    String.raw`
    #include <stdio.h>
    #include <stdlib.h>
    #include <string.h>
    int main(int argc, char **argv) {
      const char *home = getenv("HOME");
      const char *telemetry = getenv("GWSCLI_TELEMETRY_ENABLED");
      if (!home || !telemetry || strcmp(telemetry, "0") || getenv("GWSCLI_OAUTH_TOKEN")) return 99;
      if (argc == 2 && !strcmp(argv[1], "version")) { puts("gwscli 2026.12.17 synthetic"); return 0; }
      if (argc != 3 || strcmp(argv[1], "auth") || strcmp(argv[2], "status")) return 98;
      char fixture[4096], mode[24] = "";
      if (snprintf(fixture, sizeof(fixture), "%s/.clew-gws-smoke-mode", home) >= (int)sizeof(fixture)) return 97;
      FILE *m = fopen(fixture, "r");
      if (m) { (void)fgets(mode, sizeof(mode), m); fclose(m); }
      if (strncmp(mode, "scope", 5) && strncmp(mode, "ready", 5) && strncmp(mode, "writable", 8)) {
        puts("Not logged in. Run gwscli auth login.");
        return 1;
      }
      puts("Granted the following scopes:");
      puts("  - https://www.googleapis.com/auth/drive.readonly");
      if (!strncmp(mode, "ready", 5) || !strncmp(mode, "writable", 8)) puts("  - https://www.googleapis.com/auth/gmail.readonly");
      if (!strncmp(mode, "writable", 8)) {
        puts("  - https://www.googleapis.com/auth/drive.file");
        puts("  - https://www.googleapis.com/auth/gmail.compose");
      }
      puts("Profile: synthetic-identity-must-not-leak");
      return 0;
    }
  `,
  );
  execFileSync("/usr/bin/cc", [source, "-o", compiled], {
    env: f.env,
    stdio: "inherit",
  });

  // Never allow the empty-PATH-case to fall through to an actual installed CLI.
  const systemCliPaths = [
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
  ];
  const hasRealCli = (
    await Promise.all(
      systemCliPaths.map((dir) =>
        access(path.join(dir, "gwscli")).then(
          () => true,
          () => false,
        ),
      ),
    )
  ).some(Boolean);
  if (hasRealCli) await rename(compiled, cli);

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
    env: {
      ...f.env,
      PATH: [binDir, "/usr/bin", "/bin", "/usr/sbin", "/sbin"].join(
        path.delimiter,
      ),
    },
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
  const guide = by("plugin-guided-setup");
  const options = by("plugin-option-section");
  const card = (id) => by("plugin-catalog-" + id);
  const action = (name) => details.getByRole("button", { name, exact: true });
  const tab = (name) => extensions.getByRole("tab", { name, exact: true });
  const back = () => action("返回扩展与插件").click();
  const step = (i) => guide.getByRole("listitem").nth(i - 1);
  const badge = (i, name) =>
    step(i).getByRole("status").getByText(name, { exact: true }).waitFor();
  const check = () =>
    guide.getByRole("button", { name: "重新检测", exact: true }).click();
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
  await guide.getByRole("heading", { name: "连接向导", exact: true }).waitFor();
  assert.equal(await guide.getByRole("listitem").count(), 3);
  for (const [n, title] of [
    [1, "安装本机 CLI"],
    [2, "完成本机授权"],
    [3, "检测并连接"],
  ])
    await step(n).getByRole("heading", { name: title, exact: true }).waitFor();
  const installGuide = guide.getByRole("button", { name: "查看官方安装指南" });
  assert.match(
    await installGuide.getAttribute("title"),
    /^https:\/\/developers\.google\.com\/workspace\/guides\/workspace-cli#manual-install$/,
  );
  const authGuide = guide.getByRole("button", { name: "查看个人项目设置指南" });
  assert.match(
    await authGuide.getAttribute("title"),
    /^https:\/\/developers\.google\.com\/workspace\/guides\/workspace-cli#personal-mode$/,
  );
  assert(await action("重新检测").isDisabled());
  assert.equal(await by("plugin-key-section").count(), 0);
  assert.equal(await by("plugin-oauth-section").count(), 0);

  await action("安装插件").click();
  await action("停用插件").waitFor();
  // Installation and showing a detail remain passive (even if gwscli exists).
  await badge(1, "尚未检测");
  await badge(3, "未连接");
  if (!hasRealCli) {
    await check();
    await badge(1, "未找到 CLI");
    await rename(compiled, cli);
  }
  await check();
  await badge(1, "已安装");
  await badge(2, "待授权");
  await badge(3, "未连接");

  await mkdir(authHome, { recursive: true });
  await writeFile(token, "synthetic-token-first\n");
  await writeFile(client, "synthetic-client\n");
  await writeFile(mode, "scope\n");
  await check();
  await badge(2, "读取权限不足");
  assert.equal(await details.getByText("已连接", { exact: true }).count(), 0);
  await guide
    .getByText("gwscli auth login drive gmail", {
      exact: true,
    })
    .waitFor();

  // Verify copy without touching the user's actual clipboard.
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (value) => {
          window.__m3CopiedCommand = value;
        },
      },
    });
  });
  await guide
    .getByRole("button", { name: "复制授权命令", exact: true })
    .click();
  assert.equal(
    await page.evaluate(() => window.__m3CopiedCommand),
    "gwscli auth login drive gmail",
  );

  const guiSwitch = (id) => by("guided-option-" + id).getByRole("switch");
  const gmail = guiSwitch("gmail");
  const drive = guiSwitch("drive");
  const driveWrite = guiSwitch("drive_write");
  const gmailWrite = guiSwitch("gmail_write");
  assert.equal(await driveWrite.isChecked(), false);
  assert.equal(await gmailWrite.isChecked(), false);
  await options.getByText(/默认只读.*当前会话权限/).waitFor();
  await gmail.click();
  await guide.getByText("gwscli auth login drive", { exact: true }).waitFor();
  assert(await drive.isDisabled(), "the active last service cannot be cleared");
  assert(
    await gmailWrite.isDisabled(),
    "a disabled service cannot request writing",
  );
  await check();
  await badge(3, "本机检查通过");
  assert.equal(await details.getByText("已连接", { exact: true }).count(), 0);
  await gmail.click();
  await guide
    .getByText("gwscli auth login drive gmail", {
      exact: true,
    })
    .waitFor();
  await badge(1, "尚未检测");
  assert.equal(
    await guide.getByText("本机检查通过", { exact: true }).count(),
    0,
  );

  await writeFile(mode, "ready\n");
  await check();
  await badge(2, "已授权");
  await badge(3, "本机检查通过");
  await driveWrite.click();
  await by("guided-write-scope").waitFor();
  assert.match(await by("guided-write-scope").textContent(), /读取仍可用/);
  await by("guided-option-drive_write")
    .getByText("写入权限不足", { exact: true })
    .waitFor();
  // The current guide distinguishes confirmed read capability from missing
  // requested write scopes; never claim full authorization in this state.
  await badge(2, "读取已授权");
  await badge(3, "读取检查通过");
  assert.equal(
    await guide.getByText("本机检查通过", { exact: true }).count(),
    0,
  );
  assert.equal(await gmailWrite.isChecked(), false);
  // Native application, actual Rust capability states; zoom only this fixture
  // dedicated window to fit the connection checklist and all service controls.
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].webContents.setZoomFactor(0.82);
  });
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  const fit = await by("settings-scroll").evaluate((scroll) => {
    scroll.scrollTop = 0;
    const bounds = scroll.getBoundingClientRect();
    const panel = scroll.querySelector('[data-testid="plugin-option-section"]');
    const auth = scroll.querySelector('[data-testid="plugin-guided-setup"]');
    return Boolean(
      panel &&
      auth &&
      auth.getBoundingClientRect().top >= bounds.top &&
      panel.getBoundingClientRect().bottom <= bounds.bottom + 1,
    );
  });
  assert(fit, "Google options and guidance must be visible in one screenshot");
  await screenshot("clew-google-workspace-write-settings.png");
  if (backgroundWindow) {
    const nativeWindow = await app.evaluate(({ BrowserWindow }) => {
      const window = BrowserWindow.getAllWindows()[0];
      return { focused: window.isFocused(), visible: window.isVisible() };
    });
    assert.deepEqual(nativeWindow, { focused: false, visible: false });
  }
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].webContents.setZoomFactor(1);
  });
  // An explicit local re-check sees the fixture's newly granted write scopes.
  await writeFile(mode, "writable\n");
  await by("guided-option-drive_write")
    .getByRole("button", { name: "重新检测", exact: true })
    .click();
  await by("guided-option-drive_write")
    .getByText("写入已就绪", { exact: true })
    .waitFor();
  await by("guided-write-scope").waitFor({ state: "hidden" });
  await gmailWrite.click();
  await by("guided-option-gmail_write")
    .getByText("写入已就绪", { exact: true })
    .waitFor();
  await driveWrite.click();
  await by("guided-option-drive_write")
    .getByText("写入已就绪", { exact: true })
    .waitFor({ state: "hidden" });
  assert.equal(
    await gmailWrite.isChecked(),
    true,
    "the other service keeps its write setting",
  );
  await gmailWrite.click();
  await by("guided-option-gmail_write")
    .getByText("写入已就绪", { exact: true })
    .waitFor({ state: "hidden" });
  await writeFile(mode, "ready\n");
  await badge(3, "本机检查通过");
  await back();
  await tab("MCP 服务").click();
  const managed = by("mcp-server-clew_google_workspace");
  await managed.getByText("本机命令行", { exact: true }).waitFor();
  await managed.getByText("由插件添加", { exact: true }).waitFor();
  await managed.getByRole("button", { name: "管理插件", exact: true }).click();
  await badge(3, "本机检查通过");
  // Reopening settings only reads the local enrollment. If it had probed the
  // CLI, the fixture would return scopeInsufficient instead of changed.
  await writeFile(mode, "scope\n");
  await writeFile(token + ".new", "synthetic-token-replaced\n");
  await rename(token + ".new", token);
  await by("settings-back").click();
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  await tab("插件").click();
  await card("google-workspace").click();
  await badge(2, "本机授权已变化");
  await badge(3, "未连接");
  await writeFile(mode, "ready\n");
  await check();
  await badge(2, "已授权");
  await badge(3, "本机检查通过");
  assert.equal(
    await page.getByText(/synthetic-identity-must-not-leak/).count(),
    0,
  );
  assert.deepEqual(errors, []);

  await action("卸载插件").click();
  await action("确认卸载").click();
  await tab("MCP 服务").click();
  await by("mcp-server-clew_github").waitFor();
  assert.equal(await managed.count(), 0);
  assert.equal(await readFile(mode, "utf8"), "ready\n");
  assert.equal(await readFile(token, "utf8"), "synthetic-token-replaced\n");
  assert.equal(await readFile(client, "utf8"), "synthetic-client\n");
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify(
      {
        nativeElectron: true,
        actualRust: true,
        backgroundWindow,
        installedCliWasSynthetic: true,
        observedCliMissing: !hasRealCli,
        observedNeedsAuthorization: true,
        observedScopeInsufficient: true,
        scopeSelectionInvalidatesPriorCheck: true,
        observedLocalCheck: true,
        writeDefaultsOff: true,
        readRemainsReadyWhenWriteScopeMissing: true,
        writeScopesRecheckedAndServiceTogglesIndependent: true,
        disabledServiceCannotRequestWrites: true,
        managedMcpRoute: true,
        authFilesReplacedInvalidateReadinessWithoutProbe: true,
        uninstallPreservesLocalCli: true,
        commandCopyIntercepted: true,
        realGoogleAccountAccessed: false,
      },
      null,
      2,
    ) + "\n",
  );
  console.log(
    "PASS native Google Workspace authorization, defaults, separate missing write scope/read readiness; existing plugin regressions",
  );
} finally {
  await app?.close();
  await f.clean();
}
