// Actual Electron + Rust, disposable configuration, no model requests.
import assert from "node:assert/strict";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const qa = process.env.CLEW_QA_TMPDIR;
assert(path.isAbsolute(qa ?? ""));
const f = await newFixture();
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const folder = path.join(f.home, ".clew");
const configPath = path.join(folder, "config.json");
const opaque = "model-385712-1764849801462-";
const ids = {
  primary: opaque + "1",
  otherService: opaque + "2",
  alpha: opaque + "3",
  beta: opaque + "4",
  twinOne: opaque + "5",
  twinTwo: opaque + "6",
  twinResponses: opaque + "7",
  hidden: opaque + "8",
  hiddenInService: opaque + "9",
  missing: opaque + "10",
  oldAccount: opaque + "11",
  openai: opaque + "12",
  deepseek: opaque + "13",
  noLabel: opaque + "14",
  sdkAlpha: opaque + "15",
  sdkBeta: opaque + "16",
};
let app;
try {
  const config = JSON.parse(await readFile(configPath, "utf8"));
  const qaService = config.models.services.qa;
  const sdkAuth = { type: "bearer_env", variable: "CLEW_QA_SYNTHETIC_SDK" };
  config.models.services = {
    qa: { ...qaService, display_name: "Primary connection" },
    second: { ...qaService, display_name: "Other connection" },
    hidden: { ...qaService, display_name: "Hidden service", visible: false },
    missing: {
      ...qaService,
      display_name: "Missing credential",
      auth: { type: "bearer_env", variable: "CLEW_QA_MISSING_SDK" },
    },
    account: {
      backend: "chatgpt_siwc",
      display_name: "Unavailable ChatGPT fixture",
      auth: { type: "siwc_account", registration: "fixture-only" },
    },
    openai: { ...qaService, backend: "openai_sdk", auth: sdkAuth },
    deepseek: { ...qaService, backend: "deepseek_sdk", auth: sdkAuth },
  };
  const template = config.models.profiles.qa;
  const profile = (service, name, model, extras = {}) => ({
    ...template,
    service,
    model,
    display_name: name,
    ...extras,
  });
  config.models.profiles = {
    [ids.primary]: profile("qa", "Shared display", "qa-model"),
    [ids.otherService]: profile("second", "Shared display", "qa-model"),
    [ids.alpha]: profile("qa", "Local duplicate", "alias-alpha"),
    [ids.beta]: profile("qa", "Local duplicate", "alias-beta"),
    [ids.twinOne]: profile("qa", "Exact route", "same-route"),
    [ids.twinTwo]: profile("qa", "Exact route", "same-route"),
    [ids.twinResponses]: profile("qa", "Exact route", "same-route", {
      protocol: "responses",
    }),
    [ids.hidden]: profile("qa", "Shared display", "hidden-model", {
      visible: false,
    }),
    [ids.hiddenInService]: profile("hidden", "Shared display", "quiet-model"),
    [ids.missing]: profile("missing", "Shared display", "unready-model"),
    [ids.oldAccount]: profile(
      "account",
      "Shared display",
      "old-account-model",
      {
        protocol: "responses",
      },
    ),
    [ids.openai]: profile("openai", "SDK display", "gpt-4.1", {
      protocol: "responses",
    }),
    [ids.deepseek]: profile("deepseek", "SDK display", "deepseek-chat"),
    [ids.noLabel]: profile("qa", null, "slug-only"),
    [ids.sdkAlpha]: profile("openai", "SDK duplicate", "gpt-4.1-mini", {
      protocol: "responses",
    }),
    [ids.sdkBeta]: profile("openai", "SDK duplicate", "gpt-4.1-nano", {
      protocol: "responses",
    }),
  };
  config.models.default_profile = ids.primary;
  const original = JSON.stringify(config);
  await writeFile(configPath, original);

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
    env: { ...f.env, CLEW_QA_SYNTHETIC_SDK: "synthetic-not-a-real-key" },
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.userData)
        throw new Error("Unexpected application profile.");
      const win = BrowserWindow.getAllWindows()[0];
      win.hide();
      win.setContentSize(1080, 780);
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  const by = (id) => page.getByTestId(id);
  const option = (id) =>
    by("composer-profile-option").and(page.locator(`[data-value="${id}"]`));
  const search = by("composer-model-search");
  const opener = by("composer-model");
  const open = async () => {
    await opener.click();
    await search.waitFor();
  };
  const selectedInRust = async (expected) => {
    await search.waitFor({ state: "hidden" });
    const file = (await readdir(folder)).find((name) =>
      name.endsWith(".model-state.json"),
    );
    assert(file, "Rust wrote no working model state");
    const saved = JSON.parse(await readFile(path.join(folder, file), "utf8"));
    assert.equal(saved.last_selection.profile, expected);
  };
  const text = async (id, group, label, detail) => {
    const row = option(id);
    assert.equal(
      await row.evaluate((e) => e.closest('[role="group"]').ariaLabel),
      group,
    );
    assert.equal(await row.locator("b").textContent(), label);
    if (detail === undefined)
      assert.equal(await row.locator("small").count(), 0);
    else assert.equal(await row.locator("small").textContent(), detail);
  };

  await by("project-open").click();
  await open();
  await option(ids.primary).waitFor();
  assert.equal(await by("composer-profile-option").count(), 12);
  for (const id of [
    ids.hidden,
    ids.hiddenInService,
    ids.missing,
    ids.oldAccount,
  ])
    assert.equal(await option(id).count(), 0);
  await text(ids.primary, "Primary connection", "Shared display");
  await text(ids.otherService, "Other connection", "Shared display");
  await text(ids.alpha, "Primary connection", "Local duplicate", "alias-alpha");
  await text(ids.beta, "Primary connection", "Local duplicate", "alias-beta");
  await text(ids.twinOne, "Primary connection", "Exact route", "#1 · Chat");
  await text(ids.twinTwo, "Primary connection", "Exact route", "#2 · Chat");
  await text(
    ids.twinResponses,
    "Primary connection",
    "Exact route",
    "Responses",
  );
  await text(ids.openai, "OpenAI API", "SDK display");
  await text(ids.deepseek, "DeepSeek", "SDK display");
  await text(ids.sdkAlpha, "OpenAI API", "SDK duplicate", "gpt-4.1-mini");
  await text(ids.sdkBeta, "OpenAI API", "SDK duplicate", "gpt-4.1-nano");
  await text(ids.noLabel, "Primary connection", "slug-only");
  const results = await by("composer-model-results").innerText();
  assert(!results.includes(opaque), "opaque profile ID appeared as user text");

  const capture = async (name) => {
    const output = process.env.CLEW_QA_ARTIFACTS;
    if (!output) return;
    assert(path.isAbsolute(output));
    await mkdir(output, { recursive: true });
    await page.getByRole("dialog", { name: "模型配置" }).screenshot({
      path: path.join(output, name),
    });
  };
  await capture("model-labels.png");
  await search.fill("Shared display");
  assert.equal(await by("composer-profile-option").count(), 2);
  await capture("model-labels-by-service.png");
  await search.fill("SDK display");
  assert.equal(await by("composer-profile-option").count(), 2);
  await capture("model-labels-by-sdk.png");
  await search.fill("Other connection");
  assert.equal(await by("composer-profile-option").count(), 1);
  await text(ids.otherService, "Other connection", "Shared display");
  await search.fill(opaque + "4");
  assert.equal(await by("composer-profile-option").count(), 1);
  await search.fill(opaque.slice(0, -1));
  assert.equal(await by("composer-profile-option").count(), 12);
  await search.fill("second");
  assert.equal(await by("composer-profile-option").count(), 1);
  await text(ids.otherService, "Other connection", "Shared display");
  await search.fill("alias-beta");
  assert.equal(await by("composer-profile-option").count(), 1);
  await text(ids.beta, "Primary connection", "Local duplicate", "alias-beta");
  await search.press("ArrowDown");
  await page.keyboard.press("Enter");
  await selectedInRust(ids.beta);
  await open();
  await search.fill("Exact route");
  assert.equal(await by("composer-profile-option").count(), 3);
  await option(ids.twinTwo).click();
  await selectedInRust(ids.twinTwo);
  await open();
  await search.fill(ids.twinOne);
  assert.equal(await by("composer-profile-option").count(), 1);
  // Neither selection pinning nor an exact-ID search silently renumbers twins.
  await text(ids.twinOne, "Primary connection", "Exact route", "#1 · Chat");
  await search.press("Escape");
  await search.waitFor({ state: "hidden" });

  assert.equal(await readFile(configPath, "utf8"), original);
  assert.deepEqual(f.seen, []);
  assert.deepEqual(f.errors, []);
  assert.deepEqual(errors, []);
  console.log(
    "PASS model labels, in-service ambiguity, filtering and exact Rust working profile",
  );
} finally {
  try {
    if (app) await app.close();
  } finally {
    await f.clean();
  }
}
