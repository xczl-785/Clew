// Real desktop and Rust with exclusively disposable local configuration.
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile, writeFile, readdir, mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";
import { settingsSection } from "./settings-navigation.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const f = await newFixture();
const configPath = path.join(f.home, ".cba", "config.json");
const config = async () => JSON.parse(await readFile(configPath, "utf8"));
const save = (data) => writeFile(configPath, JSON.stringify(data));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const output = process.env.CBA_RENDERER_OUTPUT;
let app, page;
try {
  const data = await config();
  data.models.services.qa.display_name = "Available fixture";
  Object.assign(data.models.services, {
    legacySdk: {
      backend: "openai_sdk",
      display_name: "Disconnected fixture",
      auth: { type: "none" },
    },
    wrongEnvironment: {
      backend: "deepseek_sdk",
      display_name: "Missing environment",
      auth: { type: "bearer_env", variable: "CBA_QA_NOT_SET" },
    },
    presentEnvironment: {
      backend: "mimo_api_sdk",
      display_name: "Present environment",
      auth: { type: "bearer_env", variable: "CBA_QA_MODEL_SERVICE_PRESENT" },
    },
    protectedFixture: {
      backend: "kimi_sdk",
      display_name: "Configured protected reference",
      auth: {
        type: "local_credential",
        reference: "qa-ref-this-fixture-never-created",
      },
    },
    sharedCustom: {
      ...data.models.services.qa,
      display_name: "Saved custom fixture",
    },
    account: {
      backend: "chatgpt_siwc",
      display_name: "Old account fixture",
      auth: {
        type: "siwc_account",
        registration: "qa-not-a-local-registration",
      },
    },
  });
  for (const [id, service, protocol] of [
    ["sdk-alone", "legacySdk", "responses"],
    ["sdk-hidden", "legacySdk", "responses"],
    ["custom-to-remove", "sharedCustom", "chat_completions"],
  ])
    data.models.profiles[id] = {
      ...data.models.profiles.qa,
      service,
      protocol,
      model: id,
      visible: id !== "sdk-hidden",
    };
  await save(data);
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    env: { ...f.env, CBA_QA_MODEL_SERVICE_PRESENT: "fixture-only" },
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  const faults = [];
  page.on("pageerror", (e) => faults.push(e.message));
  await page.getByTestId("project-open").waitFor();
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1300, 840);
      win.hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await by("composer-input").fill("Retain this model history");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  const historyRoot = path.join(f.home, ".cba", "threads");
  const history = () =>
    readdir(historyRoot, { recursive: true }).then((files) =>
      Promise.all(
        files
          .filter((p) => p.endsWith(".jsonl"))
          .sort()
          .map((p) => readFile(path.join(historyRoot, p), "utf8")),
      ),
    );
  const beforeHistory = await history();
  assert(beforeHistory.length > 0);
  await by("settings").click();
  const settings = await settingsSection(page, "模型与接入");
  await settings.getByRole("button", { name: "服务", exact: true }).click();
  const service = (name) =>
    settings
      .getByTestId("model-service-row")
      .filter({ has: page.getByText(name, { exact: true }) });
  await service("Missing environment").waitFor();
  const source = await service("Missing environment").evaluate(
    (el) => el.closest(".model-service-list")?.querySelector("h3")?.textContent,
  );
  assert(
    await settings
      .getByRole("region", { name: "需要处理", exact: true })
      .getByText("Missing environment", { exact: true })
      .isVisible(),
    "known missing environment was not classified as actionable: " + source,
  );
  await settings
    .getByRole("region", { name: "已配置的服务", exact: true })
    .getByText("Available fixture", { exact: true })
    .waitFor();
  await settings
    .getByRole("region", { name: "已配置的服务", exact: true })
    .getByText("Configured protected reference", { exact: true })
    .waitFor();
  await settings
    .getByRole("region", { name: "已配置的服务", exact: true })
    .getByText("Present environment", { exact: true })
    .waitFor();
  assert.equal(
    await settings
      .getByText(/无法验证|未验证远端|本机凭据引用，未验证/)
      .count(),
    0,
  );
  if (process.platform === "darwin")
    await settings
      .getByRole("region", { name: "需要处理", exact: true })
      .getByText("Old account fixture", { exact: true })
      .waitFor();

  const catalog = settings.getByRole("region", { name: "可连接", exact: true });
  assert((await catalog.getByTestId("model-provider-row").count()) > 0);
  assert.equal(
    await catalog.getByText("移除本地配置", { exact: true }).count(),
    0,
  );
  assert.equal(
    await service("Missing environment")
      .getByText("移除本地配置", { exact: true })
      .count(),
    0,
  );
  assert.equal(
    await service("Configured protected reference")
      .getByText("移除本地配置", { exact: true })
      .count(),
    0,
  );
  assert.equal(
    await service("Old account fixture")
      .getByText("移除本地配置", { exact: true })
      .count(),
    0,
  );
  const sdk = service("Disconnected fixture");
  await sdk.getByRole("button", { name: "连接", exact: true }).click();
  await sdk.getByTestId("model-service-save").waitFor();
  await sdk.getByRole("button", { name: "连接", exact: true }).click();
  const openRemove = (r) =>
    r.getByText("移除本地配置", { exact: true }).click();
  await openRemove(sdk);
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "services.png") });
  }
  const confirm = async (trigger, decide, beforeDecision = async () => {}) => {
    const shown = app.waitForEvent("window");
    await trigger();
    const dialog = await shown;
    await dialog.waitForURL("**/confirmation.html");
    await dialog.waitForFunction(
      () => document.activeElement?.id === "confirmation-cancel",
    );
    const detail = await dialog.locator("#confirmation-detail").innerText();
    await beforeDecision(detail);
    await dialog
      .locator("#confirmation-" + (decide ? "accept" : "cancel"))
      .click()
      .catch((e) => {
        if (!dialog.isClosed()) throw e;
      });
  };
  const forget = () =>
    sdk.getByRole("button", { name: "确认移除本地配置", exact: true }).click();
  const before = await readFile(configPath, "utf8");
  await confirm(forget, false, async (detail) => {
    assert.match(detail, /2 项关联模型配置/);
    assert.match(detail, /Disconnected fixture/);
  });
  await settings.getByText("已取消，未提交更改。", { exact: true }).waitFor();
  assert.equal(await readFile(configPath, "utf8"), before);
  // Change the saved service while its real final confirmation is open.
  await confirm(forget, true, async () => {
    const changed = await config();
    changed.models.services.legacySdk.auth = {
      type: "bearer_env",
      variable: "CBA_QA_NOT_SET",
    };
    changed.models.default_profile = "sdk-hidden";
    await save(changed);
  });
  await settings
    .getByText(/配置已在其他客户端更新/)
    .last()
    .waitFor();
  const kept = await config();
  assert.equal(kept.models.services.legacySdk.auth.type, "bearer_env");
  assert(kept.models.profiles["sdk-hidden"]);
  await sdk.getByRole("button", { name: "断开", exact: true }).click();
  await confirm(
    () => sdk.getByRole("button", { name: "确认断开", exact: true }).click(),
    true,
  );
  await settings.getByText("服务已断开。", { exact: true }).waitFor();
  assert.equal((await config()).models.services.legacySdk.auth.type, "none");
  await openRemove(sdk);
  await confirm(forget, true, async (detail) => {
    assert.match(detail, /当前启动默认会清空/);
    assert.match(detail, /会话历史保留/);
  });
  await sdk.waitFor({ state: "hidden" });
  const result = await config();
  assert(!result.models.services.legacySdk);
  assert(!result.models.profiles["sdk-alone"]);
  assert(!result.models.profiles["sdk-hidden"]);
  assert(
    result.models.services.wrongEnvironment &&
      result.models.services.protectedFixture &&
      result.models.services.account,
  );
  assert.equal(result.models.default_profile, null);
  assert.deepEqual(await history(), beforeHistory);
  await catalog.getByText("OpenAI API", { exact: true }).waitFor();
  console.log(
    "PASS states distinguish missing env, configured native ref, usable and provider-only; no account deletion",
  );
  console.log(
    "PASS cancel/stale confirmation retain exact service and profiles; explicit disconnect then forget preserves others/history and catalog entry",
  );
  const custom = service("Saved custom fixture");
  await custom.getByRole("button", { name: "编辑", exact: true }).click();
  await custom.getByText("移除此服务", { exact: true }).click();
  await confirm(
    () =>
      custom.getByRole("button", { name: "确认移除服务", exact: true }).click(),
    true,
  );
  await custom.waitFor({ state: "hidden" });
  assert(!(await config()).models.profiles["custom-to-remove"]);
  assert.deepEqual(await history(), beforeHistory);
  assert.deepEqual(faults, []);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS existing confirmed Custom removal still works; no history change",
  );
  // Release the real fixture session before tearing down its settings UI.
  await page
    .getByRole("button", { name: "返回 CBA Desktop", exact: true })
    .click();
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
} finally {
  try {
    // The fixture exercises modal confirmations, not native shutdown. Close
    // only the child Playwright launched with the disposable profile above.
    const child = app?.process();
    if (child && child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill("SIGKILL");
      await exited;
    }
  } finally {
    await f.clean();
  }
}
