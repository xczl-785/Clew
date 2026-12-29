// True Mac Electron + native Rust proof via npm run dev in an independent clone.
// No credential store, real configuration, workspace, service, or user process.
// CLEW_QA_DEV_ROOT=$PWD CLEW_QA_TMPDIR=... CLEW_QA_NPM="$(command -v npm)" \
//   node desktop/test/e2e/mcp-settings-dev.mjs ARTIFACTS ISOLATED_CARGO_HOME TOOLCHAIN_BIN
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { observeConfirmations } from "./confirmation.mjs";
import { spawnSync } from "node:child_process";
import {
  access,
  chmod,
  mkdir,
  readFile,
  readdir,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { setTimeout as pause } from "node:timers/promises";
import { _electron } from "playwright-core";
import {
  invokeQuestion,
  newMcpDesktopFixture,
  rejectQuestion,
  rejectedResult,
  toolResult,
} from "./mcp-fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const [artifacts, cargoHome, toolchain] = process.argv.slice(2);
const npm = process.env.CLEW_QA_NPM;
const buildTemp = process.env.CLEW_QA_BUILD_TMPDIR;
// Explicitly opt in only when the caller has built the current checkout and
// staged its matching CLI. Default remains the full npm dev build.
const existingArtifacts = process.env.CLEW_QA_EXISTING_ARTIFACTS === "1";
for (const value of [
  artifacts,
  cargoHome,
  toolchain,
  npm,
  process.env.CLEW_QA_TMPDIR,
])
  assert(
    path.isAbsolute(value ?? ""),
    "an explicit isolated absolute path is required",
  );
assert.equal(process.platform, "darwin");
assert.equal(path.dirname(desktop), process.env.CLEW_QA_DEV_ROOT);
if (buildTemp) {
  assert(path.isAbsolute(buildTemp));
  const base = path.dirname(process.env.CLEW_QA_TMPDIR);
  assert(!path.relative(base, buildTemp).startsWith(".."));
  assert.notEqual(base, buildTemp);
}
await mkdir(artifacts, { recursive: true });
const f = await newMcpDesktopFixture();
let app, page;
const faults = [];
const checks = [];
const mark = (name, detail = {}) => {
  checks.push({ name, ...detail });
  console.log("PASS", name, JSON.stringify(detail));
};
async function eventually(probe, expectation, ms = 10000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    if (await probe()) return;
    await pause(35);
  }
  throw Error(expectation);
}
function cli(args) {
  const run = spawnSync(
    path.join(desktop, "resources/bin/clew"),
    ["mcp", "--config", f.configPath, "--repo", f.repo, ...args],
    { cwd: f.repo, env: f.env, timeout: 12000, encoding: "utf8" },
  );
  assert.equal(run.status, 0, run.stderr);
  return run.stdout;
}
function savedServers() {
  return JSON.parse(cli(["list", "--json"])).servers;
}
async function history() {
  const dir = path.join(f.home, ".clew", "threads");
  let data = "";
  for (const d of await readdir(dir, { withFileTypes: true })) {
    if (!d.isDirectory()) continue;
    const shard = path.join(dir, d.name);
    for (const entry of await readdir(shard)) {
      if (!entry.endsWith(".jsonl")) continue;
      data += await readFile(path.join(shard, entry), "utf8");
    }
  }
  return data;
}

