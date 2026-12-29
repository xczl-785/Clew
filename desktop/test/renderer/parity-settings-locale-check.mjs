// Component runtime coverage of authored settings copy. No real accounts or providers.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const baseline = process.env.CLEW_LOCALE_BASELINE === "1";
const bundle = await build({
  stdin: {
    contents: `
import React,{useState} from 'react'; import{createRoot}from'react-dom/client';
import{ModelManagement}from'./src/renderer/ModelManagement';import{McpSettingsPane}from'./src/renderer/McpSettingsPane';import{SettingsPane}from'./src/renderer/SettingsPane';
import{applyLanguage}from'./src/renderer/i18n';import{settingsCatalog}from'./src/renderer/settings-locales';window.settingsCatalog=settingsCatalog;import'./src/renderer/styles/index.css';
window.setTestLanguage=locale=>applyLanguage({preference:locale,locale,source:'settings',version:'fixture',writable:true});
window.setTestLanguage('en');
function App(){const [surface,setSurface]=useState('model');window.setTestSurface=setSurface;return <SettingsPane section={surface==='model'?'models':'mcp'} onSection={()=>{}} close={()=>{}} closeDisabled={false} switchDisabled={false} modelContent={<ModelManagement projectId='p' embedded close={()=>{}} accepted={()=>{}}/>} mcpContent={<McpSettingsPane projectId='p' sessionId='s' onWriting={()=>{}}/>} theme='system' onTheme={()=>{}} projects={[]} openingWorkspace={false} workspaceOpenProblem='' onOpenWorkspace={()=>{}} onRenameProject={()=>{}} permissionBusy={false} permissionError='' onPermission={()=>{}} retryPermission={()=>{}} preferences={{}} onPreferences={()=>{}} backgroundNotifications={{available:false,enabled:false,saving:false,problem:'',change:()=>{}}} archiveContent={null}/>;}
createRoot(document.getElementById('root')).render(<App/>);`,
    resolveDir: desktop,
    sourcefile: "locale-fixture.tsx",
    loader: "tsx",
  },
  bundle: true,
  format: "iife",
  write: false,
  outfile: path.join(desktop, "unused-fixture.js"),
  jsx: "automatic",
  plugins: baseline
    ? [
        rendererStyles(),
        {
          name: "baseline-owned-components",
          setup(b) {
            b.onLoad(
              {
                filter:
                  /\/(ModelManagement|McpSettingsPane|ChatgptAccountPanel|SkillsPanel|ProtectedKeyField)\.tsx$/,
              },
              (args) => ({
                contents: execFileSync(
                  "git",
                  [
                    "show",
                    "e4d14ab:Clew/" +
                      path.relative(path.dirname(desktop), args.path),
                  ],
                  { cwd: desktop, encoding: "utf8" },
                ),
                loader: "tsx",
              }),
            );
          },
        },
      ]
    : [rendererStyles()],
});
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CHROME_BIN,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1264, height: 860 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {});
  await page.setContent(
    '<!doctype html><html><head></head><body><div id="root"></div></body></html>',
  );
  await page.evaluate(() => {
    const state = { reads: 0, writes: [] };
    window.localeFixture = state;
    const setup = {
      version: "a".repeat(64),
      status: "configured",
      diagnostic: "configured",
      defaultProfile: null,
      profiles: [
        {
          id: "sdk-model",
          service: "sdk",
          model: "raw/model",
          displayName: "中文模型",
          credentialStatus: "not_required",
          contextWindowTokens: 65536,
          maxOutputTokens: 4096,
          imageInput: "enabled",
          contextMode: "manual",
          compactThresholdMode: "manual",
          protocol: "responses",
        },
      ],
      permission: "ask",
      providers: [],
      services: [
        {
          id: "sdk",
          backend: "openai_sdk",
          displayName: "中文服务",
          authKind: "none",
          visible: true,
          connected: true,
        },
        {
          id: "custom",
          backend: "custom",
          displayName: "Local fixture",
          baseUrl: "http://127.0.0.1:12345/v1",
          authKind: "none",
          connected: true,
          visible: true,
        },
      ],
    };
    window.clew = {
      modelSettings: async () => {
        state.reads++;
        return structuredClone(setup);
      },
      desktopSources: async () => ({ platform: "darwin", sources: [] }),
      mcpSettings: async () => ({
        version: "m",
        servers: [
          {
            id: "fixture",
            transport: "streamable_http",
            enabled: false,
            enabledTools: ["raw_tool"],
            allowResources: false,
            authorization: "signedOut",
          },
        ],
      }),
      mcpRuntimeStatus: async () => ({ state: "pending" }),
      mcpPublishedTools: async () => ({ tools: ["mcp__fixture__raw_tool"] }),
      protectedKeyMount: async () => ({ ready: true, hasValue: false }),
      protectedKeyPosition: async () => {},
      protectedKeyUnmount: async () => {},
      protectedKeyStatus: async () => ({ ready: true, hasValue: false }),
      protectedKeyTheme: async () => {},
      onProtectedKeyTab: () => () => {},
      probeModelDraft: async () => ({ status: "passed" }),
    };
  });
  for (const o of bundle.outputFiles.filter((o) => o.path.endsWith(".css")))
    await page.addStyleTag({ content: o.text });
  await page.addScriptTag({
    content: bundle.outputFiles.find((o) => o.path.endsWith(".js")).text,
  });
  await page.getByRole("searchbox", { name: "Search models" }).waitFor();
  const catalog = await page.evaluate(() => window.settingsCatalog);
  assert.ok(Object.keys(catalog).length > 250);
  for (const [key, values] of Object.entries(catalog)) {
    assert.ok(
      values[0].trim() && values[1].trim(),
      `Missing translation: ${key}`,
    );
    assert.ok(
      !/[\u3400-\u9fff]/.test(values[0]),
      `Chinese in authored English: ${key}`,
    );
  }
  await page.getByText("中文模型", { exact: true }).waitFor();
  assert.equal(
    await page
      .getByText("中文服务", { exact: true })
      .filter({ visible: true })
      .count(),
    1,
  );
  await page
    .getByRole("button", { name: /Use automatic budget.*中文模型/ })
    .waitFor();
  await page.getByRole("button", { name: /Edit model.*中文模型/ }).click();
  const profileDialog = page.getByRole("dialog", {
    name: "Edit model",
    exact: true,
  });
  const profileImage = profileDialog.getByRole("combobox", {
    name: "Image input",
    exact: true,
  });
  assert.equal(await profileImage.innerText(), "Enabled");
  await profileImage.click();
  await page.getByRole("option", { name: "Disabled", exact: true }).click();
  assert.equal(await profileImage.innerText(), "Disabled");
  await page.keyboard.press("Escape");
  await page
    .getByRole("group", { name: "Models and services" })
    .getByRole("button", { name: "Services", exact: true })
    .click();
  await page.getByRole("heading", { name: "ChatGPT account" }).waitFor();
  await page
    .getByRole("button", { name: "Add custom service", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Add custom service" });
  await dialog.waitFor();
  await dialog.getByLabel("Name", { exact: true }).fill("用户原始名称");
  await dialog.getByTestId("model-setup-model-id").fill("gemini 4 neon");
  const imageInput = dialog.getByRole("combobox", {
    name: "Image input",
    exact: true,
  });
  assert.equal(await imageInput.innerText(), "Auto");
  await imageInput.click();
  assert.deepEqual(await page.getByRole("option").allTextContents(), [
    "Auto",
    "Enabled",
    "Disabled",
  ]);
  await page.getByRole("option", { name: "Enabled", exact: true }).click();
  await dialog.getByTestId("model-setup-protocol").waitFor();
  assert.match(
    await dialog.getByTestId("model-setup-protocol").locator("..").innerText(),
    /Protocol/,
  );
  const snap = async (name) => {
    if (process.env.CLEW_RENDERER_OUTPUT) {
      await mkdir(process.env.CLEW_RENDERER_OUTPUT, { recursive: true });
      await page.screenshot({
        path: process.env.CLEW_RENDERER_OUTPUT + "/" + name + ".png",
      });
    }
  };
  await snap("settings-en-custom");
  await page.evaluate(() => window.setTestLanguage("zh-Hant"));
  const traditional = page.getByRole("dialog", { name: "新增自訂服務" });
  await traditional.waitFor();
  const hantImage = traditional.getByRole("combobox", {
    name: "圖片輸入",
    exact: true,
  });
  assert.equal(await hantImage.innerText(), "開啟");
  await hantImage.click();
  assert.deepEqual(await page.getByRole("option").allTextContents(), [
    "自動",
    "開啟",
    "關閉",
  ]);
  await page.keyboard.press("Escape");
  await page.getByRole("listbox").waitFor({ state: "detached" });
  await page.evaluate(() => window.setTestLanguage("zh-Hans"));
  const simplified = page.getByRole("dialog", { name: "添加自定义服务" });
  await simplified
    .getByRole("combobox", { name: "图片输入", exact: true })
    .click();
  assert.deepEqual(await page.getByRole("option").allTextContents(), [
    "自动",
    "开启",
    "关闭",
  ]);
  await page.keyboard.press("Escape");
  await page.getByRole("listbox").waitFor({ state: "detached" });
  await page.evaluate(() => window.setTestLanguage("zh-Hant"));
  assert.equal(
    await traditional.getByLabel("名稱", { exact: true }).inputValue(),
    "用户原始名称",
  );
  assert.equal(
    await page.evaluate(() => window.localeFixture.reads),
    1,
    "locale changes do not reload configuration or discard draft",
  );
  await snap("settings-hant-custom");
  await page.setViewportSize({ width: 680, height: 820 });
  await traditional.getByLabel("名稱", { exact: true }).waitFor();
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth > innerWidth,
    ),
    false,
  );
  await snap("settings-hant-custom-narrow");
  assert.deepEqual(errors, []);
  console.log(
    "Model image input: SDK edit, Auto default, three policies and EN/zh-Hans/zh-Hant copy passed.",
  );
  await page.setViewportSize({ width: 1264, height: 860 });
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    window.setTestLanguage("en");
    window.setTestSurface("mcp");
  });
  await page
    .getByRole("heading", { name: "MCP servers", exact: true })
    .waitFor();
  await page.getByText(/Current session runtime status/).click();
  await page.getByText("mcp__fixture__raw_tool", { exact: true }).waitFor();
  await page
    .getByText(
      "This conversation will try the saved configuration on its next turn.",
      { exact: true },
    )
    .waitFor();
  await page
    .getByTestId("mcp-server-fixture")
    .getByTestId("mcp-details")
    .click();
  await page.getByRole("heading", { name: "Check and tools" }).waitFor();
  await page.getByText("raw_tool", { exact: true }).waitFor();
  await snap("settings-en-mcp-details");
  const rawTool = page.getByTestId("mcp-tool-raw_tool");
  assert(await rawTool.isChecked());
  await rawTool.uncheck();
  assert.equal(await rawTool.isChecked(), false);
  assert(
    await rawTool.isDisabled(),
    "an unavailable saved tool may be deselected but not re-granted without discovery",
  );
  assert(await page.getByTestId("mcp-save-tools").isEnabled());
  await page.getByTestId("mcp-back").click();
  await page.getByTestId("mcp-add").click();
  await page.getByTestId("mcp-server-name").fill("still-the-same");
  await page.getByTestId("mcp-stdio-command").waitFor();
  const stdioRadio = page.getByTestId("mcp-type-stdio");
  const httpRadio = page.getByTestId("mcp-type-http");
  assert.equal(await stdioRadio.getAttribute("aria-checked"), "true");
  await stdioRadio.focus();
  await stdioRadio.press("ArrowRight");
  assert.equal(await httpRadio.getAttribute("aria-checked"), "true");
  const auth = page.getByTestId("mcp-http-auth");
  await auth.click();
  const oauthOption = page.getByRole("option", { name: "OAuth", exact: true });
  await oauthOption.waitFor();
  await page.keyboard.press("Escape");
  await oauthOption.waitFor({ state: "hidden" });
  assert(
    await page.getByTestId("mcp-editor").isVisible(),
    "Escape closes only the open authentication menu",
  );
  assert.equal(
    await page.getByTestId("mcp-server-name").inputValue(),
    "still-the-same",
  );
  await auth.click();
  await oauthOption.click();
  const advanced = page.getByRole("button", { name: "Advanced OAuth options" });
  assert.equal(await advanced.getAttribute("aria-expanded"), "false");
  await advanced.click();
  await page.getByTestId("mcp-oauth-issuer").fill("https://example.test");
  await page.getByTestId("mcp-oauth-client-id").fill("public-fixture-client");
  await advanced.click();
  await page.getByTestId("mcp-oauth-client-id").waitFor({ state: "hidden" });
  await advanced.click();
  assert.equal(
    await page.getByTestId("mcp-oauth-client-id").inputValue(),
    "public-fixture-client",
  );
  await stdioRadio.click();
  await page.getByTestId("mcp-stdio-command").waitFor();
  assert.equal(
    await page.getByTestId("mcp-server-name").inputValue(),
    "still-the-same",
  );
  await snap("settings-en-mcp-add");
  await page.evaluate(() => window.setTestLanguage("zh-Hant"));
  await page
    .getByRole("heading", { name: "新增 MCP 服務", exact: true })
    .waitFor();
  assert.equal(
    await page.getByTestId("mcp-server-name").inputValue(),
    "still-the-same",
  );
  await page.getByTestId("mcp-stdio-command").waitFor();
  await snap("settings-hant-mcp-add");
  await page.setViewportSize({ width: 680, height: 820 });
  await page.getByTestId("mcp-server-name").waitFor();
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth > innerWidth,
    ),
    false,
  );
  // Let Chromium finish the responsive grid and compositor transition before
  // taking the narrow evidence. The route must contain one navigation only.
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  const layout = await page.evaluate(() => {
    const settings = document.querySelectorAll('[data-testid="settings-page"]');
    const nav = document.querySelectorAll(".cba-settings-navigation");
    const r = nav[0]?.getBoundingClientRect();
    const back = document
      .querySelector('[data-testid="mcp-back"]')
      ?.getBoundingClientRect();
    return {
      settings: settings.length,
      nav: nav.length,
      navBox: r && { x: r.x, y: r.y, width: r.width, height: r.height },
      backBox: back && {
        x: back.x,
        y: back.y,
        width: back.width,
        height: back.height,
      },
    };
  });
  console.log("MCP narrow actual DOM geometry", JSON.stringify(layout));
  assert.equal(layout.settings, 1);
  assert.equal(layout.nav, 1);
  assert(
    layout.navBox &&
      Math.abs(layout.navBox.y) <= 1 &&
      layout.navBox.height <= 120,
    JSON.stringify(layout),
  );
  assert(
    layout.backBox &&
      layout.backBox.y >= layout.navBox.y + layout.navBox.height - 1,
    JSON.stringify(layout),
  );
  await snap("settings-hant-mcp-narrow");
  assert.deepEqual(errors, []);
  console.log(
    "EN/zh-Hant model/service/custom/MCP dialogs, account/protected controls, runtime state labels and unchanged raw names/draft passed.",
  );
} finally {
  await browser.close();
}
