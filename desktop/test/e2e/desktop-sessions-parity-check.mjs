// Real isolated Electron + production Rust catalog/settings + loopback fixture.
// No user clipboard, user history, account or provider network is accessed.
import assert from "node:assert/strict";
import { _electron } from "playwright-core";
import { createRequire } from "node:module";
import { promisify } from "node:util";
import { execFile, execFileSync, spawnSync } from "node:child_process";
import { mkdir, cp, readFile, writeFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";
const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../..", import.meta.url));
const cli = process.argv[process.argv.indexOf("--cli") + 1];
assert(path.isAbsolute(cli));
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR || ""));
const f = await newFixture(),
  stage = path.join(f.root, "app");
const out = path.resolve(process.env.CBA_QA_TMPDIR, "d-evidence");
await mkdir(out, { recursive: true });
const langPath = path.join(f.home, ".cba", "settings.json");
await writeFile(
  langPath,
  JSON.stringify({ schema_version: 1, ui: { language: "zh-Hans" } }),
);
const query = (q) =>
  JSON.parse(
    execFileSync(cli, ["desktop-data"], {
      env: f.env,
      input: JSON.stringify(q),
      encoding: "utf8",
    }),
  );
const run = promisify(execFile);
const cliSeed = async (repo, text) =>
  JSON.parse(
    (
      await run(
        "python3",
        [path.join(root, "test/e2e/cli-lifecycle-pty.py"), cli, repo, text],
        {
          env: { ...f.env, QA_TUI_INPUT_SETTLE_SECONDS: "1.2" },
          cwd: repo,
          encoding: "utf8",
          timeout: 30000,
        },
      )
    ).stdout,
  ).threadId;
let app,
  page,
  acceptDelete = false;
