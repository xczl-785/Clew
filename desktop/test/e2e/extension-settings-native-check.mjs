// Actual Clew Electron + Rust screenshots and lifecycle, using a synthetic home.
// Build the private desktop and stage the candidate sidecar in resources/bin/clew first.
// CLEW_QA_TMPDIR=<isolated absolute folder> node test/e2e/extension-settings-native-check.mjs <output>
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { access, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
assert(
  path.isAbsolute(out ?? "") &&
    path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
);
await mkdir(out, { recursive: true });
const fixture = await newFixture();
const live = process.env.CLEW_QA_CONTEXT7_LIVE === "1";
const configFile = path.join(fixture.home, ".clew", "config.json");
let app;
try {
  if (live) {
    const config = JSON.parse(await readFile(configFile, "utf8"));
    config.permissions.network = "allow";
    await writeFile(configFile, JSON.stringify(config));
  }
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + fixture.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: fixture.env,
  });
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 900);
  }, fixture.repo);
  const page = await app.firstWindow();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(10000);
  const by = (testId) => page.getByTestId(testId);
  const t = (name) =>
    by("extension-settings").getByRole("tab", { name, exact: true });
  const settings = by("settings-page");
  await by("project-open").click();
  await page
    .getByText(path.basename(fixture.repo), { exact: true })
    .first()
    .waitFor();
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await settings.locator("#cba-settings-tab-display").click();
  await settings.getByRole("button", { name: "浅色", exact: true }).click();
  await settings.locator("#cba-settings-tab-mcp").click();
  await t("插件").waitFor();
  const catalog = by("plugin-catalog-context7");
  await catalog.click();
  const detail = by("plugin-details");
  await detail.getByRole("button", { name: "安装并启用", exact: true }).click();
  await detail.getByRole("button", { name: "停用插件", exact: true }).waitFor();
  assert(await detail.getByText("已加载", { exact: true }).count());
  assert.equal(
    await detail.getByText("已连接", { exact: true }).count(),
    0,
    "must not claim to have already tested network",
  );
  if (live) {
    await detail.getByRole("button", { name: "测试连接", exact: true }).click();
    await by("extension-settings")
      .getByText("连接测试通过。", { exact: true })
      .waitFor({ timeout: 35000 });
    assert((await detail.getByText("已连接", { exact: true }).count()) >= 1);
  }
  await detail
    .getByRole("button", { name: "返回扩展与插件", exact: true })
    .click();
  await catalog.waitFor();
  assert.equal(
    await catalog.evaluate((element) => document.activeElement === element),
    true,
    "back returns focus to list item",
  );
  const geometry = await settings
    .locator(".cba-settings-content")
    .evaluate((node) => ({
      width: node.getBoundingClientRect().width,
      colorScheme: getComputedStyle(document.documentElement).colorScheme,
      horizontalOverflow: node.scrollWidth > node.clientWidth,
    }));
  assert.equal(geometry.width, 768);
  assert.equal(geometry.horizontalOverflow, false);
  await page.screenshot({
    path: path.join(out, "clew-extensions-list.png"),
    animations: "disabled",
  });
  await by("extension-settings")
    .getByRole("button", { name: "配置", exact: true })
    .click();
  await page.screenshot({
    path: path.join(out, "clew-context7-detail.png"),
    animations: "disabled",
  });
  await detail
    .getByRole("button", { name: "添加 API Key", exact: true })
    .click();
  await detail.locator("[data-protected-key-field]").waitFor();
  const until = Date.now() + 5000;
  let secureFrame = false;
  while (!secureFrame && Date.now() < until) {
    secureFrame = await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].contentView.children.some((view) =>
        view.webContents?.getURL().endsWith("credential.html#inline"),
      ),
    );
    if (!secureFrame) await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert(
    secureFrame,
    "plugin credential field did not mount in a separate native WebContents",
  );
  assert.equal(await page.locator('input[type="password"]').count(), 0);
  await detail.getByRole("button", { name: "取消", exact: true }).click();
  if (!live) {
    await detail.getByRole("button", { name: "测试连接", exact: true }).click();
    await by("extension-settings")
      .getByText(/当前项目禁止联网。未发送测试请求/)
      .waitFor();
    assert.equal(await detail.getByText("已加载", { exact: true }).count(), 1);
  }
  await detail.getByRole("button", { name: "停用插件", exact: true }).click();
  await detail.getByRole("button", { name: "启用插件", exact: true }).waitFor();
  await detail.getByRole("button", { name: "启用插件", exact: true }).click();
  await detail.getByRole("button", { name: "停用插件", exact: true }).waitFor();
  const config = JSON.parse(await readFile(configFile, "utf8"));
  const mcpId = "clew_context7";
  const owned = config.mcp.servers[mcpId];
  assert.equal(owned.owner, "plugin:context7");
  assert(Array.isArray(owned.enabled_tools) && owned.enabled_tools.length > 0);
  assert(!owned.enabled_tools.includes("*"));
  await detail
    .getByRole("button", { name: "返回扩展与插件", exact: true })
    .click();
  await t("技能").click();
  await by("extension-settings")
    .getByRole("button", { name: "管理插件", exact: true })
    .waitFor();
  await by("extension-settings")
    .getByRole("button", { name: "管理插件", exact: true })
    .click();
  await detail
    .getByRole("heading", { name: "Context7", exact: true })
    .waitFor();
  await detail
    .getByRole("button", { name: "返回扩展与插件", exact: true })
    .click();
  await t("MCP 服务").click();
  const row = by("mcp-server-" + mcpId);
  await row.waitFor();
  assert.equal(await row.getByRole("switch").count(), 0);
  await row.getByRole("button", { name: "管理插件", exact: true }).click();
  await detail
    .getByRole("heading", { name: "Context7", exact: true })
    .waitFor();
  await settings.locator("#cba-settings-tab-display").click();
  await settings.getByRole("button", { name: "深色", exact: true }).click();
  await settings.locator("#cba-settings-tab-mcp").click();
  await catalog.click();
  await detail
    .getByRole("heading", { name: "Context7", exact: true })
    .waitFor();
  await page.screenshot({
    path: path.join(out, "clew-context7-detail-dark.png"),
    animations: "disabled",
  });
  await detail.getByRole("button", { name: "卸载插件", exact: true }).click();
  await detail.getByRole("button", { name: "确认卸载", exact: true }).click();
  await catalog.waitFor();
  const doc = JSON.parse(await readFile(configFile, "utf8"));
  assert.equal(doc.mcp?.servers?.[mcpId], undefined);
  await assert.rejects(
    access(path.join(fixture.home, ".clew", "plugins", "context7")),
  );
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify(
      {
        nativeElectron: true,
        rustSidecar: true,
        fixtureHomeRemoved: true,
        lightAndDark: true,
        lifecycle: true,
        ownerNavigation: true,
        geometry,
        liveAnonymousContext7: live,
      },
      null,
      2,
    ),
  );
  console.log(
    "PASS native Clew extension settings lifecycle, ownership links, 768px layout, themes and screenshots",
  );
} finally {
  await app?.close();
  await fixture.clean();
}
