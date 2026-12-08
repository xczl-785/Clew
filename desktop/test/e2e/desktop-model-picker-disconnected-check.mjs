// Real Electron + matching Rust, synthetic config/history, loopback only.
// Mac tests actual non-supported SIWC projection, not real Windows OAuth.
import assert from "node:assert/strict";
import { readFile, writeFile, mkdir, readdir } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, modelProbeQuestion } from "./fixture.mjs";
import { settingsSection } from "./settings-navigation.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const f = await newFixture();
let refusedRequests = 0;
const refusal = createServer((req, res) => {
  refusedRequests++;
  assert.equal(req.url, "/v1/chat/completions");
  res.writeHead(400, { "Content-Type": "application/json" });
  res.end(
    JSON.stringify({
      error: { message: "synthetic refusal: never display raw provider body" },
    }),
  );
});
await new Promise((resolve) => refusal.listen(0, "127.0.0.1", resolve));
const historyBytes = async () => {
  const root = path.join(f.home, ".clew/threads");
  return Promise.all(
    (await readdir(root, { recursive: true }))
      .filter((p) => p.endsWith(".jsonl"))
      .sort()
      .map(async (p) => [p, await readFile(path.join(root, p), "utf8")]),
  );
};
let app, page;
const faults = [];
const configPath = path.join(f.home, ".clew/config.json");
const output = path.resolve(desktop, "../local/qa-model-picker-disconnected");
await mkdir(output, { recursive: true });
try {
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.models.services.qa.display_name = "Healthy Custom";
  config.models.services.selected = {
    ...config.models.services.qa,
    display_name: "Selected Custom",
  };
  config.models.profiles["qa-alternate"].service = "selected";
  config.models.profiles["qa-alternate"].display_name = "Selected Model";
  config.models.services.missing = {
    ...config.models.services.qa,
    auth: { type: "bearer_env", variable: "CLEW_QA_NO_CREDENTIAL" },
  };
  config.models.services.disconnectedSdk = {
    backend: "openai_sdk",
    auth: { type: "none" },
  };
  config.models.services.oldAccount = {
    backend: "chatgpt_siwc",
    display_name: "Old ChatGPT Fixture",
    auth: {
      type: "siwc_account",
      registration: "fixture-no-stored-registration",
    },
  };
  for (const [id, service, name] of [
    ["missing", "missing", "Missing Key Fixture"],
    ["sdk", "disconnectedSdk", "Disconnected SDK Fixture"],
    ["old-sol", "oldAccount", "Old Sol Fixture"],
    ["old-terra", "oldAccount", "Old Terra Fixture"],
  ]) {
    config.models.profiles[id] = {
      ...config.models.profiles.qa,
      service,
      model: id,
      display_name: name,
      protocol: service === "missing" ? "chat_completions" : "responses",
    };
  }
  await writeFile(configPath, JSON.stringify(config));
  const original = await readFile(configPath, "utf8");
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => faults.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      assertProfile();
      function assertProfile() {
        if (app.getPath("userData") !== fixture.profile)
          throw Error("Unexpected user profile");
      }
      const win = BrowserWindow.getAllWindows()[0];
      win.hide();
      win.setContentSize(1180, 820);
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { profile: f.userData, repo: f.repo },
  );
  const by = (id) => page.getByTestId(id);
  const option = (id) =>
    by("composer-profile-option").and(page.locator(`[data-value="${id}"]`));
  const openPicker = async () => {
    await by("composer-model").click();
    await by("composer-model-search").waitFor();
  };
  const closePicker = async () => {
    await page.keyboard.press("Escape");
    await by("composer-model-search").waitFor({ state: "hidden" });
  };
  // The picker consumes a confirmed snapshot; model Settings owns a fresh read.
  const acceptFreshSettings = async () => {
    await openPicker();
    await by("composer-manage-models").click();
    const management = await settingsSection(page, "模型与接入");
    await management.getByRole("button", { name: "服务", exact: true }).click();
    await management
      .getByText("Old ChatGPT Fixture", { exact: true })
      .first()
      .waitFor();
    await page
      .getByRole("button", { name: "返回 Clew Desktop", exact: true })
      .click();
    await by("composer-model").waitFor();
  };
  await by("project-open").click();
  await openPicker();
  assert.equal(await by("composer-unavailable-trigger").count(), 0);
  assert.equal(await by("composer-unavailable-profile").count(), 0);
  assert.equal(await option("qa").count(), 1);
  assert.equal(await option("qa-alternate").count(), 1);
  assert.equal(await by("composer-profile-option").count(), 2);
  await by("composer-model-search").fill("Old Sol Fixture");
  assert.equal(await by("composer-profile-option").count(), 0);
  await page.getByText("没有匹配的可选模型。", { exact: true }).waitFor();
  await by("composer-model-search").press("Enter");
  assert(await by("composer-model-search").isVisible());
  await by("composer-model-search").fill("");
  await page.screenshot({
    path: path.join(output, "picker-available-only.png"),
  });
  await by("composer-manage-models").click();
  const modelSettings = await settingsSection(page, "模型与接入");
  await modelSettings
    .getByRole("button", { name: "服务", exact: true })
    .click();
  await modelSettings
    .getByText("Old ChatGPT Fixture", { exact: true })
    .first()
    .waitFor();
  const projection = await page.evaluate(() => window.clew.modelSettings());
  const old = projection.services.find((s) => s.id === "oldAccount");
  assert.equal(old.connected, false);
  assert.equal(
    old.credentialStatus,
    process.platform === "win32" ? "siwc_signed_out" : "siwc_unsupported",
  );
  assert.equal(
    projection.profiles.filter((p) => p.service === "oldAccount").length,
    2,
  );
  assert.equal(await readFile(configPath, "utf8"), original);
  await page
    .getByRole("button", { name: "返回 Clew Desktop", exact: true })
    .click();
  await openPicker();
  await by("composer-model-search").fill("Selected Model");
  await by("composer-model-search").evaluate((el) => {
    el.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    el.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        bubbles: true,
        cancelable: true,
        isComposing: true,
      }),
    );
  });
  assert(
    await by("composer-model-search").isVisible(),
    "IME Enter cannot select",
  );
  assert.equal(f.seen.length, 0);
  await by("composer-model-search").evaluate((el) =>
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
  );
  await by("composer-model-search").press("ArrowDown");
  await page.keyboard.press("Enter");
  await by("composer-model-search").waitFor({ state: "hidden" });
  await by("composer-input").fill(modelProbeQuestion);
  await by("send").click();
  await page.getByText("391", { exact: true }).waitFor();
  await by("stop").waitFor({ state: "hidden" });
  assert.equal(f.seen.filter((r) => r.user === modelProbeQuestion).length, 1);
  const priorTitle = await by("composer-model").getAttribute("title");
  assert(priorTitle.includes("Selected Model"));
  const priorHistory = await historyBytes();
  // This is an isolated fixture mutation, not a live service/account operation.
  config.models.services.selected.auth = {
    type: "bearer_env",
    variable: "CLEW_QA_NO_CREDENTIAL",
  };
  await writeFile(configPath, JSON.stringify(config));
  const disconnected = await readFile(configPath, "utf8");
  await openPicker();
  assert.equal(
    await option("qa-alternate").count(),
    1,
    "warm selector should keep the confirmed snapshot",
  );
  assert.equal(
    await page.getByText("正在读取本机配置…", { exact: true }).count(),
    0,
  );
  await closePicker();
  await acceptFreshSettings();
  await openPicker();
  await page.locator(".compose-choice-stale").waitFor();
  assert.match(
    await page.locator(".compose-choice-stale").innerText(),
    /Selected Model.*已无法选择.*缺少所需的环境凭据/,
  );
  assert.equal(await option("qa-alternate").count(), 0);
  assert.equal(await option("qa").count(), 1);
  assert.equal(
    await by("composer-profile-option")
      .and(page.locator('[aria-selected="true"]'))
      .count(),
    0,
  );
  await page.screenshot({
    path: path.join(output, "picker-stale-selection.png"),
  });
  await closePicker();
  const blockedQuestion = "Do not send this through another service.";
  await by("composer-input").fill(blockedQuestion);
  await by("send").click();
  await page.waitForFunction(() =>
    document.body.innerText.includes("本次未发送到模型服务"),
  );
  await by("stop").waitFor({ state: "hidden" });
  assert.equal(f.seen.filter((r) => r.user === blockedQuestion).length, 0);
  assert.match(
    await by("composer-model").getAttribute("title"),
    /Selected Model/,
  );
  assert.equal(await page.getByText("391", { exact: true }).count(), 1);
  assert.equal(await readFile(configPath, "utf8"), disconnected);
  await page.screenshot({
    path: path.join(output, "send-refused-history-kept.png"),
  });
  assert.equal(await by("composer-input").inputValue(), blockedQuestion);
  assert.deepEqual(
    await historyBytes(),
    priorHistory,
    "local model preparation failure must not invent a new durable turn",
  );
  // Same selected instance, valid local setup, actual loopback HTTP rejection:
  // a prior local error must not relabel this remote failure.
  config.models.services.selected.auth = { type: "none" };
  config.models.services.selected.base_url = `http://127.0.0.1:${refusal.address().port}/v1`;
  await writeFile(configPath, JSON.stringify(config));
  await by("composer-input").fill("QA actual remote rejection");
  await by("send").click();
  await page
    .getByText(/模型服务拒绝了本次请求。请检查模型配置或调整输入。/)
    .waitFor();
  assert.equal(refusedRequests, 1);
  assert.equal(
    await page
      .getByText(
        "当前模型配置或凭据不可用。本次未发送到模型服务，请核对模型和接入。",
        { exact: true },
      )
      .count(),
    0,
  );
  // The second external edit triggers CAS at selection, not a scan on menu open.
  // After the explicit retry on the refreshed snapshot, healthy default is never
  // silently chosen; this click is the only recovery.
  await openPicker();
  await option("qa").click();
  await page.getByText("模型配置已变化，请重选。", { exact: true }).waitFor();
  assert.match(
    await by("composer-model").getAttribute("title"),
    /Selected Model/,
  );
  await option("qa").click();
  await by("composer-model-search").waitFor({ state: "hidden" });
  await by("composer-input").fill(blockedQuestion);
  await by("send").click();
  await page.getByText("QA: request complete.", { exact: true }).waitFor();
  assert.equal(f.seen.filter((r) => r.user === blockedQuestion).length, 1);
  // No usable candidates is setup-empty, not a misleading search miss.
  config.models.services.qa.auth = {
    type: "bearer_env",
    variable: "CLEW_QA_NO_CREDENTIAL",
  };
  config.models.services.selected.auth = {
    type: "bearer_env",
    variable: "CLEW_QA_NO_CREDENTIAL",
  };
  await writeFile(configPath, JSON.stringify(config));
  await acceptFreshSettings();
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(680, 700),
  );
  const closeNav = page.getByRole("button", { name: "关闭侧栏", exact: true });
  await closeNav.waitFor();
  await closeNav.click();
  await openPicker();
  await page
    .getByText("未找到可选模型。可在下方「管理模型与接入」里添加。", {
      exact: true,
    })
    .waitFor();
  assert.equal(await by("composer-profile-option").count(), 0);
  assert(await by("composer-manage-models").isVisible());
  await by("composer-model-search").press("Enter");
  assert(await by("composer-model-search").isVisible());
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth > innerWidth,
    ),
    false,
  );
  await page.screenshot({ path: path.join(output, "picker-empty-narrow.png") });
  await closePicker();
  assert.deepEqual(f.errors, []);
  assert.deepEqual(faults, []);
  console.log(
    JSON.stringify({
      passed: true,
      platform: process.platform,
      accountStatus: old.credentialStatus,
      checks: [
        "healthy custom retained",
        "stale account/SDK/env hidden including search",
        "settings services retain disconnected metadata",
        "selected disconnect has exact reason and no replacement selection",
        "no model request after disconnect",
        "historical reply/model retained",
        "explicit healthy switch recovers",
        "same-instance local failure then actual HTTP rejection retain distinct classes",
        "local refusal preserves draft and exact durable history",
        "IME and keyboard selection",
        "narrow all-unavailable setup empty state with management entry",
      ],
      requests: f.seen,
      refusedRequests,
    }),
  );
} catch (error) {
  if (page)
    console.error((await page.locator("body").innerText()).slice(-4500));
  throw error;
} finally {
  try {
    if (app) await app.close();
  } finally {
    refusal.closeAllConnections?.();
    await new Promise((resolve) => refusal.close(resolve));
    await f.clean();
  }
}
