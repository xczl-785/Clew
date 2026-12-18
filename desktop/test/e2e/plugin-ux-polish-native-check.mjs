// Independent native acceptance. Actual Electron/Rust; synthetic account-free
// HOME, no browser, clipboard, keychain, external network or real providers.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { once } from "node:events";
import { access, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
const expected = process.env.CLEW_QA_EXPECTED_BINARY_SHA;
assert.equal(process.platform, "darwin");
assert.equal(process.env.CLEW_QA_BACKGROUND_WINDOW, "1");
assert(
  path.isAbsolute(out ?? "") &&
    path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
);
assert.match(expected ?? "", /^[a-f0-9]{64}$/);
const sidecar = path.join(desktop, "resources", "bin", "clew");
const sha = async () =>
  createHash("sha256")
    .update(await readFile(sidecar))
    .digest("hex");
assert.equal(await sha(), expected, "unexpected Rust sidecar");
await mkdir(out, { recursive: true });

const f = await newFixture();
let app;
const rejectedConnections = [];
const proxySockets = new Set();
let manualHttpPosts = 0;
const proxy = createServer((req, res) => {
  if (req.method === "POST" && req.url === "/manual-mcp") manualHttpPosts++;
  res.writeHead(502).end();
});
proxy.on("connection", (socket) => {
  proxySockets.add(socket);
  socket.once("close", () => proxySockets.delete(socket));
});
proxy.on("connect", (req, socket) => {
  rejectedConnections.push(req.url);
  socket.end("HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n");
});
try {
  proxy.listen(0, "127.0.0.1");
  await once(proxy, "listening");
  const proxyUrl = "http://127.0.0.1:" + proxy.address().port;
  const config = path.join(f.home, ".clew", "config.json");
  const nativeConfig = JSON.parse(await readFile(config, "utf8"));
  nativeConfig.permissions.network = "deny";
  await writeFile(config, JSON.stringify(nativeConfig));
  const native = async () => JSON.parse(await readFile(config, "utf8"));
  const bin = path.join(f.home, "bin");
  const auth = path.join(f.home, "Library/Application Support/gwscli");
  const source = path.join(f.root, "fixture-cli.c");
  await mkdir(bin);
  await mkdir(auth, { recursive: true });
  await writeFile(path.join(auth, "token.json"), "isolated token fixture");
  await writeFile(
    path.join(auth, "client_credentials.json"),
    "isolated client fixture",
  );
  await writeFile(
    source,
    String.raw`
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
  const char *program = strrchr(argv[0], '/');
  if (program && !strcmp(program, "/gh")) {
    if (getenv("GH_TOKEN") || getenv("GITHUB_TOKEN") || !getenv("GH_PROMPT_DISABLED"))
      return 92;
    if (argc==6 && !strcmp(argv[1],"auth") && !strcmp(argv[2],"status") &&
        !strcmp(argv[3],"--hostname") && !strcmp(argv[4],"github.com") &&
        !strcmp(argv[5],"--active")) return 1;
    return 94;
  }
  if(!getenv("HOME") || !getenv("GWSCLI_TELEMETRY_ENABLED") ||
     strcmp(getenv("GWSCLI_TELEMETRY_ENABLED"),"0") ||
     getenv("GWSCLI_OAUTH_TOKEN")) return 92;
  if(argc==2 && !strcmp(argv[1],"version")) { puts("gwscli 1.0 synthetic"); return 0; }
  if(argc==3 && !strcmp(argv[1],"auth") && !strcmp(argv[2],"status")) {
    puts("Granted the following scopes:");
    puts("  - https://www.googleapis.com/auth/drive.readonly");
    puts("  - https://www.googleapis.com/auth/gmail.readonly");
    return 0;
  }
  return 94;
}
`,
  );
  for (const name of ["gwscli", "gh"]) {
    execFileSync("/usr/bin/cc", [source, "-o", path.join(bin, name)], {
      env: f.env,
      stdio: "inherit",
    });
  }

  const plugin = path.join(f.root, "demo-plugin");
  const skill = path.join(plugin, "skills", "project-reader");
  await mkdir(skill, { recursive: true });
  await writeFile(
    path.join(plugin, "plugin.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
      name: "project-reader",
      version: "1.0.0",
      description: "Synthetic documentation tool for this acceptance only.",
    }),
  );
  await writeFile(
    path.join(plugin, "mcp.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json",
      mcpServers: {
        project_reader: {
          type: "streamable-http",
          url: "https://example.invalid/mcp",
        },
      },
    }),
  );
  await writeFile(
    path.join(skill, "SKILL.md"),
    "---\nname: project-reader\ndescription: Read explicitly selected project documents.\n---\n\nSynthetic proof.\n",
  );
  const importPath = path.join(f.root, "plugin-import.json");
  const exportPath = path.join(f.root, "plugin-export.json");
  const launcher = path.join(f.root, "hidden-electron.cjs");
  await writeFile(
    launcher,
    [
      'const {app, shell} = require("electron");',
      "app.setAppPath(" + JSON.stringify(desktop) + ");",
      'app.on("will-finish-launching", () => app.setActivationPolicy("accessory"));',
      'app.on("browser-window-created", (_, win) => {',
      "  win.show = () => {};",
      "  win.webContents.setBackgroundThrottling(false);",
      "});",
      "global.__polishBrowserAttempts = 0;",
      'shell.openExternal = async () => { global.__polishBrowserAttempts++; throw new Error("QA forbids external browser"); };',
      "require(" +
        JSON.stringify(path.join(desktop, "dist", "main.cjs")) +
        ");",
    ].join("\n"),
  );
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      launcher,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: {
      ...f.env,
      HTTPS_PROXY: proxyUrl,
      https_proxy: proxyUrl,
      HTTP_PROXY: proxyUrl,
      http_proxy: proxyUrl,
      NO_PROXY: "",
      no_proxy: "",
      PATH: [bin, "/usr/bin", "/bin", "/usr/sbin", "/sbin"].join(
        path.delimiter,
      ),
    },
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(14000);
  const pageErrors = [];
  page.on("pageerror", (e) => pageErrors.push(e.message));
  await app.evaluate(
    ({ BrowserWindow, dialog }, paths) => {
      dialog.showOpenDialog = async (_owner, options) => {
        if (
          options.filters?.some((filter) => filter.extensions.includes("json"))
        )
          return { canceled: false, filePaths: [paths.importPath] };
        return { canceled: false, filePaths: [paths.plugin] };
      };
      dialog.showSaveDialog = async () => ({
        canceled: false,
        filePath: paths.exportPath,
      });
      BrowserWindow.getAllWindows()[0].setContentSize(1220, 990);
    },
    { importPath, exportPath, plugin },
  );
  await observeConfirmations(app, {
    accept: ({ message }) =>
      message === "安装此外部插件？" || message === "导入并应用这些插件配置？",
  });
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (value) => {
          window.__polishClipboard = value;
        },
      },
    });
  });
  const by = (id) => page.getByTestId(id);
  const area = by("extension-settings");
  const details = by("plugin-details");
  const guide = by("plugin-guided-setup");
  const button = (name, within = area) =>
    within.getByRole("button", {
      name,
      exact: typeof name === "string",
    });
  const workflow = async (name) => {
    await by("plugin-manage-menu").click();
    await by("plugin-workflow-" + name).click();
  };
  const configure = async (id) => {
    await by("plugin-more-" + id).click();
    await by("plugin-configure-" + id).click();
  };
  const main = (name, within = area) =>
    button(name, within).and(within.locator(".cba-settings-primary"));
  const secondary = (name, within = area) =>
    button(name, within).and(within.locator(".cba-settings-secondary"));
  const row = (name) =>
    area.locator(".clew-plugin-row").filter({
      has: page.getByText(name, { exact: true }),
    });
  const visible = (scope, text) =>
    scope
      .getByText(text, { exact: typeof text === "string" })
      .first()
      .waitFor();
  const back = () =>
    button(/^(返回插件|返回扩展与插件)$/)
      .first()
      .click();
  const noAuthEscape = async () => {
    assert.equal(await app.evaluate(() => global.__polishBrowserAttempts), 0);
    assert.equal(await area.locator('input[type="password"]').count(), 0);
  };
  const screenshot = async (filename, zoom = 1) => {
    await page.mouse.move(10, 10);
    const ui = await app.evaluate(({ BrowserWindow }, factor) => {
      const win = BrowserWindow.getAllWindows()[0];
      win.webContents.setZoomFactor(factor);
      return { focused: win.isFocused(), visible: win.isVisible() };
    }, zoom);
    assert.deepEqual(ui, { focused: false, visible: false });
    await by("settings-scroll").evaluate((node) => {
      node.scrollTop = 0;
    });
    await page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(resolve)),
        ),
    );
    await page.screenshot({
      path: path.join(out, filename),
      animations: "disabled",
    });
    if (zoom !== 1)
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].webContents.setZoomFactor(1),
      );
  };
  const principal = async (action, within = area) => {
    await page.mouse.move(10, 10);
    const expected = main(action, within);
    await expected.waitFor();
    const color = await expected.evaluate(
      (node) => getComputedStyle(node).backgroundColor,
    );
    assert.notEqual(
      color,
      "rgba(0, 0, 0, 0)",
      "main action must have a visible static fill",
    );
    assert.notEqual(color, "transparent");
    return expected;
  };

  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-display").click();
  await by("settings-page")
    .getByRole("button", { name: "浅色", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  for (const id of ["context7", "github", "notion", "google-workspace"])
    await by("plugin-catalog-" + id).waitFor();

  // First visit is not a failed search; catalog opens details, not installation.
  await button("已安装").click();
  const empty = by("plugin-empty-installed");
  await visible(empty, "尚未安装插件。");
  await button("查看内置目录", empty).click();
  const query = area.getByRole("textbox", { name: "搜索插件" });
  await query.fill("synthetic-no-match");
  await visible(by("plugin-empty-search"), "没有匹配的插件。");
  assert.equal(await by("plugin-catalog-notion").count(), 0);
  await query.clear();
  await by("plugin-catalog-notion")
    .getByText("Notion", { exact: true })
    .waitFor();
  assert.match(
    (await by("plugin-catalog-notion").getAttribute("aria-label")) ?? "",
    /查看插件/,
  );
  await screenshot("clew-polish-06-plugin-catalog.png");

  for (const id of ["notion", "context7", "github", "google-workspace"]) {
    await by("plugin-catalog-" + id).click();
    const builtinInstall = button(/^(安装插件|安装并启用)$/, details);
    await builtinInstall.waitFor();
    assert.equal((await native()).plugins?.installed?.[id], undefined);
    await builtinInstall.click();
    await button("停用插件", details).waitFor();
    if (id === "notion") {
      const login = button("登录并授权", details);
      assert(await login.isEnabled());
      await login.click();
      const oauth = by("plugin-oauth-section");
      await visible(
        oauth,
        /未能通过代理|无法解析服务域名|未能完成授权|未连接服务/,
      );
      assert.equal(
        await oauth.getByText(/项目禁止联网|permissions\.network/).count(),
        0,
      );
      await noAuthEscape();
      await screenshot("clew-polish-02-notion-offline.png");
    }
    if (id === "context7") {
      const check = button("测试连接", details);
      assert(await check.isEnabled());
      await check.click();
      const feedback = by("plugin-network-check");
      await visible(
        feedback,
        /未能通过代理|无法解析服务域名|连接测试未通过|未连接服务/,
      );
      assert.equal(
        await feedback.getByText(/项目禁止联网|permissions\.network/).count(),
        0,
      );
      await noAuthEscape();
    }
    if (id === "github") {
      await principal(/添加.*PAT|配置.*PAT|添加凭证/, by("plugin-key-section"));
      assert.equal(
        await by("github-remote-status").innerText(),
        "尚未添加 PAT",
      );
      assert.equal(
        await by("github-pat-create").getAttribute("title"),
        "https://github.com/settings/personal-access-tokens/new",
      );
      assert(await by("github-readonly").isChecked());
      assert(await button("测试连接", details).isDisabled());
      assert.equal(
        await details
          .locator(".clew-plugin-heading")
          .getByText("待配置", { exact: true })
          .count(),
        0,
      );
      const technical = by("plugin-technical-details");
      assert.equal(await technical.getAttribute("open"), null);
      await technical.locator("summary").click();
      await visible(technical, "clew_github");
      await visible(technical, "$github-workflow");
      await technical.locator("summary").click();
      const gh = by("plugin-gh-section");
      await visible(gh, "备选方式：本机 gh 命令行");
      const ghDetect = button("检查 gh 状态", gh);
      assert(await ghDetect.isEnabled());
      await ghDetect.click();
      await visible(gh, "gh 尚未登录");
      await screenshot("clew-polish-07-github-pat.png");
    }
    if (id === "google-workspace") {
      await button("重新检测", details).first().click();
      await visible(guide, "本机检查通过");
      await by("guided-option-drive_write").getByRole("switch").click();
      const writeScope = by("guided-write-scope");
      await writeScope.waitFor();
      await visible(details, /读取可用/);
      await visible(details, /写入待授权/);
      assert.equal(
        await details
          .locator(".clew-plugin-heading")
          .getByText("已就绪", { exact: true })
          .count(),
        0,
      );
      const companion = details
        .locator(".cba-settings-row")
        .filter({ hasText: "Google Workspace 使用指南" });
      await visible(companion, /只读/);
      const option = by("guided-option-drive_write");
      await visible(option, /写入权限不足|写入待授权/);
      await button(/复制.*授权命令/, option).click();
      assert.match(
        await page.evaluate(() => window.__polishClipboard),
        /gwscli auth login.*drive/,
      );
      await button(/重新检测/, option).click();
      await visible(option, /写入权限不足|写入待授权/);
      const google = (await native()).mcp.servers.clew_google_workspace;
      assert(google.enabled_tools.includes("read_file_content"));
      assert(!google.enabled_tools.includes("create_file"));
      await screenshot("clew-polish-04-google-read-ready.png", 0.8);
      const driveWrite = option.getByRole("switch");
      await driveWrite.click();
      await option.getByRole("switch", { checked: false }).waitFor();
      const gmail = by("guided-option-gmail").getByRole("switch");
      await gmail.click();
      await by("guided-option-gmail")
        .getByRole("switch", { checked: false })
        .waitFor();
    }
    await back();
    assert.equal(
      await area
        .locator(".clew-plugin-catalog-card")
        .and(by("plugin-catalog-" + id))
        .count(),
      0,
    );
    assert.equal(await by("plugin-catalog-" + id).count(), 1);
    const installed = row(
      {
        notion: "Notion",
        context7: "Context7",
        github: "GitHub",
        "google-workspace": "Google Workspace",
      }[id],
    );
    await installed.waitFor();
    assert((await installed.locator(".clew-plugin-status-dot").count()) <= 1);
    assert.equal(await installed.getByRole("switch").count(), 0);
  }

  await workflow("install");
  await button("本地目录").click();
  await button("选择目录并预览").click();
  await by("external-install-preview").waitFor();
  const install = await principal("确认并安装");
  const installBack = button(/返回插件|返回扩展与插件/).first();
  await installBack.waitFor();
  assert(
    !((await installBack.getAttribute("class")) ?? "").includes(
      "cba-settings-primary",
    ),
  );
  assert.equal(
    (await native()).plugins?.external?.["project-reader"],
    undefined,
  );
  await screenshot("clew-polish-03-install-primary.png");
  await install.click();
  await by("external-plugin-detail").waitFor();
  await visible(area, "插件已安装。");
  const probe = button(/检查可用工具|重新检测/).first();
  assert(await probe.isEnabled());
  await probe.click();
  await visible(
    area,
    /无法解析服务域名|DNS 未返回可校验|未返回工具|未能通过代理/,
  );
  assert.equal(
    await area.getByText(/项目禁止联网|permissions\.network/).count(),
    0,
  );
  assert.equal(await button("保存所选工具").count(), 0);
  await noAuthEscape();
  await back();

  await workflow("export");
  await by("external-export-state").waitFor();
  const save = await principal("保存 JSON 文件");
  await screenshot("clew-polish-03b-export-primary.png");
  await save.click();
  await visible(area, "插件配置已保存为 JSON 文件。");
  const saved = await readFile(exportPath, "utf8");
  assert(!saved.includes(f.root));
  assert.doesNotMatch(saved, /bearer_ref|refresh_token|isolated token fixture/);
  const target = JSON.parse(saved);
  const pluginEntry = (id) => target.plugins.find((item) => item.id === id);
  Object.assign(pluginEntry("github").options, {
    readonly: false,
    toolsets: ["repos"],
  });
  Object.assign(pluginEntry("notion").options, { readonly: false });
  Object.assign(pluginEntry("google-workspace").options, {
    drive: true,
    gmail: true,
    drive_write: true,
    gmail_write: true,
  });
  pluginEntry("project-reader").tools = [
    { serverId: "project_reader", enabledTools: ["search_docs"] },
  ];
  target.plugins.push({
    kind: "external",
    id: "portable-notes",
    enabled: true,
    source: { kind: "local", digest: "a".repeat(64) },
    tools: [],
  });
  await writeFile(importPath, JSON.stringify(target));
  await back();

  const before = await readFile(config, "utf8");
  await workflow("import");
  await button("选择 JSON 文件").click();
  const diff = by("external-import-preview");
  await diff.waitFor();
  const panel = (id) =>
    diff.locator(".cba-settings-row").filter({
      has: page.getByText(id, { exact: true }),
    });
  const beforeAfter = async (id, heading, oldValue, newValue) => {
    const changed = panel(id)
      .locator("dl > div")
      .filter({
        has: page.locator("dt").filter({ hasText: heading }),
      });
    assert.equal(await changed.count(), 1, id + " " + heading);
    const values = (await changed.locator("dd").innerText())
      .replace(/\s+/g, " ")
      .trim();
    assert.equal(values, "当前设置 " + oldValue + " → 导入后 " + newValue);
  };
  await beforeAfter("github", /只读/, "开启", "关闭");
  await beforeAfter(
    "github",
    /工具集/,
    "repos, issues, pull_requests",
    "repos",
  );
  await beforeAfter("notion", /只读/, "开启", "关闭");
  await beforeAfter("google-workspace", /Gmail(?!.*写入)/, "关闭", "开启");
  await beforeAfter("google-workspace", /Drive 写入/, "关闭", "开启");
  await beforeAfter("google-workspace", /Gmail 写入/, "关闭", "开启");
  await beforeAfter(
    "project-reader",
    /文件中的工具白名单/,
    "无",
    "search_docs",
  );
  await visible(panel("google-workspace"), /本机.*授权|待检测/);
  await visible(panel("portable-notes"), /恢复锁定的插件包/);
  await visible(panel("project-reader"), /本机发现并确认/);
  const apply = await principal("确认并应用", diff);
  await secondary("选择其他 JSON 文件", diff).waitFor();
  assert.equal(
    await readFile(config, "utf8"),
    before,
    "preview must not change intent",
  );
  await screenshot("clew-polish-01-import-permissions.png", 0.78);
  await apply.click();
  await visible(area, "已导入插件配置。");
  await back();
  const applied = await native();
  assert.equal(applied.plugins.installed.github.options.readonly, false);
  assert.deepEqual(applied.plugins.installed.github.options.toolsets, [
    "repos",
  ]);
  assert.equal(applied.plugins.installed.notion.options.readonly, false);
  assert.equal(
    applied.plugins.installed["google-workspace"].options.gmail_write,
    true,
  );
  assert(
    !applied.mcp.servers.clew_google_workspace?.enabled_tools?.includes(
      "send_message",
    ),
  );
  assert.notEqual(applied.mcp.servers.project_reader?.enabled, true);
  assert.equal(applied.plugins.external["portable-notes"].materialized, false);

  await configure("portable-notes");
  const restored = by("external-plugin-detail");
  await restored.waitFor();
  await visible(restored, "本机待恢复");
  await visible(
    area,
    "本机还没有这个版本的插件。恢复后可查看它的工具和技能。",
  );
  await principal("恢复插件包");
  assert.equal(
    await area.getByText("未声明 MCP 服务或技能。", { exact: true }).count(),
    0,
  );
  assert.equal(
    await access(
      path.join(f.home, ".clew", "plugins", "external", "portable-notes"),
    ).then(
      () => true,
      () => false,
    ),
    false,
  );
  await screenshot("clew-polish-05-external-unrestored.png");
  await noAuthEscape();

  // The same first-run Settings surface can save and check a manual HTTP MCP
  // with no project, but cannot start a saved local command.
  await back();
  await area.getByRole("tab", { name: "MCP 服务", exact: true }).click();
  await by("mcp-add").click();
  await by("mcp-server-name").fill("manual-http");
  await by("mcp-type-http").click();
  await by("mcp-http-url").fill(proxyUrl + "/manual-mcp");
  await by("mcp-save").click();
  await by("mcp-server-manual-http").getByTestId("mcp-details").click();
  assert(await by("mcp-check").isEnabled());
  await by("mcp-check").click();
  await by("mcp-check-result").getByText("上次检查未通过。").waitFor();
  assert(
    manualHttpPosts > 0,
    "the projectless HTTP check reached its saved endpoint",
  );
  await by("mcp-back").click();
  await by("mcp-add").click();
  await by("mcp-server-name").fill("manual-stdio");
  await by("mcp-stdio-command").fill("/usr/bin/false");
  await by("mcp-save").click();
  await by("mcp-server-manual-stdio").getByTestId("mcp-details").click();
  assert(await by("mcp-check").isDisabled());
  await visible(area, /STDIO MCP 服务需要已登记的项目作为工作目录/);

  assert(
    rejectedConnections.length > 0,
    "the native request reached the loopback guard",
  );
  assert.equal(await sha(), expected);
  assert.deepEqual(pageErrors, []);
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify(
      {
        rustSidecarSha256: expected,
        realElectron: true,
        actualRust: true,
        hiddenAndUnfocused: true,
        noExternalBrowserOrProvider: true,
        syntheticGoogleReadScopeWithoutWrite: true,
        noRealCredentialOrKeychain: true,
        firstUseAndNoResultDistinct: true,
        localPreviewInstallAndExportActionHierarchy: true,
        globalOperationsWithoutProjectEvenWithWorkspaceNetworkDenied: true,
        rejectedProxyConnections: rejectedConnections.length,
        manualHttpPosts,
        localStdioNeedsRegisteredProject: true,
        missingGithubPat: true,
        importPreviewBeforeUpdateAndNoGrants: true,
        externalLocalPackageUnavailable: true,
      },
      null,
      2,
    ) + "\n",
  );
  console.log(
    "PASS native plugin UX polish: projectless plugin operations, state diff, visual actions, Google partial scope, restoration and catalog",
  );
} catch (error) {
  if (app) {
    const failureWindow = app.windows()[0];
    await failureWindow
      ?.screenshot({ path: path.join(out, "qa-failed.png"), timeout: 2500 })
      .catch(() => {});
  }
  throw error;
} finally {
  try {
    if (app) await app.close();
  } finally {
    if (proxy.listening) {
      for (const socket of proxySockets) socket.destroy();
      await new Promise((resolve) => proxy.close(resolve));
    }
    await f.clean();
  }
}