const errors = [];
let confirmations;
const mark = (s) => console.log("PASS", s);
async function launch() {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [stage, "--user-data-dir=" + f.userData],
    env: f.env,
    cwd: f.repo,
    timeout: 25000,
  });
  page = await app.firstWindow({ timeout: 18000 });
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await page.waitForFunction(() => !!window.cba);
  confirmations = await observeConfirmations(app, {
    accept: () => acceptDelete,
  });
}
async function settings(tab = "general") {
  await page.locator(".nav-meta-actions button").count();
  await page
    .getByRole("button", { name: /^(设置|Settings|設定)$/, exact: true })
    .click();
  await page.locator(`[aria-controls="cba-settings-panel-${tab}"]`).click();
}
async function screenshot(name) {
  await page.screenshot({ path: path.join(out, name + ".png") });
}
async function paste(raw) {
  await page.getByTestId("composer-input").focus();
  await page.evaluate((raw) => {
    const el = document.querySelector('[data-testid="composer-input"]');
    const d = new DataTransfer();
    d.setData("text/plain", raw);
    el.dispatchEvent(
      new ClipboardEvent("paste", {
        clipboardData: d,
        bubbles: true,
        cancelable: true,
      }),
    );
    document.execCommand("insertText", false, raw.replace(/\r\n?/g, "\n"));
  }, raw);
}
try {
  for (const dir of ["dist", "assets", "package.json"])
    await cp(path.join(root, dir), path.join(stage, dir), { recursive: true });
  await mkdir(path.join(stage, "resources/bin"), { recursive: true });
  await cp(cli, path.join(stage, "resources/bin/codebase-agent"));
  const rawQuery = (q, env = f.env) =>
    JSON.parse(
      spawnSync(cli, ["desktop-data"], {
        env,
        input: JSON.stringify(q),
        encoding: "utf8",
      }).stdout,
    );
  const originalSettings = await readFile(langPath, "utf8");
  const stale = query({ op: "language" });
  query({ op: "language", preference: "en", version: stale.version });
  assert.equal(
    rawQuery({ op: "language", preference: "zh-Hant", version: stale.version })
      .error.code,
    "version_conflict",
  );
  assert.equal(query({ op: "language" }).preference, "en");
  for (const invalid of [
    "broken",
    JSON.stringify({ schema_version: 999, ui: { language: "en" } }),
  ]) {
    await writeFile(langPath, invalid);
    assert.equal(
      rawQuery({ op: "language" }).error.code,
      "language_settings_unavailable",
    );
    assert.equal(
      rawQuery({
        op: "language",
        preference: "zh-Hans",
        version: stale.version,
      }).error.code,
      "language_settings_unavailable",
    );
    assert.equal(await readFile(langPath, "utf8"), invalid);
  }
  await writeFile(langPath, originalSettings);
  const env = { ...f.env, CODEBASE_AGENT_LANG: "en" };
  const envState = rawQuery({ op: "language" }, env);
  assert.equal(envState.locale, "en");
  const immediate = rawQuery(
    { op: "language", preference: "zh-Hant", version: envState.version },
    env,
  );
  assert.equal(immediate.locale, "zh-Hant");
  assert.equal(immediate.source, "Selection");
  assert.equal(rawQuery({ op: "language" }, env).locale, "en");
  assert.equal(query({ op: "language" }).preference, "zh-Hant");
  await writeFile(langPath, originalSettings);
  mark(
    "shared language CAS, damaged/future protection, explicit session selection and cold environment precedence",
  );
  const original = "Original search needle D not in renamed title";
  const a = await cliSeed(f.repo, original),
    b = await cliSeed(f.worktree, "Other project original D");
  query({ op: "rename", repo: f.repo, id: a, title: "Renamed D" });
  const lang = query({ op: "language" });
  assert.equal(lang.locale, "zh-Hans");
  assert.equal(lang.preference, "zh-Hans");
  assert.equal(
    query({ op: "search", repo: f.repo, query: "Original search needle D" })
      .threads[0].id,
    a,
  );
  assert.equal(
    query({ op: "search", repo: f.worktree, query: "Original search needle D" })
      .threads.length,
    0,
  );
  mark("original prompt + custom title keep exact project identity");
  await launch();
  await page.keyboard.press("Meta+k");
  await page
    .getByLabel("标题或最初提问", { exact: true })
    .fill("Original search needle D");
  await page
    .getByTestId("session-search-results")
    .getByText("Renamed D", { exact: true })
    .waitFor();
  await screenshot("01-original-prompt-search");
  await page.keyboard.press("Escape");
  // Native archive presentation, irreversible action via main-owned confirmation.
  const projects = await page.evaluate(() => window.cba.projects());
  const p = projects.find((p) => p.path === f.repo);
  assert(p);
  await page.evaluate(({ p, a }) => window.cba.archiveThread(p, a), {
    p: p.id,
    a,
  });
  await settings();
  await page.getByTestId("settings-language").selectOption("en");
  await page.waitForFunction(() => document.documentElement.lang === "en");
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await page.getByTestId("settings-archive-project").selectOption(p.id);
  await page.getByTestId("settings-archive-delete").click();
  for (let i = 0; i < 60 && !confirmations.records().length; i++)
    await page.waitForTimeout(200);
  assert.equal(confirmations.records().length, 1);
  assert.equal(
    confirmations.records()[0].message,
    "Permanently delete this archived conversation?",
  );
  assert.deepEqual(confirmations.records()[0].buttons, [
    "Cancel",
    "Delete permanently",
  ]);
  assert(confirmations.records()[0].detail.includes(a));

  assert.equal(
    query({ op: "list", repo: f.repo, archived: true }).threads[0].id,
    a,
  );
  mark("cancel permanent deletion leaves archived record intact");
  await page.getByTestId("settings-archive-restore").click();
  await page
    .getByTestId("settings-archive-delete")
    .waitFor({ state: "hidden" });
  assert.equal(query({ op: "list", repo: f.repo }).threads[0].id, a);
  mark("restore still works and no permanent action on active list");
  await page.evaluate(({ p, a }) => window.cba.archiveThread(p, a), {
    p: p.id,
    a,
  });
  await page.getByTestId("settings-archive-project").selectOption("");
  await page.getByTestId("settings-archive-project").selectOption(p.id);
  acceptDelete = true;
  await page.getByTestId("settings-archive-delete").click();
  await page
    .getByTestId("settings-archive-delete")
    .waitFor({ state: "hidden" });
  assert.equal(
    query({ op: "list", repo: f.repo, archived: true }).threads.length,
    0,
  );
  assert(confirmations.records().length >= 2);
  mark("explicit confirmation permanently deletes only disposable archived ID");
  await page.locator('[aria-controls="cba-settings-panel-general"]').click();
  for (const [locale, heading] of [
    ["en", "General"],
    ["zh-Hant", "一般"],
    ["zh-Hans", "通用"],
  ]) {
    await page.getByTestId("settings-language").selectOption(locale);
    await page.getByRole("tab", { name: heading, exact: true }).waitFor();
    assert.equal(query({ op: "language" }).locale, locale);
    if (locale === "en")
      assert.equal(
        await page
          .getByTestId("settings-send-key")
          .locator("option:checked")
          .innerText(),
        "Send: Enter · Newline: Shift+Enter",
      );
    await screenshot("02-locale-" + locale);
  }
  // A different client edits shared preference while Settings remains open.
  const changed = query({ op: "language" });
  query({ op: "language", preference: "zh-Hant", version: changed.version });
  await page.getByTestId("settings-language").selectOption("en");
  await page.getByRole("alert").filter({ hasText: "保存失败" }).waitFor();
  assert.equal(query({ op: "language" }).preference, "zh-Hant");
  await page
    .getByRole("alert")
    .getByRole("button", { name: "重新读取" })
    .click();
  await page.waitForFunction(() => document.documentElement.lang === "zh-Hant");
  await page.getByTestId("settings-language").selectOption("en");
  await page.waitForFunction(() => document.documentElement.lang === "en");
  await app.close();
  app = undefined;
  await launch();
  await page.waitForFunction(() => document.documentElement.lang === "en");
  mark("shared TUI preference three languages + full Electron cold restart");
  await settings();
  await page.locator('[aria-controls="cba-settings-panel-shortcuts"]').click();
  await page.getByTestId("settings-shortcut-search").fill("Find conversations");
  await page.getByRole("rowheader", { name: /Find conversations/ }).waitFor();
  await screenshot("02-shortcuts-en");
  await page.locator('[aria-controls="cba-settings-panel-workspaces"]').click();
  await page.getByRole("heading", { name: "Registered folders" }).waitFor();
  await page.getByRole("heading", { name: "Configuration sources" }).waitFor();
  await screenshot("02-workspaces-en");
  await page.locator('[aria-controls="cba-settings-panel-general"]').click();
  await page.getByTestId("settings-language").selectOption("auto");
  await page.waitForFunction(
    (expected) => document.documentElement.lang === expected,
    query({ op: "language" }).locale,
  );
  assert.equal(query({ op: "language" }).preference, "auto");
  await page.getByTestId("settings-language").selectOption("en");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()
      .find((w) => !w.isDestroyed() && !w.getParentWindow())
      .setContentSize(680, 720),
  );
  await page.waitForTimeout(100);
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  await screenshot("02-locale-narrow");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()
      .find((w) => !w.isDestroyed() && !w.getParentWindow())
      .setContentSize(1264, 860),
  );
  await page.getByTestId("settings-language").selectOption("zh-Hans");
  await page.getByTestId("settings-back").click();
  const other = projects.find((p) => p.path === f.worktree);
  assert(other);
  await page.getByTestId("project-" + other.id).click();
  await page
    .getByRole("button", { name: "新建对话", exact: true })
    .first()
    .click();
  const input = page.getByTestId("composer-input"),
    fragment = "Line one\r\nLine two\rLine three";
  await input.fill("");
  await paste(fragment);
  assert.equal(await input.inputValue(), fragment.replace(/\r\n?/g, "\n"));
  assert.equal(await page.getByTestId("composer-folded-paste").count(), 0);
  await input.press("Meta+z");
  assert.equal(await input.inputValue(), "");
  mark("native paste has no folding; CRLF/CR and native undo preserved");
  await input.fill("prefix [Pasted #1] suffix");
  await input.evaluate((el) => el.setSelectionRange(7, 7));
  const first = "a\nb\nc";
  await paste(first);
  let mixed = "prefix " + first + "[Pasted #1] suffix";
  assert.equal(await input.inputValue(), mixed);
  const second = "🙂".repeat(151);
  await input.evaluate((el) =>
    el.setSelectionRange(el.value.length, el.value.length),
  );
  await paste(second);
  mixed += second;
  assert.equal(await input.inputValue(), mixed);
  assert.equal(await page.getByTestId("composer-folded-paste").count(), 0);
  await input.press("Meta+z");
  assert.equal(await input.inputValue(), mixed.slice(0, -second.length));
  const retained = await input.inputValue();
  await settings();
  await page.getByTestId("settings-back").click();
  assert.equal(await input.inputValue(), retained);
  const beforeIME = f.seen.length;
  await input.dispatchEvent("compositionstart");
  await input.dispatchEvent("keydown", {
    key: "Enter",
    code: "Enter",
    isComposing: true,
    keyCode: 229,
    bubbles: true,
    cancelable: true,
  });
  await page.waitForTimeout(100);
  assert.equal(f.seen.length, beforeIME);
  await input.dispatchEvent("compositionend");
  assert.equal(await input.inputValue(), retained);
  mark(
    "raw mixed long paste preserves literal tokens, undo, settings return and controlled IME guard",
  );
  await input.fill("");
  const long = "D paste exact " + "🙂".repeat(160);
  await paste(long);
  await screenshot("03-native-long-paste");
  await input.press("Enter");
  await page.waitForFunction(
    () => document.querySelector('[data-testid="composer-input"]').value === "",
  );
  await page.waitForTimeout(1000);
  assert.equal(f.seen.filter((x) => x.user === long).length, 1);
  mark("native editor keyboard submits exact full Unicode text once");
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    JSON.stringify({
      evidence: out,
      realElectron: true,
      actualWindows: false,
      realProvider: false,
    }),
  );
} finally {
  if (app) await app.close();
  await f.clean();
}
