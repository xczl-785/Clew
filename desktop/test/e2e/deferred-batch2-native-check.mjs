// Real isolated Electron and production Rust management bridge; no paid model.
// CLEW_QA_TMPDIR=/absolute/scratch node test/e2e/deferred-batch2-native-check.mjs --cli /absolute/clew --artifacts /absolute/evidence
import assert from "node:assert/strict";
import {
  access,
  cp,
  mkdir,
  readFile,
  symlink,
  writeFile,
} from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const flag = (name) => process.argv[process.argv.indexOf(name) + 1];
const cli = flag("--cli"),
  artifacts = flag("--artifacts");
assert.equal(process.platform, "darwin");
assert(path.isAbsolute(cli ?? "") && path.isAbsolute(artifacts ?? ""));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const executionReplies = [];
const f = await newFixture({
  scriptTurn: ({ msgs, toolReply, emit }) => {
    const marker = msgs.findLast(
      (m) =>
        m.role === "user" &&
        typeof m.content === "string" &&
        m.content.startsWith("NATIVE_POLICY_"),
    )?.content;
    if (!marker) return false;
    if (toolReply) {
      executionReplies.push(msgs.at(-1));
      emit({ role: "assistant", content: marker + " complete" }, "stop");
    } else {
      // Both targets are created below inside this throwaway repository only.
      const target =
        marker === "NATIVE_POLICY_1" ? "native-cleanup-1" : "native-cleanup-2";
      emit(
        {
          role: "assistant",
          tool_calls: [
            {
              index: 0,
              id: marker,
              type: "function",
              function: {
                name: "run_command",
                arguments: JSON.stringify({ command: "rm -rf " + target }),
              },
            },
          ],
        },
        "tool_calls",
      );
    }
    return true;
  },
});
const stage = path.join(f.root, "desktop-app");
const checks = [],
  faults = [];
let app, page, confirmations;
const mark = (name) => {
  checks.push(name);
  console.log("PASS", name);
};
const shot = (name) =>
  page.screenshot({ path: path.join(artifacts, name + ".png") });
