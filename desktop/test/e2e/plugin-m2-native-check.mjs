// Native Electron and Rust, synthetic workbench/HOME only; this never authenticates a real account.
// CLEW_QA_TMPDIR=/absolute/isolated node test/e2e/plugin-m2-native-check.mjs /absolute/evidence
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile, chmod } from "node:fs/promises";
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
const configFile = path.join(fixture.home, ".clew", "config.json");
let app;
try {
  // A no-account CLI fixture is visible only to this process tree. If the
  // product instead finds no CLI it reports that honestly.
  const tools = path.join(fixture.root, "fixture-tools");
  await mkdir(tools);
  const gh = path.join(tools, "gh");
  await writeFile(
    gh,
    "#!/bin/sh\ncase \"$*\" in\n  --version) printf 'gh version 2.0.0\\n'; exit 0;;\n  'auth status'*) exit 1;;\n  *) exit 2;;\nesac\n",
  );
  await chmod(gh, 0o700);
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + fixture.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: { ...fixture.env, PATH: tools + path.delimiter + fixture.env.PATH },
  });
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 990);
  }, fixture.repo);
  const page = await app.firstWindow();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(11000);
  const by = (id) => page.getByTestId(id);
  const panel = by("extension-settings"),
    detail = by("plugin-details");
  const card = (id) => by("plugin-catalog-" + id);
  const action = (text) =>
    detail.getByRole("button", { name: text, exact: true });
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
  const readInlineCredential = async (fragment) => {
    // A committed URL is observable before the preload has initialized the DOM.
    // Wait for the common inline mode, never for the expected text itself.
    const until = Date.now() + 5000;
    while (Date.now() < until) {
      const state = await app.evaluate(async ({ BrowserWindow }, expected) => {
        const view = BrowserWindow.getAllWindows()[0].contentView.children.find(
          (child) =>
            child.webContents?.getURL().endsWith("credential.html" + expected),
        );
        return (
          (await view?.webContents?.executeJavaScript(`(() => {
            if (document.documentElement?.dataset.mode !== "inline") return null;
            const input = document.querySelector("#api-key");
            return {
              label: input?.getAttribute("aria-label"),
              placeholder: input?.getAttribute("placeholder"),
            };
          })()`)) ?? null
        );
      }, fragment);
      if (state) return state;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.fail("Private inline WebContents did not initialize: " + fragment);
  };
  await by("project-open").click();
  await page
    .getByText(path.basename(fixture.repo), { exact: true })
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
  for (const [id, label, install] of [
    ["context7", "API Key 可选", "安装并启用"],
    ["github", "需要 PAT", "安装插件"],
    ["notion", "OAuth 授权", "安装插件"],
  ]) {
    await card(id).getByText(label, { exact: true }).waitFor();
    await card(id).click();
    await action(install).click();
    await action("停用插件").waitFor();
    if (id === "context7") {
      await action("添加 API Key").click();
      await detail.locator("[data-protected-key-field]").waitFor();
      assert.deepEqual(await readInlineCredential("#inline"), {
        label: "API Key",
        placeholder: "sk-...",
      });
      await action("取消").click();
    }
    await back();
  }
  assert.equal(
    await by("settings-page")
      .locator(".cba-settings-content")
      .evaluate((node) => node.getBoundingClientRect().width),
    768,
  );
  await screenshot("clew-m2-plugin-list.png");

  await card("github").click();
  await by("plugin-key-section")
    .getByText("个人访问令牌（PAT）", { exact: true })
    .waitFor();
  await by("plugin-gh-section").waitFor();
  assert.equal(await by("plugin-oauth-section").count(), 0);
  const githubOptions = by("plugin-option-section");
  await githubOptions.getByRole("switch").waitFor();
  assert((await githubOptions.getByRole("checkbox").count()) >= 2);
  await action("检查 gh 状态").click();
  await by("plugin-gh-section")
    .getByText(
      /gh 尚未登录|未找到 gh CLI|无法读取 gh 状态|项目禁止联网，未检查 gh 状态/,
    )
    .waitFor();
  await action("添加 PAT").click();
  await detail.locator("[data-protected-key-field]").waitFor();
  assert.deepEqual(await readInlineCredential("#inline-pat"), {
    label: "PAT",
    placeholder: "PAT",
  });

  assert.equal(await page.locator('input[type="password"]').count(), 0);
  // No credential typed; this snapshot only shows the ready field.
  await screenshot("clew-m2-github-detail.png");
  await action("取消").click();
  await back();

  await card("notion").click();
  await action("登录并授权").waitFor();
  await by("plugin-oauth-section")
    .getByText("尚未授权", { exact: true })
    .waitFor();
  assert.equal(await by("plugin-key-section").count(), 0);
  assert.equal(await by("plugin-gh-section").count(), 0);
  const notionOptions = by("plugin-option-section");
  const readOnly = notionOptions.getByRole("switch");
  await readOnly.waitFor();
  assert(await readOnly.isChecked(), "Notion must default to read only");
  await screenshot("clew-m2-notion-detail.png");
  await readOnly.click();
  await panel.getByText("插件选项已保存。", { exact: true }).waitFor();
  assert(!(await readOnly.isChecked()));
  await readOnly.click();
  await panel.getByText("插件选项已保存。", { exact: true }).waitFor();
  assert(await readOnly.isChecked());
  await back();
  await card("notion").click();
  assert(await by("plugin-option-section").getByRole("switch").isChecked());
  const config = await readFile(configFile, "utf8");
  assert(!config.includes("synthetic-secret"));
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "runtime.json"),
    JSON.stringify(
      {
        nativeElectron: true,
        actualRust: true,
        listShowsAllThree: true,
        githubPATPrivateView: true,
        context7APIKeyPrivateView: true,
        notionReadOnlyRoundTrip: true,
        credentialPosted: false,
        realProviderOAuth: false,
      },
      null,
      2,
    ),
  );
  console.log(
    "PASS Mac native Clew M2 list, GitHub PAT and gh, Notion OAuth controls and read-only round trip",
  );
} finally {
  await app?.close();
  await fixture.clean();
}
