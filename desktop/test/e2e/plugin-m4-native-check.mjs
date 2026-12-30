// Real Electron and Rust; native file picker results point only at a synthetic folder.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { access, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";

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
  const plugin = path.join(f.root, "workspace-notes-plugin");
  const skill = path.join(plugin, "skills", "workspace-notes");
  const exported = path.join(f.root, "clew-plugin-state.json");
  const target = path.join(
    f.home,
    ".clew",
    "plugins",
    "external",
    "workspace-notes",
  );
  await mkdir(skill, { recursive: true });
  await writeFile(
    path.join(plugin, "plugin.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
      name: "workspace-notes",
      version: "1.0.0",
      description: "A portable example for reading project documentation.",
    }),
  );
  await writeFile(
    path.join(plugin, "mcp.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json",
      mcpServers: {
        workspace_notes: {
          type: "streamable-http",
          url: "https://example.invalid/mcp",
        },
      },
    }),
  );
  await writeFile(
    path.join(skill, "SKILL.md"),
    "---\nname: workspace-notes\ndescription: Read and summarize local project documentation.\n---\n\nAnswer only from documentation explicitly supplied by the user.\n",
  );

  const configPath = path.join(f.home, ".clew", "config.json");
  const fixtureConfig = JSON.parse(await readFile(configPath, "utf8"));
  fixtureConfig.permissions.network = "deny";
  await writeFile(configPath, JSON.stringify(fixtureConfig));

  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: f.env,
  });
  const page = await app.firstWindow();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(14000);
  const by = (name) => page.getByTestId(name);
  const area = by("extension-settings");
  const workflow = async (name) => {
    await by("plugin-manage-menu").click();
    await by("plugin-workflow-" + name).click();
  };
  const workspaceAction = async (label) => {
    await by("plugin-more-workspace-notes").click();
    await page.getByRole("menuitem", { name: label, exact: true }).click();
  };
  const button = (name) => area.getByRole("button", { name, exact: true });
  const take = async (name) => {
    await by("settings-scroll").evaluate((node) => {
      node.scrollTop = 0;
    });
    await page.screenshot({
      path: path.join(out, name),
      animations: "disabled",
    });
  };
  await app.evaluate(
    ({ BrowserWindow, dialog }, paths) => {
      // Exact responses to isolated native chooser operations. No host files or credentials.
      let openProject = true;
      dialog.showOpenDialog = async (_owner, options) => {
        if (options.filters?.some((f) => f.extensions.includes("json"))) {
          return { canceled: false, filePaths: [paths.exported] };
        }
        if (openProject) {
          openProject = false;
          return { canceled: false, filePaths: [paths.repo] };
        }
        return { canceled: false, filePaths: [paths.plugin] };
      };
      dialog.showSaveDialog = async () => ({
        canceled: false,
        filePath: paths.exported,
      });
      BrowserWindow.getAllWindows()[0].setContentSize(1220, 990);
    },
    { repo: f.repo, plugin, exported },
  );
  let installConfirmations = 0;
  const confirmations = await observeConfirmations(app, {
    accept: ({ message }) => {
      if (message === "安装此外部插件？") return ++installConfirmations > 1;
      return message === "导入并应用这些插件配置？";
    },
  });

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
  for (const id of ["context7", "github", "notion", "google-workspace"])
    await by("plugin-catalog-" + id).waitFor();

  await workflow("install");
  await button("本地目录").click();
  await button("选择目录并预览").click();
  await by("external-install-preview").waitFor();
  const lock = by("external-source-lock");
  await lock.getByRole("button").click();
  assert.match(
    await lock.locator(".clew-plugin-full-origin").innerText(),
    /^[a-f0-9]{64}$/,
  );
  await lock.getByRole("button").click();
  const provenance = by("external-local-source");
  await provenance.getByRole("button").click();
  assert.equal(
    await provenance.locator(".clew-plugin-full-origin").innerText(),
    plugin,
  );
  await provenance.getByRole("button").click();
  await area
    .getByText("https://example.invalid/mcp", { exact: true })
    .waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    false,
    "preview must not install",
  );
  await take("clew-m4-install-preview.png");
  await button("确认并安装").click();
  await page.waitForFunction(
    () =>
      !document.querySelector(
        '[data-testid="extension-settings"] button:disabled',
      ),
  );
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    false,
    "native cancellation must not install",
  );
  await button("确认并安装").click();
  await by("external-plugin-detail").waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    true,
    "approved package should be materialized",
  );
  await area
    .getByText("默认使用可用工具", {
      exact: true,
    })
    .waitFor();
  await take("clew-m4-external-detail.png");
  await button("检查可用工具").click();
  const probeFeedback = by("external-tools-workspace_notes").getByRole(
    "status",
  );
  await probeFeedback.waitFor();
  assert.match(
    await probeFeedback.innerText(),
    /无法解析服务域名|DNS 未返回可校验|未返回工具|未能通过代理|无法连接服务|无法连接这个服务|没有找到工具|连接或请求超时/,
  );
  assert.equal(await button("保存所选工具").count(), 0);
  assert.equal(await button("保存工具").count(), 0);
  await button("配置服务认证").click();
  await button("输入 Bearer 令牌").click();
  const field = area.locator('[data-protected-key-field="true"]');
  await field.scrollIntoViewIfNeeded();
  await field.and(area.locator('[data-state="ready"]')).waitFor();
  assert.equal(await area.locator('input[type="password"]').count(), 0);
  const bearerLabel = await app.evaluate(async ({ webContents }) => {
    const isolated = webContents
      .getAllWebContents()
      .find((part) => part.getURL().endsWith("credential.html#inline-bearer"));
    return isolated?.executeJavaScript(
      'document.querySelector("#api-key")?.getAttribute("aria-label")',
    );
  });
  assert.equal(bearerLabel, "Bearer token");
  await button("取消").click();
  assert.equal(await field.count(), 0);

  await button("返回插件").click();
  await area.getByRole("tab", { name: "技能", exact: true }).click();
  const skillRow = area
    .getByRole("listitem")
    .filter({ has: page.getByText("workspace-notes", { exact: true }) });
  await skillRow.getByText("外部插件", { exact: true }).waitFor();
  await skillRow.getByText("仅显式调用", { exact: true }).waitFor();
  await skillRow.getByRole("button", { name: "管理插件", exact: true }).click();
  await by("external-plugin-detail").waitFor();
  await button("返回插件").click();
  await area.getByRole("tab", { name: "插件", exact: true }).click();

  await workflow("export");
  await by("external-export-state").waitFor();
  await take("clew-m4-export-state.png");
  await button("保存 JSON 文件").click();
  await area
    .getByText("插件配置已保存为 JSON 文件。", { exact: true })
    .waitFor();
  const saved = await readFile(exported, "utf8");
  assert.ok(saved.includes("workspace-notes"));
  assert.doesNotMatch(
    saved,
    /NATIVE_SECRET|bearer_ref|refresh_token|api[_ -]key/i,
  );
  assert.ok(!saved.includes(f.root));
  await button("返回插件").click();

  await workspaceAction("停用");
  await area
    .getByText(/插件已停用/)
    .first()
    .waitFor();
  await workflow("import");
  await button("选择 JSON 文件").click();
  const diff = by("external-import-preview");
  await diff.getByText("更新", { exact: true }).waitFor();
  await take("clew-m4-import-preview.png");
  await button("确认并应用").click();
  await area.getByText("已导入插件配置。", { exact: true }).waitFor();
  await button("返回插件").click();
  await by("plugin-more-workspace-notes").click();
  assert.ok(
    await page.getByRole("menuitem", { name: "停用", exact: true }).isVisible(),
  );
  await page.keyboard.press("Escape");
  assert.ok(confirmations.records().length >= 3);
  await workspaceAction("设置");
  await button("卸载插件").click();
  await button("确认卸载").click();
  await area.getByText("插件已卸载。", { exact: true }).waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    false,
    "uninstall removes only the independent package folder",
  );
  // The same exported file simulates a second device with no plugin package.
  // Recreate nothing until explicit local rebind of the original digest.
  await workflow("import");
  await button("选择 JSON 文件").click();
  await by("external-import-preview")
    .getByText("新增", { exact: true })
    .waitFor();
  await button("确认并应用").click();
  await area.getByText("已导入插件配置。", { exact: true }).waitFor();
  await button("返回插件").click();
  await workspaceAction("设置");
  await button("恢复插件包").waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    false,
    "import cannot copy a local path",
  );
  await button("恢复插件包").click();
  await by("external-install-preview").waitFor();
  await button("确认并修复").click();
  await by("external-plugin-detail").waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    true,
    "the same digest restores the portable stub after explicit confirmation",
  );
  await button("卸载插件").click();
  await button("确认卸载").click();
  await area.getByText("插件已卸载。", { exact: true }).waitFor();
  assert.equal(
    await access(target).then(
      () => true,
      () => false,
    ),
    false,
  );
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify(
      {
        nativeElectron: true,
        actualRust: true,
        syntheticLocalPlugin: true,
        preapprovalAndCancellationNoInstall: true,
        checkedSourceAndToolDefault: true,
        explicitlyDeniedExternalProbe: true,
        openedIsolatedBearerFieldWithoutSaving: true,
        skillExplicitOnly: true,
        exportContainsNoFixturePathOrSecrets: true,
        importedExistingSettings: true,
        importedWithoutLocalPathAndExplicitlyRestored: true,
        usedExternalNetwork: false,
      },
      null,
      2,
    ) + "\n",
  );
  console.log(
    "PASS native M4: reviewed install, permissions, private credential view, Skill, export/import, explicit rebind and cleanup",
  );
} finally {
  if (app) await app.close();
  await f.clean();
}
