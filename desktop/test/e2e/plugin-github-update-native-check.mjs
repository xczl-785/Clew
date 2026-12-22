// Native Electron/main/renderer with controlled sidecar responses for GitHub
// package metadata. All unrelated queries go to the real local Rust binary.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { cp, mkdir, readFile, symlink, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
const binary = process.env.CLEW_QA_BIN;
assert.equal(process.platform, "darwin");
assert(path.isAbsolute(out ?? "") && path.isAbsolute(binary ?? ""));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
await mkdir(out, { recursive: true });

const fixture = await newFixture();
let app;
try {
  const staged = path.join(fixture.root, "desktop");
  const bin = path.join(staged, "resources", "bin");
  await mkdir(bin, { recursive: true });
  for (const file of ["package.json", "dist", "assets"])
    await cp(path.join(desktop, file), path.join(staged, file), {
      recursive: true,
    });
  await symlink(
    path.join(desktop, "node_modules"),
    path.join(staged, "node_modules"),
  );
  const trace = path.join(fixture.root, "queries.jsonl");
  const commit = "a".repeat(40);
  const nextCommit = "b".repeat(40);
  const originalDigest = "1".repeat(64);
  const nextDigest = "2".repeat(64);
  const version = "fixture-plugin-revision";
  const source = {
    kind: "github",
    repository: "https://github.com/fixture/demo",
    commit,
    reference: "release/one",
  };
  const demo = {
    id: "demo-plugin",
    name: "Demo plugin",
    description: "Synthetic update receipt.",
    digest: originalDigest,
    source: "external",
    origin: source,
    packageReady: true,
    installed: true,
    enabled: true,
    hasCredential: false,
    authKind: "none",
    status: "enabled",
    mcpStatus: "not_checked",
    skillStatus: "mounted",
    services: [],
    skills: [],
  };
  const packageData = {
    id: demo.id,
    name: demo.name,
    digest: nextDigest,
    source: { ...source, commit: nextCommit },
    services: [],
    skills: [],
  };
  const traceRows = async () =>
    (await readFile(trace, "utf8").catch(() => ""))
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line));
  await writeFile(
    path.join(bin, "clew"),
    `#!${process.execPath}
const { spawnSync } = require("node:child_process");
const { appendFileSync, readFileSync } = require("node:fs");
function forward(input) {
  const result = spawnSync(${JSON.stringify(binary)}, process.argv.slice(2), {
    input,
    stdio: [input === undefined ? "inherit" : "pipe", "inherit", "inherit"],
  });
  process.exit(result.status ?? 1);
}
if (process.argv[2] !== "desktop-data") forward();
const input = readFileSync(0);
const query = JSON.parse(input);
let response;
switch (query.op) {
  case "pluginsSettings":
    response = { version: ${JSON.stringify(version)}, items: [${JSON.stringify(demo)}] };
    break;
  case "pluginsExternalUpdateStatus":
    response = {version: query.version, items: [{id: "demo-plugin", commit: ${JSON.stringify(nextCommit)}, status: "available"}]};
    break;
  case "pluginsExternalPreview":
    response = {version: query.version, package: ${JSON.stringify(packageData)}};
    break;
  case "pluginsExternalInstall":
    response = {version: ${JSON.stringify(version + "-updated")}, items: [${JSON.stringify({ ...demo, digest: nextDigest, origin: { ...source, commit: nextCommit } })}]};
    break;
  default:
    forward(input);
}
appendFileSync(${JSON.stringify(trace)}, JSON.stringify(query) + "\\n");
console.log(JSON.stringify(response));
`,
    { mode: 0o755 },
  );

  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      staged,
      "--user-data-dir=" + fixture.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: staged,
    env: fixture.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(({ BrowserWindow, dialog }, folder) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [folder],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 900);
  }, fixture.repo);
  const confirmations = await observeConfirmations(app, { accept: () => true });
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await page
    .getByText(path.basename(fixture.repo), { exact: true })
    .first()
    .waitFor();
  assert.deepEqual(
    await traceRows(),
    [],
    "startup does not check or read plugin settings",
  );
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  const settings = by("settings-page");
  await settings.locator("#cba-settings-tab-display").click();
  assert.deepEqual(
    await traceRows(),
    [],
    "unrelated settings do not check GitHub",
  );
  const plugins = settings.locator("#cba-settings-tab-mcp");
  await plugins.click();
  const badge = by("plugin-update-demo-plugin");
  await badge.waitFor();
  assert.equal(await badge.innerText(), "有更新");
  await page.screenshot({ path: path.join(out, "01-update-badge.png") });
  await settings.locator("#cba-settings-tab-display").click();
  await plugins.click();
  await badge.waitFor();
  const reads = (await traceRows()).filter(
    ({ op }) => op === "pluginsExternalUpdateStatus",
  );
  assert.deepEqual(reads, [
    { op: "pluginsExternalUpdateStatus", version, pluginIds: [demo.id] },
  ]);
  assert.equal(confirmations.records().length, 0);
  await badge.click();
  const confirm = by("extension-settings").getByRole("button", {
    name: "确认并更新",
    exact: true,
  });
  await confirm.waitFor();
  const beforeApply = await traceRows();
  assert.equal(beforeApply.at(-1).op, "pluginsExternalPreview");
  assert.equal(beforeApply.at(-1).source.reference, source.reference);
  assert(!beforeApply.some(({ op }) => op === "pluginsExternalInstall"));
  assert.equal(confirmations.records().length, 0);
  await page.screenshot({ path: path.join(out, "02-review-before-apply.png") });
  await confirm.click();
  await by("extension-settings")
    .getByText("插件已更新。", { exact: true })
    .waitFor();
  const installed = (await traceRows()).find(
    ({ op }) => op === "pluginsExternalInstall",
  );
  assert.equal(installed.source.reference, nextCommit);
  assert.equal(installed.trackedReference, source.reference);
  assert.equal(installed.expectedDigest, nextDigest);
  assert.equal(confirmations.records().length, 1);
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "receipt.txt"),
    "Native Electron: no startup or unrelated-settings GitHub checks; 1 check across reopen; badge opens the tracked-ref review; no apply before native confirmation; apply uses reviewed SHA/digest/ref. Synthetic GitHub sidecar operations only.\n",
  );
} finally {
  await app?.close().catch(() => {});
  await fixture.clean();
}
