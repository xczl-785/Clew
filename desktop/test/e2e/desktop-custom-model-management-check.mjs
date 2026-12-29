// Native Desktop settings with the current Rust sidecar, an isolated
// profile, a disposable loopback custom provider, and a fake SDK env key.
// CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-custom-model-management-check.mjs
import assert from "node:assert/strict";
import { observeConfirmations } from "./confirmation.mjs";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { modelProbeQuestion, newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const packaged = process.env.CLEW_QA_PACKAGED;
const f = await newFixture();
const sdkName = "Catalog Fixture";
const legacyName = "Existing SDK Model";
const customName = "Fixture Custom";
const extraName = "Second Custom Model";
let app, page;
const sdkRequests = [],
  sdkErrors = [];
// The current contract refreshes stale SDK catalogs on entry and on explicit
// Refresh, without a confirmation. Keep credentials and requests synthetic.
const sdkServer = createServer((req, res) => {
  try {
    assert.equal(req.method, "GET");
    assert.equal(req.url, "/v1/models");
    assert.equal(req.headers.authorization, "Bearer not-a-real-provider-key");
    sdkRequests.push(req.url);
    res.setHeader("Content-Type", "application/json");
    res.end(
      JSON.stringify({
        object: "list",
        data: [
          { id: "sdk-catalog-fixture", object: "model", owned_by: "fixture" },
        ],
      }),
    );
  } catch (error) {
    sdkErrors.push(String(error));
    res.statusCode = 400;
    res.end("{}");
  }
});
await new Promise((resolve) => sdkServer.listen(0, "127.0.0.1", resolve));
try {
  const configPath = path.join(f.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.models.services.qa.display_name = customName;
  config.models.services["sdk-fixture"] = {
    backend: "openai_sdk",
    display_name: sdkName,
    base_url: `http://127.0.0.1:${sdkServer.address().port}/v1`,
    auth: { type: "bearer_env", variable: "CLEW_QA_ONLY_SYNTHETIC_KEY" },
  };
  config.models.profiles["legacy-manual"] = {
    ...config.models.profiles.qa,
    service: "sdk-fixture",
    model: "legacy-manual-model",
    display_name: legacyName,
    protocol: "responses",
  };
  await writeFile(configPath, JSON.stringify(config));
  app = await _electron.launch({
    executablePath: packaged || require("electron"),
    args: [
      ...(packaged ? [] : [desktop]),
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: { ...f.env, CLEW_QA_ONLY_SYNTHETIC_KEY: "not-a-real-provider-key" },
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(9000);
  const faults = [];
  page.on("pageerror", (error) => faults.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.profile)
        throw Error("Unexpected user profile");
      const win = BrowserWindow.getAllWindows()[0];
      win.hide();
      win.setContentSize(1120, 720);
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { profile: f.userData, repo: f.repo },
  );
  await observeConfirmations(app, {
    accept: ({ message }) =>
      ["保存模型设置？", "测试这个已保存的模型？"].includes(message),
  });

  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await by("composer-model").click();
  await by("composer-manage-models").click();
  const settings = by("settings-page");
  const sdk = settings.getByRole("region", { name: sdkName, exact: true });
  const custom = settings.getByRole("region", {
    name: customName,
    exact: true,
  });
  await sdk
    .getByRole("switch", { name: "在模型选择中显示 " + legacyName })
    .waitFor();
  assert.equal(await sdk.getByText("手动管理模型", { exact: true }).count(), 0);
  assert.equal(
    await sdk.getByRole("button", { name: /^添加模型|^测试模型/ }).count(),
    0,
  );
  await sdk
    .getByRole("button", { name: "编辑模型：" + legacyName, exact: true })
    .waitFor();
  // A directory read is not a generation request. On view entry, stale
  // catalog data refreshes asynchronously; the old profile remains visible.
  await sdk.getByText("sdk-catalog-fixture", { exact: true }).waitFor();
  assert(sdkRequests.length >= 1);
  const refresh = sdk.getByRole("button", { name: "刷新模型：" + sdkName });
  const beforeRefresh = sdkRequests.length;
  await refresh.click();
  await settings.getByText("模型列表已刷新。", { exact: true }).waitFor();
  assert.equal(sdkRequests.length, beforeRefresh + 1);
  assert.deepEqual(sdkErrors, []);
  assert.equal(
    await settings
      .getByRole("combobox", { name: "默认模型", exact: true })
      .count(),
    0,
  );
  assert.equal(f.seen.length, 0);

  // The custom provider is never refreshed by a catalog request.
  assert.equal(
    await custom.getByRole("button", { name: /^刷新模型/ }).count(),
    0,
  );
  await custom.getByRole("button", { name: "添加模型", exact: true }).click();
  const add = page.getByRole("dialog", { name: "添加模型", exact: true });
  await add.getByLabel("模型 ID", { exact: true }).fill("custom-second");
  await add.getByLabel("显示名称（可选）", { exact: true }).fill(extraName);
  await add.getByRole("combobox", { name: "协议", exact: true }).click();
  await page
    .getByRole("option", { name: "Chat Completions", exact: true })
    .click();
  await add.getByRole("button", { name: "保存模型", exact: true }).click();
  await add.waitFor({ state: "hidden" });
  const extra = custom
    .getByTestId("model-setup-row")
    .filter({ hasText: extraName });
  await extra.getByRole("button", { name: "编辑模型：" + extraName }).click();
  const edit = page.getByRole("dialog", { name: "编辑模型", exact: true });
  const edited = extraName + " Edited";
  await edit.getByLabel("显示名称（可选）", { exact: true }).fill(edited);
  await edit.getByRole("button", { name: "保存模型", exact: true }).click();
  await edit.waitFor({ state: "hidden" });
  await extra.getByRole("button", { name: "测试模型：" + edited }).click();
  await settings
    .getByText("这次测试已收到有效回复。设置和对话记录未改动。", {
      exact: true,
    })
    .waitFor();
  assert.deepEqual(f.seen, [
    {
      user: modelProbeQuestion,
      toolReply: false,
      model: "custom-second",
    },
  ]);

  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  await by("composer-model").click();
  await by("composer-start-profile")
    .getByRole("option", { name: legacyName, exact: true })
    .click();
  await page.waitForFunction(
    (name) =>
      document
        .querySelector('[data-testid="composer-model"]')
        ?.textContent.includes(name),
    legacyName,
  );
  assert.match(await by("composer-model").innerText(), new RegExp(legacyName));
  await by("composer-model").click();
  await by("composer-start-profile")
    .getByRole("option", { name: edited, exact: true })
    .click();
  await page.waitForFunction(
    (name) =>
      document
        .querySelector('[data-testid="composer-model"]')
        ?.textContent.includes(name),
    edited,
  );
  assert.match(await by("composer-model").innerText(), new RegExp(edited));
  const saved = JSON.parse(await readFile(configPath, "utf8"));
  assert.equal(saved.models.default_profile, config.models.default_profile);
  for (const key of ["service", "model", "display_name", "protocol"]) {
    assert.equal(
      saved.models.profiles["legacy-manual"][key],
      config.models.profiles["legacy-manual"][key],
    );
  }
  assert.equal(saved.models.services.qa.auth.type, "none");
  assert.deepEqual(f.errors, []);
  assert.deepEqual(faults, []);
  console.log(
    "PASS SDK catalog/legacy selection and real Custom add/edit/test with no authentication",
  );
} catch (error) {
  if (page) console.error((await page.locator("body").innerText()).slice(-960));
  throw error;
} finally {
  try {
    if (app) await app.close();
  } finally {
    sdkServer.closeAllConnections();
    await new Promise((resolve) => sdkServer.close(resolve));
    await f.clean();
  }
}
