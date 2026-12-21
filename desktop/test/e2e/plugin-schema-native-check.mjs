// Real Electron settings UI; diagnostic IPC replies are controlled fixtures.
// Does not establish real GitHub connectivity or invoke an external business tool.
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
assert(path.isAbsolute(out ?? ""));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const f = await newFixture();
await mkdir(out, { recursive: true });
let app;
try {
  const launcher = path.join(f.root, "hidden.cjs");
  await writeFile(
    launcher,
    [
      'const {app,shell}=require("electron");',
      `app.setAppPath(${JSON.stringify(desktop)});`,
      'app.on("will-finish-launching",()=>app.setActivationPolicy("accessory"));',
      'app.on("browser-window-created",(_,win)=>{win.show=()=>{};win.webContents.setBackgroundThrottling(false);});',
      'shell.openExternal=async()=>{throw Error("no external auth in fixture");};',
      `require(${JSON.stringify(path.join(desktop, "dist/main.cjs"))});`,
    ].join("\n"),
  );
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [launcher, "--user-data-dir=" + f.userData],
    cwd: desktop,
    env: f.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.waitForFunction(() => !!window.clew);
  const catalog = await page.evaluate(() => window.clew.pluginsSettings());
  const github = catalog.items.find((p) => p.id === "github");
  assert(github);
  Object.assign(github, {
    installed: true,
    enabled: true,
    hasCredential: true,
    status: "enabled",
    mcpStatus: "not_checked",
    skillStatus: "mounted",
  });
  await app.evaluate(({ ipcMain, BrowserWindow }, snapshot) => {
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 980);
    globalThis.schemaFixture = { snapshot, index: 0 };
    ipcMain.removeHandler("cba:pluginsSettings");
    ipcMain.handle(
      "cba:pluginsSettings",
      () => globalThis.schemaFixture.snapshot,
    );
    ipcMain.removeHandler("cba:pluginsCheck");
    ipcMain.handle("cba:pluginsCheck", () => {
      const state = globalThis.schemaFixture;
      const item = state.snapshot.items.find((p) => p.id === "github");
      const codes = [
        "McpPartialTools",
        "McpInvalidSchema",
        "McpNoMatchingTools",
        "McpUnavailable",
        "McpInsufficientScope",
        null,
      ];
      const code = codes[state.index++];
      Object.assign(item, {
        status:
          code === null || code === "McpPartialTools" ? "connected" : "error",
        mcpStatus:
          code === null || code === "McpPartialTools" ? "connected" : "error",
        diagnostic: code ?? undefined,
        toolDiagnostics:
          code === "McpPartialTools" || code === "McpInvalidSchema"
            ? [
                {
                  name: "list_issues",
                  diagnostic: {
                    code: "schema_external_reference",
                    path: "/properties/q/$ref",
                  },
                },
              ]
            : [],
      });
      return state.snapshot;
    });
  }, catalog);
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await page.locator("#cba-settings-tab-mcp").click();
  await page.getByTestId("plugin-catalog-github").click();
  const check = page.getByTestId("plugin-network-check");
  const expected = [
    /已连接.*部分/,
    /参数定义|参数格式/,
    /没有找到所选工具/,
    /网络.*代理/,
    /凭据|权限/,
    /已连接|连接成功|连接测试通过/,
  ];
  for (let i = 0; i < expected.length; i++) {
    await check.getByRole("button", { name: "测试连接", exact: true }).click();
    await page.waitForTimeout(100);
    assert.match(await check.innerText(), expected[i]);
    if (i === 0) {
      assert.match(
        await page.getByTestId("extension-settings").innerText(),
        /list_issues/,
      );
      assert.match(
        await page.getByTestId("extension-settings").innerText(),
        /schema_external_reference/,
      );
      await page.screenshot({
        path: path.join(out, "github-partial-schema-fixture.png"),
      });
    }
  }
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "native-schema-result.json"),
    JSON.stringify(
      {
        nativeElectron: true,
        entry: "settings/extensions/github/check",
        controlledIpcDiagnostics: true,
        realGitHub: false,
        externalBusinessCalls: 0,
        cases: 6,
        pageErrors: errors,
      },
      null,
      2,
    ) + "\n",
  );
  console.log(
    "PASS native GitHub detail: six diagnostic categories, exclusion name/path; controlled IPC only.",
  );
} finally {
  await app?.close();
  await f.clean();
}
