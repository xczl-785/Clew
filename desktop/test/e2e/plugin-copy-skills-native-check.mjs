// Exact native desktop entry, isolated built-in and local Skill fixtures.
// No browser auth, connection checks, process-wide shortcuts, or external service.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
const expected = process.env.CLEW_QA_EXPECTED_BINARY_SHA;
const preflight = process.env.CLEW_QA_PREFLIGHT === "1";
assert.equal(process.platform, "darwin");
assert.equal(process.env.CLEW_QA_BACKGROUND_WINDOW, "1");
assert(
  path.isAbsolute(out ?? "") &&
    path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
);
assert.match(expected ?? "", /^[a-f0-9]{64}$/);
const sha = async () =>
  createHash("sha256")
    .update(await readFile(path.join(desktop, "resources/bin/clew")))
    .digest("hex");
assert.equal(await sha(), expected);
await mkdir(out, { recursive: true });
const f = await newFixture();
let app;
try {
  const configFile = path.join(f.home, ".clew/config.json");
  const config = JSON.parse(await readFile(configFile, "utf8"));
  config.permissions.network = "deny";
  await writeFile(configFile, JSON.stringify(config));
  const install = async (dir, name, description) => {
    const folder = path.join(dir, name);
    await mkdir(folder, { recursive: true });
    await writeFile(
      path.join(folder, "SKILL.md"),
      `---\nname: ${name}\ndescription: ${description}\n---\n\nSynthetic acceptance fixture.\n`,
    );
  };
  await install(
    path.join(f.home, ".clew/skills"),
    "code-review-workflow",
    "审阅代码改动，检查边界条件、测试覆盖和错误反馈。先给出按影响排序的发现，再说明复现步骤和验证结果。对涉及数据迁移、网络权限或公开接口的改动，单独说明影响范围和回退方式，并区分已验证的现象与仍需人工确认的风险。",
  );
  await install(
    path.join(f.home, ".agents/skills"),
    "release-notes",
    "把本次确认的改动整理成简洁的版本说明。",
  );
  const bad = path.join(f.home, ".agents/skills", "invalid-fixture");
  await mkdir(bad, { recursive: true });
  await writeFile(
    path.join(bad, "SKILL.md"),
    "Synthetic malformed skill without front matter.\n",
  );

  const launcher = path.join(f.root, "hidden-electron.cjs");
  await writeFile(
    launcher,
    [
      'const {app,shell} = require("electron");',
      `app.setAppPath(${JSON.stringify(desktop)});`,
      'app.on("will-finish-launching",()=>app.setActivationPolicy("accessory"));',
      'app.on("browser-window-created",(_,win)=>{ win.show=()=>{}; win.webContents.setBackgroundThrottling(false); });',
      'shell.openExternal=async()=>{ throw new Error("QA forbids external browser"); };',
      `require(${JSON.stringify(path.join(desktop, "dist/main.cjs"))});`,
    ].join("\n"),
  );
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      launcher,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: desktop,
    env: f.env,
  });
  const page = await app.firstWindow();
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  page.setDefaultTimeout(10000);
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1220, 880);
  }, f.repo);
  const by = (id) => page.getByTestId(id);
  const area = by("extension-settings");
  const button = (name) => area.getByRole("button", { name, exact: true });
  const tab = (name) => area.getByRole("tab", { name, exact: true });
  const take = async (name) => {
    await page.mouse.move(10, 10);
    const state = await app.evaluate(({ BrowserWindow }) => {
      const win = BrowserWindow.getAllWindows()[0];
      return { focused: win.isFocused(), visible: win.isVisible() };
    });
    assert.deepEqual(state, { focused: false, visible: false });
    await by("settings-scroll").evaluate((node) => {
      node.scrollTop = 0;
    });
    await page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(resolve)),
        ),
    );
    await page.screenshot({
      path: path.join(out, name),
      animations: "disabled",
    });
  };
  await by("project-open").click();
  await page
    .getByText(path.basename(f.repo), { exact: true })
    .first()
    .waitFor();
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-display").click();
  await by("settings-page")
    .getByRole("button", { name: "浅色", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  const context7 = by("plugin-catalog-context7");
  await context7.waitFor();
  // Observed old behavior during test-first baseline: both assertions must fail.
  const failures = [];
  const verify = (ok, message) => {
    if (!ok) failures.push(message);
  };
  const manage = by("plugin-manage-menu");
  const workflow = async (name) => {
    await manage.click();
    await page.getByRole("menuitem", { name, exact: true }).click();
  };
  if (await manage.count()) {
    await manage.click();
    verify(
      (await page
        .getByRole("menuitem", { name: "导出配置", exact: true })
        .count()) === 1 &&
        (await page
          .getByRole("menuitem", { name: "导入配置", exact: true })
          .count()) === 1,
      "plugin menu still uses old import/export terminology",
    );
    await page.keyboard.press("Escape");
  } else {
    verify(
      (await button("导出配置").count()) === 1 &&
        (await button("导入配置").count()) === 1,
      "plugin toolbar still uses old import/export terminology",
    );
    verify(
      false,
      "plugin toolbar did not consolidate repeated actions into one menu",
    );
  }
  if (!preflight)
    verify(
      /无需配置.*(最新官方文档|官方文档).*代码示例/.test(
        (await context7
          .locator(".clew-plugin-list-description")
          .getAttribute("title")) ?? "",
      ),
      "Context7 description does not mention no setup and official documentation",
    );
  verify(
    !/期望状态/.test(await area.innerText()),
    "internal terminology still appears on the plugin list",
  );

  // Exercise the actual copy in both child panes, without opening a system file dialog.
  if (!failures.length) {
    for (const [action, title] of [
      ["导出配置", "导出插件配置"],
      ["导入配置", "导入插件配置"],
    ]) {
      await workflow(action);
      await area.getByRole("heading", { name: title, exact: true }).waitFor();
      assert(
        await area
          .getByText("配置文件不含密钥、令牌、本机路径或登录记录。", {
            exact: true,
          })
          .isVisible(),
      );
      await button("返回插件").click();
    }
  }

  await context7.click();
  await button("安装并启用").click();
  await button("停用插件").waitFor();
  await button("返回扩展与插件").click();
  if (!failures.length) {
    const catalog = area.locator(".clew-plugin-catalog");
    const catalogLayout = await catalog.evaluate((grid) => {
      const columnCount = getComputedStyle(grid)
        .gridTemplateColumns.trim()
        .split(/\s+/).length;
      const cards = [...grid.querySelectorAll(".clew-plugin-catalog-card")];
      const named = cards.find((node) =>
        node
          .querySelector("button")
          ?.getAttribute("aria-label")
          ?.includes("Google Workspace"),
      );
      const name = named?.querySelector("strong");
      return {
        columnCount,
        cardCount: cards.length,
        plusCount: grid.querySelectorAll(".clew-plugin-catalog-add").length,
        googleSingleLine:
          !!name &&
          getComputedStyle(name).whiteSpace === "nowrap" &&
          name.scrollWidth <= name.clientWidth,
      };
    });
    assert.deepEqual(catalogLayout, {
      columnCount: 2,
      cardCount: 4,
      plusCount: 3,
      googleSingleLine: true,
    });
    assert.doesNotMatch(await catalog.innerText(), /v1\.0\.0|1 MCP|查看插件/);
    const installed = area
      .locator(".clew-plugin-row")
      .filter({ has: context7 });
    assert.equal(await installed.getByRole("switch").count(), 0);
    assert.equal(await installed.locator(".clew-plugin-status-dot").count(), 0);
    const more = by("plugin-more-context7");
    assert(await more.isVisible());
    const centers = await installed.evaluate((row) => {
      const bounds = row.getBoundingClientRect();
      const action = row
        .querySelector(".clew-plugin-action-trigger")
        .getBoundingClientRect();
      return Math.abs(
        bounds.y + bounds.height / 2 - (action.y + action.height / 2),
      );
    });
    assert(centers <= 2, "installed menu trigger aligns to row center");
    if (!preflight) await take("01-Clew插件列表.png");
    await more.click();
    const menu = page.getByRole("menu", { name: /Context7/ });
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole("menuitem").allTextContents(), [
      "停用",
      "设置",
      "卸载",
    ]);
    assert.equal(await menu.getByRole("separator").count(), 1);
    assert(
      await menu
        .locator(".clew-plugin-menu-danger")
        .getByRole("menuitem", { name: "卸载", exact: true })
        .isVisible(),
    );
    if (!preflight) await take("02-Clew插件菜单.png");
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "hidden" });
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("data-testid") ===
        "plugin-more-context7",
    );
    assert(await more.evaluate((node) => node === document.activeElement));
    await more.press("ArrowDown");
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("role") === "menuitem" &&
        document.activeElement.textContent.includes("停用"),
    );
    assert(
      await menu
        .getByRole("menuitem", { name: "停用", exact: true })
        .evaluate((node) => node === document.activeElement),
    );
    await page.keyboard.press("ArrowDown");
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("role") === "menuitem" &&
        document.activeElement.textContent.includes("设置"),
    );
    assert(
      await menu
        .getByRole("menuitem", { name: "设置", exact: true })
        .evaluate((node) => node === document.activeElement),
    );
    await page.keyboard.press("Enter");
    await by("plugin-details")
      .getByRole("heading", { name: "Context7", exact: true })
      .waitFor();
    await button("返回扩展与插件").click();
    await more.click();
    await menu.getByRole("menuitem", { name: "停用", exact: true }).click();
    await area.getByText(/插件已停用/).waitFor();
    await more.click();
    await menu.getByRole("menuitem", { name: "启用", exact: true }).click();
    await area.getByText("插件已启用。", { exact: true }).waitFor();
    await more.click();
    await menu.getByRole("menuitem", { name: "卸载", exact: true }).click();
    await button("确认卸载").waitFor();
    await button("取消").click();
    await button("返回扩展与插件").click();
    assert.equal(await installed.count(), 1);
    const saved = JSON.parse(await readFile(configFile, "utf8"));
    assert.equal(saved.plugins.installed.context7.enabled, true);
  }
  await tab("技能").click();
  const skill = (name) =>
    area
      .getByRole("listitem")
      .filter({ has: page.getByText(name, { exact: true }) });
  const application = skill("code-review-workflow");
  await application.waitFor();
  const toggle = application.getByRole("switch");
  verify(
    await toggle.evaluate(
      (node) =>
        node.getAttribute("data-ui") === "switch" &&
        ["true", "false"].includes(node.getAttribute("aria-checked") ?? ""),
    ),
    "Skills uses a plain link rather than the standard toggle",
  );
  const group = application.locator(".clew-skill-tags");
  verify(
    (await group.count()) === 1,
    "Skills source and invocation still share an unstructured row",
  );
  const warning = area.getByText(/部分技能无法读取/);
  await warning.waitFor();
  if (!failures.length) {
    await group.getByText("应用", { exact: true }).waitFor();
    await group.getByText("允许自动使用", { exact: true }).waitFor();
    const managed = skill("context7-documentation").getByRole("button", {
      name: "管理插件",
      exact: true,
    });
    await managed.waitFor();
    assert.match(await managed.getAttribute("class"), /cba-settings-secondary/);
    const geometry = await application.evaluate((row) => {
      const sw = row.querySelector('[role="switch"]').getBoundingClientRect();
      const bounds = row.getBoundingClientRect();
      const tags = row.querySelector(".clew-skill-tags");
      const desc = row.querySelector(".cba-settings-row-description");
      const descCss = getComputedStyle(desc);
      return {
        tagGap: parseFloat(getComputedStyle(tags).gap),
        centerDelta: Math.abs(
          sw.y + sw.height / 2 - (bounds.y + bounds.height / 2),
        ),
        lines:
          desc.getBoundingClientRect().height / parseFloat(descCss.lineHeight),
      };
    });
    assert(
      geometry.tagGap >= 4 &&
        geometry.centerDelta <= 2 &&
        geometry.lines >= 1.9,
    );
    if (!preflight) await take("03-Clew技能分栏.png");
    await toggle.click();
    await application.getByRole("switch", { checked: false }).waitFor();
    await group.getByText("已禁用", { exact: true }).waitFor();
    await application.getByRole("switch", { checked: false }).click();
    await application.getByRole("switch", { checked: true }).waitFor();
    await group.getByText("允许自动使用", { exact: true }).waitFor();
    await managed.click();
    await by("plugin-details")
      .getByRole("heading", { name: "Context7", exact: true })
      .waitFor();
    await button("返回扩展与插件").click();
    assert(
      await tab("技能").evaluate(
        (node) => node.getAttribute("aria-selected") === "true",
      ),
    );
    await writeFile(
      path.join(out, "runtime-copy-skills.json"),
      JSON.stringify(
        {
          rustSidecarSha256: expected,
          realElectron: true,
          actualRust: true,
          hiddenAndUnfocused: true,
          catalogCopyVerified: !preflight,
          configVocabulary: true,
          skillsToggleRoundTrip: true,
          pluginLinkBack: true,
          geometry,
        },
        null,
        2,
      ) + "\n",
    );
  }
  assert.deepEqual(failures, []);
  assert.deepEqual(pageErrors, []);
  assert.equal(await sha(), expected);
  console.log(
    "PASS native plugin copy and full-page Skills layout; no external service accessed",
  );
} finally {
  await app?.close();
  await f.clean();
}
