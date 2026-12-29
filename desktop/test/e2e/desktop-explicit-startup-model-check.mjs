// Actual isolated Electron and Rust; fresh setup, never use real credentials.
// CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-explicit-startup-model-check.mjs
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { observeConfirmations } from "./confirmation.mjs";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { modelProbeQuestion, newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const configPath = path.join(f.home, ".clew", "config.json");
const config = async () => JSON.parse(await readFile(configPath, "utf8"));
let app;
try {
  const endpoint = (await config()).models.services.qa.base_url;
  await writeFile(configPath, "{}");
  const launch = async () => {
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
    const page = await app.firstWindow();
    page.setDefaultTimeout(9000);
    await app.evaluate(
      ({ app, BrowserWindow, dialog }, fixture) => {
        if (app.getPath("userData") !== fixture.profile)
          throw Error("unexpected profile");
        BrowserWindow.getAllWindows()[0].hide();
        dialog.showOpenDialog = async () => ({
          filePaths: [fixture.repo],
          canceled: false,
        });
      },
      { profile: f.userData, repo: f.repo },
    );
    await observeConfirmations(app, {
      accept: ({ message }) => message === "保存模型设置？",
    });
    return page;
  };
  let page = await launch();
  const by = (id) => page.getByTestId(id);
  const addService = "Local synthetic service";
  const openSettings = () => by("settings-page");
  const sections = () =>
    openSettings().getByRole("group", { name: "模型与服务分类" });
  await by("project-open").click();
  const tip = by("welcome-model-setup");
  await tip.click();
  await sections().getByRole("button", { name: "服务", exact: true }).click();
  await by("model-management-add").click();
  const modal = page.getByRole("dialog", {
    name: "添加自定义服务",
    exact: true,
  });
  await by("model-setup-service-name").fill(addService);
  await by("model-setup-endpoint").fill(endpoint);
  await by("model-setup-model-id").fill("first-synthetic-model");
  await by("model-setup-protocol").click();
  await page
    .getByRole("option", { name: "Chat Completions", exact: true })
    .click();
  await modal.getByRole("button", { name: "添加服务", exact: true }).click();
  await modal.waitFor({ state: "hidden" });
  const first = await config();
  assert(!first.models.default_profile);
  const id = Object.keys(first.models.profiles)[0];
  assert(id);
  await page.keyboard.press("Escape");
  await openSettings().waitFor({ state: "hidden" });

  await by("composer-input").fill(modelProbeQuestion);
  await by("send").click();
  await page
    .getByRole("alert")
    .getByText(/请在输入栏选择模型/)
    .waitFor();
  assert.equal(f.seen.length, 0);
  assert.equal(await by("composer-input").inputValue(), modelProbeQuestion);
  await by("composer-model").click();
  await page
    .locator('[data-testid="composer-profile-option"][data-value="' + id + '"]')
    .click();
  await page
    .getByRole("dialog", { name: "模型配置" })
    .waitFor({ state: "hidden" });
  await by("send").click();
  await page.getByText("391", { exact: true }).waitFor();
  assert.equal(f.seen.at(-1)?.model, "first-synthetic-model");
  assert(!(await config()).models.default_profile);

  const stateFile = (await readdir(path.dirname(configPath))).find((file) =>
    file.endsWith(".model-state.json"),
  );
  assert(stateFile);
  const memory = JSON.parse(
    await readFile(path.join(path.dirname(configPath), stateFile), "utf8"),
  );
  assert.equal(memory.last_selection.profile, id);
  console.log(
    "PASS first-save no-default, selection prompt and real model turn",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await by("composer-model").click();
  await by("composer-manage-models").click();
  await sections().getByRole("button", { name: "模型", exact: true }).click();
  const custom = openSettings().getByRole("region", {
    name: addService,
    exact: true,
  });
  await custom.getByRole("button", { name: "添加模型", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "添加模型", exact: true });
  await editor
    .getByLabel("模型 ID", { exact: true })
    .fill("explicit-synthetic-model");
  await editor.getByRole("combobox", { name: "协议", exact: true }).click();
  await page
    .getByRole("option", { name: "Chat Completions", exact: true })
    .click();
  const explicit = editor.getByRole("checkbox", {
    name: "设为共享默认模型",
    exact: true,
  });
  assert.equal(await explicit.isChecked(), false);
  await explicit.check();
  await editor.getByRole("button", { name: "保存模型", exact: true }).click();
  await editor.waitFor({ state: "hidden" });
  const saved = await config();
  assert.equal(
    saved.models.profiles[saved.models.default_profile].model,
    "explicit-synthetic-model",
  );
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS initial setup leaves startup preference empty; no send without a choice; working selection uses the shared memory; explicit checkbox works",
  );
} catch (error) {
  console.error(error);
  throw error;
} finally {
  if (app) {
    const close = app.close().catch(() => {});
    let timer;
    await Promise.race([
      close,
      new Promise((resolve) => {
        timer = setTimeout(() => {
          // Only the child launched with this fixture's isolated data root.
          app.process().kill("SIGTERM");
          resolve();
        }, 8000);
      }),
    ]);
    clearTimeout(timer);
  }
  await f.clean();
}
