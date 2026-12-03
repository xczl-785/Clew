// Isolated native macOS npm run dev + production Rust archive/restore.
// CBA_QA_DEV_ROOT=/absolute/CodebaseAgent CBA_QA_TMPDIR=/absolute/runs \
// CBA_QA_NPM=/absolute/npm node desktop/test/e2e/archive-current-dev.mjs \
//   /absolute/artifacts /absolute/isolated-cargo-home /absolute/toolchain/bin
// Add --expect-bug only when reproducing the unchanged pre-fix renderer.
import assert from "node:assert/strict";
import { chmod, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const [out, cargo, toolchain] = process.argv.slice(2);
const npm = process.env.CBA_QA_NPM;
const expectBug = process.argv.includes("--expect-bug");
assert.equal(process.platform, "darwin");
assert.equal(path.dirname(desktop), process.env.CBA_QA_DEV_ROOT);
for (const p of [out, cargo, toolchain, npm, process.env.CBA_QA_TMPDIR])
  assert(path.isAbsolute(p ?? ""));
await mkdir(out, { recursive: true });
const f = await newFixture();
let app, page;
const errors = [],
  checks = [];
const by = (id) => page.getByTestId(id);
const menu = (name) => page.getByRole("menuitem", { name, exact: true });
const mark = (name) => {
  checks.push(name);
  console.log("PASS", name);
};
const data = (q) => {
  const p = spawnSync(
    path.join(desktop, "resources/bin/codebase-agent"),
    ["desktop-data"],
    {
      env: f.env,
      cwd: f.repo,
      input: JSON.stringify(q),
      encoding: "utf8",
      timeout: 8000,
    },
  );
  assert.equal(p.status, 0, p.stderr);
  return JSON.parse(p.stdout);
};
async function history(id) {
  const root = path.join(f.home, ".cba/threads");
  for (const d of await readdir(root, { withFileTypes: true })) {
    if (!d.isDirectory()) continue;
    try {
      return await readFile(path.join(root, d.name, id + ".jsonl"));
    } catch (e) {
      if (e.code !== "ENOENT") throw e;
    }
  }
  throw Error("missing disposable history " + id);
}
try {
  const quote = (s) => "'" + s.replace(/'/g, "'\\''") + "'";
  const wrapper = path.join(f.root, "npm-dev");
  await writeFile(
    wrapper,
    "#!/bin/sh\nexec " + quote(npm) + ' run dev -- "$@"\n',
  );
  await chmod(wrapper, 0o755);
  app = await _electron.launch({
    executablePath: wrapper,
    args: ["--user-data-dir=" + f.userData],
    cwd: desktop,
    timeout: 240000,
    env: {
      ...f.env,
      PATH: [
        toolchain,
        path.dirname(npm),
        path.dirname(process.execPath),
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
      ].join(path.delimiter),
      CARGO_HOME: cargo,
      CARGO_NET_OFFLINE: "true",
      npm_config_offline: "true",
      npm_config_cache: path.join(f.root, "npm-cache"),
      CI: "1",
    },
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(({ dialog, BrowserWindow }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1180, 800);
  }, f.repo);
  await by("project-open").click();
  await page.waitForFunction(
    () =>
      document.querySelector('.nav-project-row[aria-current="true"]') &&
      !document.querySelector('[data-testid="new-thread"]')?.disabled,
  );
  await by("composer-input").fill("QA archive active thread");
  await by("send").click();
  await page
    .getByLabel("会话记录", { exact: true })
    .getByText(receipt, { exact: true })
    .waitFor();
  await page.waitForFunction(
    () => !document.querySelector('[data-testid="release-session"]')?.disabled,
  );
  const thread = data({ op: "list", repo: f.repo }).threads[0];
  assert(thread?.id);
  const projects = await page.evaluate(() => window.cba.projects());
  const project = projects.find((p) => p.path === f.repo);
  assert(project);
  await by("new-thread").click();
  await by("composer-input").fill(
    "QA project draft, separate from archived draft",
  );
  await by("thread-" + thread.id).click();
  await by("composer-input").fill("QA archived thread unsent draft");
  await page.screenshot({ path: path.join(out, "before-archive.png") });
  const before = await history(thread.id);
  await page.getByRole("button", { name: "整理当前会话", exact: true }).click();
  await menu("归档会话").click();
  await by("thread-" + thread.id).waitFor({ state: "hidden" });
  await page
    .getByText("会话已归档，可在「设置 → 已归档会话」中恢复。", { exact: true })
    .waitFor();
  assert.equal(
    data({ op: "list", repo: f.repo, archived: true }).threads[0].id,
    thread.id,
  );
  assert.deepEqual(
    await history(thread.id),
    before,
    "archive never rewrites transcript",
  );
  if (expectBug) {
    await by("archived-readonly").waitFor();
    assert.equal(await by("composer-input").isEnabled(), false);
    assert.equal(
      await by("composer-input").inputValue(),
      "QA archived thread unsent draft",
    );
    await page.screenshot({
      path: path.join(out, "reproduced-archived-still-open.png"),
    });
    mark(
      "reproduced: genuine archive succeeds but archived current pane stays open",
    );
  } else {
    await page.waitForFunction(
      () =>
        document.querySelector('[data-testid="composer-input"]')?.value ===
        "QA project draft, separate from archived draft",
    );
    assert.equal(await by("archived-readonly").count(), 0);
    assert.equal(await by("composer-input").isEnabled(), true);
    assert.equal(await page.getByText(receipt, { exact: true }).count(), 0);
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("data-testid") ===
        "composer-input",
    );
    await page.screenshot({
      path: path.join(out, "after-archive-project-draft.png"),
    });
    mark(
      "current archive exits to the same project's existing editable draft and focuses it",
    );
    await by("settings").click();
    await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
    await by("settings-archive-project").selectOption(project.id);
    await by("settings-archive-open").click();
    await by("archived-readonly").waitFor();
    assert.equal(
      await by("composer-input").inputValue(),
      "QA archived thread unsent draft",
    );
    await page
      .getByLabel("会话记录", { exact: true })
      .getByText(receipt, { exact: true })
      .waitFor();
    await page
      .getByRole("button", { name: "整理当前会话", exact: true })
      .click();
    await menu("恢复会话").click();
    await page.waitForFunction(
      () => !document.querySelector('[data-testid="composer-input"]')?.disabled,
    );
    assert.equal(
      await by("composer-input").inputValue(),
      "QA archived thread unsent draft",
    );
    assert.equal(data({ op: "list", repo: f.repo }).threads[0].id, thread.id);
    assert.deepEqual(await history(thread.id), before);
    mark(
      "archived draft/history retained; restore uses the original thread ID without sending",
    );
  }
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "result.json"),
    JSON.stringify(
      {
        passed: true,
        expectBug,
        checks,
        errors,
        historySha256: createHash("sha256").update(before).digest("hex"),
      },
      null,
      2,
    ),
  );
} catch (e) {
  await page
    ?.screenshot({ path: path.join(out, "failure.png") })
    .catch(() => {});
  throw e;
} finally {
  await app?.close();
  await f.clean();
}