const readJson = async (file) => JSON.parse(await readFile(file, "utf8"));
async function settings(section) {
  const surface = page.getByTestId("settings-page");
  if (!(await surface.isVisible()))
    await page
      .getByRole("navigation", { name: "项目与会话" })
      .getByRole("button", { name: "设置", exact: true })
      .click();
  await surface
    .locator(`[aria-controls="cba-settings-panel-${section}"]`)
    .click();
  return surface;
}
try {
  await mkdir(artifacts, { recursive: true });
  await mkdir(path.join(stage, "resources/bin"), { recursive: true });
  await cp(path.join(desktop, "assets"), path.join(stage, "assets"), {
    recursive: true,
  });
  await cp(path.join(desktop, "dist"), path.join(stage, "dist"), {
    recursive: true,
  });
  await cp(
    path.join(desktop, "package.json"),
    path.join(stage, "package.json"),
  );
  await symlink(
    path.join(desktop, "node_modules"),
    path.join(stage, "node_modules"),
    "dir",
  );
  await symlink(cli, path.join(stage, "resources/bin/clew"));
  // Keep startup diagnostics observable without a blocking native error dialog.
  const pkg = await readJson(path.join(stage, "package.json"));
  pkg.main = "qa-bootstrap.cjs";
  await writeFile(path.join(stage, "package.json"), JSON.stringify(pkg));
  await writeFile(
    path.join(stage, "qa-bootstrap.cjs"),
    'require("electron").dialog.showErrorBox = (title, msg) => console.error("STARTUP_ERROR", title, msg);\nrequire("./dist/main.cjs");\n',
  );
  await mkdir(path.join(f.home, ".clew/rules"), { recursive: true });
  await writeFile(
    path.join(f.home, ".clew/rules/default.rules"),
    'prefix_rule(pattern=["git", "status"], decision="allow", justification="native fixture")\n',
  );
  await mkdir(path.join(f.repo, ".clew"), { recursive: true });
  const hookPath = path.join(f.repo, ".clew/hooks.json");
  await writeFile(hookPath, '{"hooks":{}}');
  await writeFile(path.join(f.home, ".clew/hooks.json"), '{"hooks":{}}');
  await writeFile(
    path.join(f.repo, "AGENTS.md"),
    "# Existing project rules\nKeep this original line.\n",
  );
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [stage, "--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 30000,
  });
  app
    .process()
    .stdout?.on("data", (x) => console.log("ELECTRON", x.toString()));
  app
    .process()
    .stderr?.on("data", (x) => console.error("ELECTRON", x.toString()));
  console.log("Electron launched");
  confirmations = await observeConfirmations(app, {
    accept: (record) =>
      record.detail.includes("--test-threads=1") &&
      record.detail.includes("AGENTS.md"),
  });
  page = await app.firstWindow({ timeout: 15000 });
  console.log("Main window ready");
  page.setDefaultTimeout(10000);
  page.on("pageerror", (e) => faults.push(e.message));
  await app.evaluate(({ dialog, BrowserWindow, nativeTheme }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1280, 900);
    nativeTheme.themeSource = "light";
  }, f.repo);
  await page.getByTestId("project-open").click();
  await page.getByTestId("composer-input").waitFor();
  await settings("permissions");
  const policy = page.getByTestId("command-policy-settings");
  const row = policy.getByTestId("command-policy-rule");
  await row.getByText("git status", { exact: true }).waitFor();
  const enabled = row.getByRole("switch", { name: "启用规则" });
  assert.equal(await enabled.getAttribute("aria-checked"), "true");
  await enabled.click();
  await page.waitForFunction(
    () =>
      document
        .querySelector('[data-testid="command-policy-rule"] [role="switch"]')
        ?.getAttribute("aria-checked") === "false",
  );
  assert.equal(
    (await readJson(path.join(f.home, ".clew/rules/management.json"))).disabled
      .length,
    1,
  );
  await enabled.click();
  await page.waitForFunction(
    () =>
      document
        .querySelector('[data-testid="command-policy-rule"] [role="switch"]')
        ?.getAttribute("aria-checked") === "true",
  );
  await shot("rules-light");
  await row.getByRole("button", { name: "撤销", exact: true }).click();
  await row.getByRole("button", { name: "确认撤销", exact: true }).click();
  await policy.getByText("尚无显式规则。", { exact: false }).waitFor();
  assert.equal(
    (await readJson(path.join(f.home, ".clew/rules/management.json"))).revoked
      .length,
    1,
  );
  mark("real rules bridge: list, disable, enable and revoke persisted");
  await policy.getByLabel("规则文件名（.rules）").fill("native.rules");
  await policy
    .getByRole("button", { name: "打开 / 新建", exact: true })
    .click();
  const sourceEditor = policy.getByRole("textbox", {
    name: "规则原文",
    exact: true,
  });
  const authored =
    'prefix_rule(pattern=["git", "reset", "--hard"], decision="forbidden")\n';
  await sourceEditor.fill(authored);
  await policy
    .getByRole("button", { name: "保存规则文件", exact: true })
    .click();
  await policy.getByText("git reset --hard", { exact: true }).waitFor();
  assert.equal(
    await readFile(path.join(f.home, ".clew/rules/native.rules"), "utf8"),
    authored,
  );
  await policy
    .getByRole("button", { name: "native.rules", exact: true })
    .click();
  await sourceEditor.fill("prefix_rule(");
  await policy
    .getByRole("button", { name: "保存规则文件", exact: true })
    .click();
  await policy.getByRole("alert").waitFor();
  assert.equal(await sourceEditor.inputValue(), "prefix_rule(");
  assert.equal(
    await readFile(path.join(f.home, ".clew/rules/native.rules"), "utf8"),
    authored,
  );
  await sourceEditor.fill(authored.replace('"forbidden"', '"prompt"'));
  await policy
    .getByRole("button", { name: "保存规则文件", exact: true })
    .click();
  await sourceEditor.waitFor({ state: "detached" });
  assert(
    (
      await readFile(path.join(f.home, ".clew/rules/native.rules"), "utf8")
    ).includes('"prompt"'),
  );
  await shot("rules-native-editor");

  mark(
    "real source editor: create and edit arbitrary prefix decisions; malformed save keeps disk and draft",
  );

  await settings("hooks");
  const projectHooks = page
    .getByText("project", { exact: true })
    .locator("../..");
  await projectHooks.getByText("待确认", { exact: true }).waitFor();
  await projectHooks.getByRole("button", { name: "审核并信任" }).click();
  await projectHooks.getByRole("button", { name: "确认信任此内容" }).click();
  await projectHooks.getByText("已信任", { exact: true }).waitFor();
  const hookState = await readJson(path.join(f.home, ".clew/hooks-state.json"));
  assert(Object.values(hookState.sources).some((s) => s.trusted_hash));
  await writeFile(hookPath, '{"hooks":{},"stopHookMaxRetries":6}');
  await page
    .getByTestId("settings-page")
    .getByRole("button", { name: "刷新", exact: true })
    .click();
  await projectHooks.getByText("待确认", { exact: true }).waitFor();
  await shot("hooks-changed-hash");
  mark("real Hooks bridge: exact-content trust and changed hash invalidation");

  await settings("memory");
  const memory = page.getByRole("region", { name: "工作区记忆", exact: true });
  const editor = memory.getByRole("textbox", { name: "编辑项目记忆" });
  await editor.waitFor();
  await editor.fill("# Work memory\nRun unit tests with --test-threads=1.\n");
  await memory.getByRole("button", { name: "保存", exact: true }).click();
  await memory
    .getByText("已保存；当前会话下一轮即生效。", { exact: true })
    .waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "AGENTS.md"), "utf8"),
    "# Existing project rules\nKeep this original line.\n",
  );
  await memory
    .getByRole("button", { name: "关闭自动记忆", exact: true })
    .click();
  await memory
    .getByRole("button", { name: "开启自动记忆", exact: true })
    .waitFor();
  await memory
    .getByRole("button", { name: "开启自动记忆", exact: true })
    .click();
  await memory
    .getByRole("button", { name: "预览沉淀到 AGENTS.md", exact: true })
    .click();
  await memory.getByRole("textbox", { name: "AGENTS.md 写入预览" }).waitFor();
  assert.equal(
    await readFile(path.join(f.repo, "AGENTS.md"), "utf8"),
    "# Existing project rules\nKeep this original line.\n",
  );
  await memory
    .getByRole("button", { name: "确认这份内容", exact: true })
    .click();
  await memory
    .getByText("已保留原有规则并写入项目 AGENTS.md。", { exact: true })
    .waitFor();
  assert.equal(confirmations.records().length, 1);
  const rules = await readFile(path.join(f.repo, "AGENTS.md"), "utf8");
  assert(
    rules.includes("Keep this original line.") &&
      rules.includes("--test-threads=1"),
  );
  await shot("memory-light");
  mark(
    "real memory bridge: save, toggle, explicit preview then confirmed append preserving original AGENTS",
  );
  await settings("display");
  await page
    .getByTestId("settings-page")
    .getByRole("button", { name: "深色", exact: true })
    .click();
  await page.waitForFunction(
    () => document.documentElement.dataset.theme === "dark",
  );
  await settings("memory");
  await shot("memory-dark");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(390, 844),
  );
  const narrowWidth = await page.evaluate(() => window.innerWidth);
  console.log("Actual native narrow width:", narrowWidth);
  assert(narrowWidth <= 700);
  await shot("memory-narrow");
  assert.deepEqual(faults, []);
  assert.equal(f.seen.length, 0, "management never contacts model");
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].setContentSize(1280, 900);
  });
  await settings("display");
  await page
    .getByTestId("settings-page")
    .getByRole("button", { name: "浅色", exact: true })
    .click();
  await page.waitForFunction(
    () => document.documentElement.dataset.theme === "light",
  );
  await page.getByTestId("settings-back").click();
  for (const name of ["native-cleanup-1", "native-cleanup-2"]) {
    await mkdir(path.join(f.repo, name));
    await writeFile(
      path.join(f.repo, name, "fixture.txt"),
      "Only isolated fixture data.\n",
    );
  }
  await page.getByTestId("composer-input").fill("NATIVE_POLICY_1");
  await page.getByTestId("send").click();
  await page.getByTestId("approve-persistent").waitFor();
  await shot("policy-persistent-approval");
  assert(
    (await page.getByTestId("persistent-prefix").innerText()).includes('"rm"'),
  );
  await page.getByTestId("approve-persistent").click();
  await page.getByText("NATIVE_POLICY_1 complete", { exact: true }).waitFor();
  await assert.rejects(access(path.join(f.repo, "native-cleanup-1")));
  assert(
    (
      await readFile(path.join(f.home, ".clew/rules/default.rules"), "utf8")
    ).includes('"-rf"'),
  );
  await page.getByTestId("composer-input").fill("NATIVE_POLICY_2");
  await page.getByTestId("send").click();
  await page.getByText("NATIVE_POLICY_2 complete", { exact: true }).waitFor();
  await assert.rejects(access(path.join(f.repo, "native-cleanup-2")));
  assert.equal(await page.getByTestId("approve-persistent").count(), 0);
  assert.equal(executionReplies.length, 2);
  mark(
    "real persistent approval: first isolated cleanup approved and saved, different tail executed without another prompt",
  );
  await writeFile(
    path.join(artifacts, "REPORT.json"),
    JSON.stringify(
      {
        checks,
        faults,
        realElectron: true,
        realRust: true,
        paidModel: false,
        platform: process.platform,
      },
      null,
      2,
    ),
  );
} catch (e) {
  if (page) await shot("failure").catch(() => {});
  console.error(e, { checks, faults });
  throw e;
} finally {
  if (app) {
    const child = app.process();
    await Promise.race([
      app.close().catch(() => {}),
      new Promise((r) => setTimeout(r, 5000)),
    ]);
    if (child.exitCode === null) child.kill("SIGKILL");
  }
  await f.clean();
}
