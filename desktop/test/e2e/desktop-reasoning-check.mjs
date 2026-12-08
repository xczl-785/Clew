import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

assert.equal(
  process.platform,
  "darwin",
  "This evidence verifies the Mac package",
);
assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Set an absolute, isolated CLEW_QA_TMPDIR before running the fixture",
);
const arg = (key) => {
  const i = process.argv.indexOf(key);
  assert(i >= 0 && process.argv[i + 1], key);
  return path.resolve(process.argv[i + 1]);
};
const fixtures = arg("--fixtures"),
  exe = arg("--packaged"),
  output = arg("--artifacts");
const missing = process.argv.includes("--missing-default");
const { _electron } = createRequire(
  path.resolve(fixtures, "../../package.json"),
)("playwright-core");
const { newFixture, receipt } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs"))
);
const f = await newFixture();
const cp = path.join(f.home, ".clew", "config.json"),
  cfg = async () => JSON.parse(await readFile(cp, "utf8"));
const sentinel = "qa-isolated-present-env-value-not-a-secret";
let app, page;
const cases = [];
const report = (name, proof = {}) => {
  cases.push(name);
  console.log("PASS", name, JSON.stringify(proof));
};
try {
  await mkdir(output, { recursive: true });
  const data = await cfg();
  const orig = data.models.profiles.qa;
  const proofProfile = (name, service = "qa") => ({
    ...orig,
    service,
    display_name: name,
    model: "qa-synthetic-responses-" + service,
    protocol: "responses",
    reasoning: { mode: "enabled", effort: "high" },
  });
  data.models.services["missing"] = {
    ...data.models.services.qa,
    auth: { type: "bearer_env", variable: "CLEW_QA_REASONING_ABSENT" },
  };
  data.models.services["present"] = {
    ...data.models.services.qa,
    auth: { type: "bearer_env", variable: "CLEW_QA_REASONING_PRESENT" },
  };
  data.models.profiles["proof-saved-only"] = proofProfile(
    "Synthetic Saved Only",
  );
  data.models.profiles["proof-declared"] = {
    ...proofProfile("Synthetic Declared"),
    responses_reasoning_levels: ["medium", "high"],
  };
  data.models.profiles["proof-missing"] = {
    ...proofProfile("Synthetic Missing Declared", "missing"),
    responses_reasoning_levels: ["medium", "high"],
  };
  data.models.profiles["proof-present"] = {
    ...proofProfile("Synthetic Present Unverified", "present"),
    responses_reasoning_levels: ["medium", "high"],
  };
  data.models.services["official"] = {
    backend: "openai_sdk",
    auth: { type: "bearer_env", variable: "CLEW_QA_REASONING_ABSENT" },
  };
  data.models.profiles["official"] = {
    ...proofProfile("Synthetic Official Native", "official"),
    model: "gpt-6.1-sol",
  };
  data.models.default_profile = missing ? "proof-missing" : "proof-saved-only";
  await writeFile(cp, JSON.stringify(data));
  assert.equal(f.env.CLEW_QA_REASONING_ABSENT, undefined);
  app = await _electron.launch({
    executablePath: exe,
    args: ["--user-data-dir=" + f.userData],
    cwd: f.repo,
    timeout: 21000,
    env: {
      ...f.env,
      PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
      CLEW_QA_REASONING_PRESENT: sentinel,
    },
  });
  page = await app.firstWindow({ timeout: 17000 });
  page.setDefaultTimeout(9000);
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
  }, f.repo);
  const by = (id) => page.getByTestId(id);
  const modelMenu = page.getByRole("dialog", { name: "模型配置", exact: true });
  const reasoningMenu = page.getByRole("dialog", {
    name: "思考等级",
    exact: true,
  });
  const choices = () => by("composer-effort-option");
  const available = (id) =>
    by("composer-profile-option").locator(
      "xpath=self::*[@data-value='" + id + "']",
    );
  const shot = (name) =>
    page.screenshot({
      path: path.join(output, name + ".png"),
      animations: "disabled",
    });
  await by("project-open").click();
  await by("composer-input").waitFor();
  const safeSettings = await page.evaluate(async () => {
    const all = await window.clew.projects();
    const { id } = all.find((x) => x.name === "demo-repo");
    return window.clew.settings(id);
  });
  assert.doesNotMatch(
    JSON.stringify(safeSettings),
    new RegExp(sentinel + "|CLEW_QA_REASONING_"),
  );
  const p = (id) => safeSettings.profiles.find((x) => x.id === id);
  const values = (id) => p(id).reasoningChoices.map((x) => x.value);
  assert.equal(p("proof-saved-only").reasoningSource, "unknown");
  assert.deepEqual(values("proof-saved-only"), ["service_default"]);
  assert.equal(p("proof-missing").credentialStatus, "env_missing");
  assert.equal(p("proof-present").credentialStatus, "unverified");
  assert.equal(p("proof-declared").credentialStatus, "not_required");
  assert.equal(p("proof-missing").reasoningSource, "declared");
  assert.deepEqual(values("proof-missing"), [
    "service_default",
    "medium",
    "high",
  ]);
  assert.equal(p("official").reasoningSource, "official_reference");
  assert(values("official").includes("xhigh"));
  assert.deepEqual(f.seen, []);
  report(
    "Trusted packaged Rust Settings distinguishes unknown, declared and official support without probing credentials or leaking a variable",
    { default: data.models.default_profile },
  );
  await by("composer-reasoning").click();
  await reasoningMenu.waitFor();
  if (missing) {
    await reasoningMenu
      .getByText(/共享配置 · Synthetic Missing Declared/)
      .waitFor();
    const medium = reasoningMenu.locator(
      '[data-testid="composer-effort-option"][data-value="medium"]',
    );
    await medium.waitFor();
    await medium.click();
    await page.waitForFunction(
      () =>
        document
          .querySelector(
            '[data-testid="composer-effort-option"][data-value="medium"]',
          )
          ?.getAttribute("aria-pressed") === "true",
    );
    assert.equal(
      (await cfg()).models.profiles["proof-missing"].reasoning.effort,
      "medium",
    );
    assert.equal((await cfg()).models.default_profile, "proof-missing");
    assert.equal((await cfg()).models.services.missing.auth.type, "bearer_env");
    assert.deepEqual(f.seen, []);
    await shot("02-missing-credential-config-only");
    await page.keyboard.press("Escape");
    await reasoningMenu.waitFor({ state: "hidden" });
    await by("composer-model").click();
    await modelMenu.waitFor();
    await by("composer-model-search").fill("Synthetic Missing Declared");
    await by("composer-unavailable-profile")
      .filter({ hasText: "Synthetic Missing Declared" })
      .waitFor();
    assert.equal(await available("proof-missing").count(), 0);
    await shot("03-missing-profile-remains-unselectable");
    await page.keyboard.press("Escape");
    await modelMenu.waitFor({ state: "hidden" });
    report(
      "A valid declaration can save only future config for a missing credential; the same profile still cannot be selected to start a model and no request was made",
    );
  } else {
    await reasoningMenu.getByText(/当前共享值：高/).waitFor();
    assert.equal(await choices().count(), 1);
    await choices().filter({ hasText: "默认" }).click();
    await reasoningMenu
      .getByText(/当前共享值：默认。此模型没有已声明的可调等级。/)
      .waitFor();
    assert.equal(
      (await cfg()).models.profiles["proof-saved-only"].reasoning.mode,
      "service_default",
    );
    assert.deepEqual(f.seen, []);
    await shot("01-unknown-saved-value-reset");
    await page.keyboard.press("Escape");
    await reasoningMenu.waitFor({ state: "hidden" });
    await by("composer-model").click();
    await modelMenu.waitFor();
    await available("qa").click();
    await modelMenu.waitFor({ state: "hidden" });
    const input = by("composer-input");
    await input.focus();
    await page.keyboard.insertText(
      "QA connected reasoning must not pretend it knows my current level.",
    );
    await by("send").click();
    await page.getByText(receipt, { exact: true }).waitFor();
    assert.equal(f.seen.length, 1);
    const unchanged = await readFile(cp, "utf8");
    await by("composer-reasoning").click();
    await reasoningMenu.getByText(/此会话没有报告当前档位/).waitFor();
    assert.equal(await choices().count(), 0);
    assert.doesNotMatch(
      await reasoningMenu.innerText(),
      /当前共享值|Synthetic Saved Only/,
    );
    await shot("04-connected-no-claimed-runtime-level");
    await page.keyboard.press("Escape");
    await reasoningMenu.waitFor({ state: "hidden" });
    assert.equal(await readFile(cp, "utf8"), unchanged);
    assert.equal(f.seen.length, 1);
    report(
      "A saved value without declared support can only reset to the service default; a connected session never mislabels stored settings as current reasoning",
    );
  }
  assert.deepEqual(f.errors, []);
  console.log(JSON.stringify({ mode: "packaged-native", cases }));
} catch (e) {
  if (page) {
    console.error(
      "UI",
      await page
        .locator("body")
        .innerText()
        .catch(() => ""),
    );
    await page
      .screenshot({ path: path.join(output, "failure.png") })
      .catch(() => {});
  }
  throw e;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