try {
  const fixtureBinDirectory = path.join(f.root, "fixture-tools");
  await mkdir(fixtureBinDirectory);
  const fixtureBin = path.join(fixtureBinDirectory, "stdio-peer");
  const privateArgv = "PRIVATE_FIXTURE_ARGV_f8dc";
  const fixtureBuild = spawnSync(
    path.join(toolchain, "rustc"),
    [
      "--edition=2024",
      "-o",
      fixtureBin,
      path.join(desktop, "..", "tests/fixtures/mcp/stdio_peer.rs"),
    ],
    { cwd: f.root, env: f.env, encoding: "utf8", timeout: 45000 },
  );
  assert.equal(fixtureBuild.status, 0, fixtureBuild.stderr);
  const testConfig = JSON.parse(await readFile(f.configPath, "utf8"));
  testConfig.permissions.readonly.push(fixtureBinDirectory);
  await writeFile(f.configPath, JSON.stringify(testConfig));

  const shellQuote = (a) => "'" + a.replace(/'/g, "'\\''") + "'";
  const wrapper = path.join(f.root, "npm-dev");
  if (!existingArtifacts) {
    await writeFile(
      wrapper,
      "#!/bin/sh\nexec " + shellQuote(npm) + ' run dev -- "$@"\n',
    );
    await chmod(wrapper, 0o755);
  } else {
    await access(path.join(desktop, "dist", "main.cjs"));
    await access(path.join(desktop, "dist", "renderer", "index.html"));
    await access(path.join(desktop, "resources", "bin", "clew"));
    console.log(
      "Using explicitly supplied current checkout build (no build validation implied).",
    );
  }
  app = await _electron.launch({
    executablePath: existingArtifacts
      ? createRequire(import.meta.url)("electron")
      : wrapper,
    args: existingArtifacts
      ? [desktop, "--user-data-dir=" + f.userData]
      : ["--user-data-dir=" + f.userData],
    cwd: desktop,
    timeout: 240000,
    env: {
      ...f.env,
      TMPDIR: buildTemp ?? f.root,
      PATH: [
        toolchain,
        path.dirname(npm),
        path.dirname(process.execPath),
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
      ].join(path.delimiter),
      CARGO_HOME: cargoHome,
      CARGO_NET_OFFLINE: "true",
      npm_config_offline: "true",
      npm_config_cache: path.join(f.root, "npm-cache"),
      CI: "1",
    },
  });
  page = await app.firstWindow();
  page.on("pageerror", (event) => faults.push(event.message));
  page.setDefaultTimeout(9000);
  await app.evaluate(
    ({ app, dialog }, fixture) => {
      if (
        app.getPath("userData") !== fixture.userData ||
        process.env.HOME !== fixture.home
      )
        throw Error("MCP test must use its isolated userData and HOME");
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [fixture.repo],
      });
    },
    { repo: f.repo, userData: f.userData, home: f.home },
  );
  let allowCheck = false;
  const confirmation = await observeConfirmations(app, {
    accept: ({ message }) =>
      allowCheck && message === "启动本地 MCP 服务进行检查？",
  });
  const by = (key) => page.getByTestId(key);
  const settings = () => by("settings-page");
  const section = async (id) => {
    if (!(await settings().isVisible()))
      await page
        .getByRole("navigation", { name: "项目与会话" })
        .getByRole("button", { name: "设置", exact: true })
        .click();
    await settings()
      .locator(`[aria-controls="cba-settings-panel-${id}"]`)
      .click();
    if (id === "mcp")
      await by("extension-settings")
        .getByRole("tab", { name: "MCP 服务", exact: true })
        .click();
  };
  const shot = async (name) =>
    await page.screenshot({
      path: path.join(artifacts, name + ".png"),
      animations: "disabled",
    });
  const size = async (w, h) => {
    await app.evaluate(
      ({ BrowserWindow }, dims) =>
        BrowserWindow.getAllWindows()[0].setContentSize(...dims),
      [w, h],
    );
    await page.waitForFunction(
      ([x, y]) => innerWidth === x && innerHeight === y,
      [w, h],
    );
  };
  const send = async (message) => {
    await by("composer-input").fill(message);
    await by("send").click();
  };
  const record = page.getByLabel("会话记录", { exact: true });

  await by("project-open").click();
  await page
    .getByText(path.basename(f.repo), { exact: true })
    .first()
    .waitFor();
  await size(1080, 760);
  await section("display");
  await settings().getByRole("button", { name: "浅色", exact: true }).click();
  await section("mcp");
  await by("mcp-add").waitFor();
  assert.deepEqual(savedServers(), []);
  assert.equal(f.counts.hello, 0);
  await shot("01-empty-wide-light");
  await by("mcp-add").click();
  await by("mcp-server-name").waitFor();
  assert(
    !(await by("mcp-save").isEnabled()),
    "empty STDIO draft must not present an active save",
  );
  await shot("02-add-stdio-wide-light");
  await page.keyboard.press("Escape");
  assert(
    await by("mcp-add").evaluate(
      (element) => document.activeElement === element,
    ),
  );
  await by("mcp-add").click();
  await by("mcp-server-name").fill("desktop-qa");
  await by("mcp-type-http").click();
  await by("mcp-http-url").fill(f.origin + "/mcp");
  await shot("03-add-http-wide-light");
  await by("mcp-save").click();
  const row = by("mcp-server-desktop-qa");
  await row.waitFor();
  assert.equal(f.counts.hello, 0);
  assert.equal(savedServers()[0].enabled, true);
  assert.deepEqual(savedServers()[0].deniedTools, []);
  assert.deepEqual(savedServers()[0].enabledTools, []);
  mark(
    "isolated Dev and in-pane settings editor; HTTP add enables default tool discovery without opening a connection",
  );

  await row.getByTestId("mcp-details").click();
  f.failNextCheck();
  await by("mcp-check").click();
  await by("mcp-check-result").getByText("上次检查未通过。").waitFor();
  assert.equal(f.counts.hello, 1);
  assert.equal(f.counts.call, 0);
  assert.equal(f.counts.delete, 0);
  assert(
    !(await by("mcp-editor").innerText()).includes(
      "private-fixture-probe-detail",
    ),
  );
  assert.deepEqual(savedServers()[0].deniedTools, []);
  await by("mcp-check").click();
  await by("mcp-tool-numbered_receipt").waitFor();
  if (process.env.CLEW_QA_RESOURCE_SETTINGS === "1") {
    const noCapability = by("mcp-resource-capability");
    await noCapability.waitFor();
    assert.match(await noCapability.innerText(), /未声明.*资源/);
  }
  assert.equal(f.counts.hello, 2);
  assert.equal(f.counts.call, 0);
  assert.equal(f.counts.delete, 1);
  const receiptTool = by("mcp-tool-numbered_receipt");
  assert.equal(await receiptTool.isChecked(), true);
  await receiptTool.uncheck();
  await by("mcp-save-tools").click();
  await eventually(
    () => savedServers()[0].deniedTools.includes("numbered_receipt"),
    "GUI didn't persist the tool exclusion",
  );
  await row.getByTestId("mcp-details").click();
  assert.equal(await receiptTool.isChecked(), false);
  await receiptTool.check();
  await by("mcp-save-tools").click();
  await eventually(
    () => savedServers()[0].deniedTools.length === 0,
    "GUI didn't save removing the tool exclusion",
  );
  assert.equal(savedServers()[0].enabled, true);
  assert.equal(f.counts.hello, 2);
  mark(
    "failed discovery stays retryable and private; available tool is on without a grant edit, individual exclusion and re-enable share the CLI config",
  );

  await row.getByTestId("mcp-details").click();
  const releaseList = f.holdNextList();
  try {
    await by("mcp-check").click();
    await eventually(
      () => f.counts.list === 2,
      "second actual catalog request didn't arrive",
    );
    cli(["add", "live-cli-qa", "--url", f.origin + "/other"]);
    cli(["disable", "live-cli-qa"]);
  } finally {
    releaseList();
  }
  await by("mcp-server-live-cli-qa").waitFor();
  assert.equal(await by("mcp-check-result").count(), 0);
  assert.equal(f.counts.call, 0);
  await eventually(
    () => f.counts.delete === 2,
    "stale diagnostic connection wasn't closed",
  );
  assert.deepEqual(
    savedServers().map((r) => [r.id, r.enabled]),
    [
      ["desktop-qa", true],
      ["live-cli-qa", false],
    ],
  );
  mark(
    "external CLI save invalidates in-flight GUI check and is re-read without clobber/retry",
  );

  await section("display");
  await settings().getByRole("button", { name: "深色", exact: true }).click();
  await section("mcp");
  await shot("04-saved-wide-dark");
  await size(680, 600);
  await shot("05-saved-narrow-dark");
  assert(
    await settings().evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
  );
  await by("settings-back").click();
  await settings().waitFor({ state: "hidden" });
  await size(1080, 760);
  const toggle = page.getByRole("button", { name: "切换侧栏", exact: true });
  if ((await toggle.getAttribute("aria-expanded")) === "false")
    await toggle.click();

  await by("new-thread").first().click();
  await send(invokeQuestion);
  await by("approve-once").waitFor();
  const card = page.getByRole("group", { name: "待审批的操作" });
  assert.match(await card.innerText(), /desktop-qa/);
  assert.match(await card.innerText(), /numbered_receipt/);
  assert.equal(f.counts.call, 0);
  await shot("06-real-approval");
  await by("approve-once").click();
  await record
    .getByText("QA received: " + toolResult, { exact: true })
    .waitFor();
  assert.equal(f.counts.call, 1);
  await send(rejectQuestion);
  await by("approve-deny").waitFor();
  await by("approve-deny").click();
  await record.getByText(rejectedResult, { exact: true }).waitFor();
  assert.equal(f.counts.call, 1);
  await eventually(
    () => releaseState(page, "ready").isVisible(),
    "turn did not finish",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await eventually(
    () => f.counts.delete === 3,
    "real application session did not finish MCP cleanup",
  );
  const durable = await history();
  assert.match(durable, RegExp(toolResult));
  assert.match(durable, /qa-allowed-mcp-call/);
  assert.doesNotMatch(durable, /qa-synthetic-private-mcp-session/);
  await section("mcp");
  await by("mcp-add").click();
  await by("mcp-server-name").fill("desktop-stdio");
  await by("mcp-stdio-command").fill(fixtureBin);
  for (const [index, argument] of ["normal", "none", privateArgv].entries()) {
    await by("mcp-editor")
      .getByRole("button", { name: "添加参数", exact: true })
      .click();
    await by("mcp-editor")
      .getByLabel("参数 " + (index + 1), { exact: true })
      .fill(argument);
  }
  await by("mcp-save").click();
  const stdio = by("mcp-server-desktop-stdio");
  await stdio.waitFor();
  await stdio.getByTestId("mcp-details").click();
  const peerLog = path.join(f.repo, "mcp-stdio-fixture.jsonl");
  const peerStarted = async () =>
    access(peerLog).then(
      () => true,
      () => false,
    );
  assert.equal(await peerStarted(), false);
  await by("mcp-check").click();
  await eventually(
    () => confirmation.records().length === 1,
    "no Clew confirmation requested",
  );
  await eventually(
    () => by("mcp-check").isEnabled(),
    "check dialog did not resolve",
  );
  assert.equal(await peerStarted(), false);
  allowCheck = true;
  await by("mcp-check").click();
  await by("mcp-tool-lookup").waitFor();
  const asks = confirmation.records();
  assert.equal(asks.length, 2);
  assert(
    asks.every(
      (ask) =>
        ask.defaultId === 0 &&
        ask.cancelId === 0 &&
        ask.detail.includes("desktop-stdio"),
    ),
  );
  const peerRecords = (await readFile(peerLog, "utf8"))
    .trimEnd()
    .split("\n")
    .map(JSON.parse);
  const processes = peerRecords.filter(
    (entry) => entry.fact === "start" || entry.fact === "worker",
  );
  assert.equal(processes.length, 2);
  assert.equal(processes[0].group, processes[1].group);
  assert.deepEqual(
    peerRecords
      .filter((entry) => entry.fact === "rpc")
      .map((entry) => entry.request.method),
    ["initialize", "notifications/initialized", "tools/list"],
  );
  for (const { pid } of processes) {
    assert(
      !spawnSync("/bin/ps", ["-o", "pid=", "-p", String(pid)], {
        encoding: "utf8",
      }).stdout.trim(),
      "checked process group member alive",
    );
  }
  assert(!(await by("mcp-editor").innerText()).includes(privateArgv));
  assert.equal(
    savedServers().find((server) => server.id === "desktop-stdio").enabled,
    false,
  );
  await shot("07-managed-stdio-checked");
  const configBeforeCancel = await readFile(f.configPath, "utf8");
  await by("mcp-replace").click();
  await by("mcp-stdio-command").fill(fixtureBin);
  await page.keyboard.press("Escape");
  await eventually(
    async () =>
      (await by("mcp-replace").isVisible()) &&
      by("mcp-replace").evaluate((node) => document.activeElement === node),
    "returning from the replacement form did not restore focus",
  );
  assert.equal(await readFile(f.configPath, "utf8"), configBeforeCancel);
  mark(
    "real GUI STDIO save and native confirmation request, Cancel zero launch, affirmative check reaps actual group",
  );

  if (process.env.CLEW_QA_OAUTH_SETTINGS === "1") {
    // The first-save fence contains no protected record. This real isolated
    // configuration does not open the default macOS Keychain or a browser.
    const id = "oauth-layout-fixture";
    async function draft() {
      await by("mcp-add").click();
      await by("mcp-server-name").fill(id);
      await by("mcp-type-http").click();
      await by("mcp-http-url").fill("https://oauth-layout.example.invalid/mcp");
      const authentication = by("mcp-http-auth");
      const oauthOption = page.getByRole("option", {
        name: "OAuth",
        exact: true,
      });
      await authentication.click();
      await oauthOption.waitFor();
      await page.keyboard.press("Escape");
      await oauthOption.waitFor({ state: "hidden" });
      assert(await by("mcp-editor").isVisible());
      assert.equal(await by("mcp-server-name").inputValue(), id);
      await eventually(
        () =>
          authentication.evaluate((node) => node === document.activeElement),
        "closing the authentication menu lost focus",
      );
      await authentication.click();
      await oauthOption.click();
    }
    await by("mcp-back").click();
    await draft();
    await shot("08-oauth-http-unsubmitted");
    await page.keyboard.press("Escape");
    await by("mcp-add").waitFor();
    assert.equal(await readFile(f.configPath, "utf8"), configBeforeCancel);
    assert(!(await by("mcp-server-" + id).count()));
    const helloBefore = f.counts.hello;
    await draft();
    await by("mcp-save").click();
    const oauth = by("mcp-server-" + id);
    await oauth.waitFor();
    const saved = savedServers().find((entry) => entry.id === id);
    assert.equal(saved.transport, "streamable_http");
    assert.equal(saved.enabled, true);
    assert.deepEqual(saved.deniedTools, []);
    assert.equal(saved.authorization, "signedOut");
    await oauth.getByTestId("mcp-authenticate-" + id).waitFor();
    await shot("09-oauth-ready-to-auth");
    await oauth.getByTestId("mcp-details").click();
    await by("mcp-check").click();
    await by("mcp-check-result")
      .getByText("需要 OAuth 授权。", { exact: true })
      .waitFor();
    assert.equal(f.counts.hello, helloBefore);
    mark(
      "native OAuth HTTP settings saved enabled but still signed out; no authentication, browser or native vault invoked",
    );
  }
  if (process.env.CLEW_QA_RESOURCE_SETTINGS === "1") {
    const id = "resource-only-qa";
    const saved = () => savedServers().find((entry) => entry.id === id);
    await by("mcp-back").click();
    await by("mcp-add").click();
    await by("mcp-server-name").fill(id);
    await by("mcp-type-http").click();
    await by("mcp-http-url").fill(f.origin + "/mcp-resources");
    await by("mcp-save").click();
    const entry = by("mcp-server-" + id);
    const toggle = by("mcp-enabled-" + id);
    await entry.waitFor();
    assert.equal(saved().allowResources, false);
    assert.equal(saved().enabled, true);
    // Explicitly lock this fixture to resource-only mode; a new HTTP service
    // otherwise grants discovery by default.
    cli(["disable", id]);
    cli(["set-tools", id, "--clear"]);
    // An external CLI write is durable immediately. The MCP settings panel
    // reads the saved snapshot on entry (or on a CAS conflict), not by
    // polling the local configuration file. Re-enter it before checking UI.
    assert.equal(saved().enabled, false);
    assert.deepEqual(saved().enabledTools, []);
    assert.equal(saved().deniedTools, undefined);
    assert.equal(saved().allowResources, false);
    await section("display");
    await section("mcp");
    await eventually(
      async () => !(await toggle.isEnabled()),
      "resource-only policy was not read on settings re-entry",
    );
    assert.equal(saved().enabled, false);
    await entry.getByTestId("mcp-details").click();
    const grant = by("mcp-allow-resources");
    const capability = by("mcp-resource-capability");
    await grant.click();
    await eventually(
      () => saved()?.allowResources,
      "resource opt-in was not saved",
    );
    assert.equal(saved().enabled, false);
    assert.deepEqual(f.resources, { hello: 0, ready: 0, delete: 0 });
    assert(!(await capability.count()), "unprobed MCP cannot claim capability");

    f.failNextResourceCheck();
    await by("mcp-check").click();
    await by("mcp-check-result").getByText("上次检查未通过。").waitFor();
    assert(!(await capability.count()), "failed MCP check is unknown");
    assert(
      !(await by("mcp-editor").innerText()).includes(
        "resource-check-private-detail",
      ),
    );
    await by("mcp-check").click();
    await capability.waitFor();
    assert.match(await capability.innerText(), /声明.*资源/);
    assert.deepEqual(saved().enabledTools, []);
    assert.deepEqual(f.resources, { hello: 2, ready: 1, delete: 1 });
    await size(680, 600);
    await shot("10-resource-capability-narrow-dark");
    assert(
      await settings().evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
    );
    await size(1080, 760);

    await by("mcp-back").click();
    await toggle.click();
    await eventually(
      () => saved()?.enabled,
      "resource-only service did not enable",
    );
    assert.deepEqual(f.resources, { hello: 2, ready: 1, delete: 1 });
    await entry.getByTestId("mcp-details").click();
    assert(!(await grant.isEnabled()), "last active grant must require stop");
    await by("mcp-back").click();
    await toggle.click();
    await eventually(
      () => saved()?.enabled === false,
      "resource-only service did not stop",
    );
    await entry.getByTestId("mcp-details").click();
    await grant.click();
    await eventually(
      () => saved()?.allowResources === false,
      "grant did not turn off while stopped",
    );
    assert.deepEqual(f.resources, { hello: 2, ready: 1, delete: 1 });
    mark(
      "native resource-only setup: default deny, passive grant, real capability, failure unknown, enable demand, stop before removing last grant",
      f.resources,
    );
  }
  assert.deepEqual(f.faults, []);
  assert.deepEqual(faults, []);
  mark(
    "native Ask allow/deny, one wire call, model sees real result, durable record, native close without replay",
    f.counts,
  );
} catch (error) {
  if (page)
    await page
      .screenshot({ path: path.join(artifacts, "failure.png") })
      .catch(() => {});
  throw error;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
await writeFile(
  path.join(artifacts, "receipt.json"),
  JSON.stringify({ checks, faults }, null, 2) + "\n",
);
