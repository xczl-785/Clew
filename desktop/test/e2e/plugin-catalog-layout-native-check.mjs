// Exact native desktop entry, isolated builtin and local plugin fixtures.
// No browser auth, connection checks, process-wide shortcuts, or external service.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
const out = process.argv[2];
const expected = process.env.CLEW_QA_EXPECTED_BINARY_SHA;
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
  const packages = [];
  for (const [id, description] of [
    ["workspace-notes", "Read and summarize local project documentation."],
    ["release-guide", "Prepare release notes from reviewed changes."],
  ]) {
    const dir = path.join(f.root, id);
    const skill = path.join(dir, "skills", id);
    await mkdir(skill, { recursive: true });
    await writeFile(
      path.join(dir, "plugin.json"),
      JSON.stringify({
        $schema: "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
        name: id,
        version: "1.0.0",
        description,
      }),
    );
    await writeFile(
      path.join(skill, "SKILL.md"),
      `---\nname: ${id}\ndescription: ${description}\n---\n\nSynthetic acceptance fixture.\n`,
    );
    packages.push(dir);
  }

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
  await app.evaluate(
    ({ BrowserWindow, dialog }, paths) => {
      const choices = [paths.repo, ...paths.packages];
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [choices.shift()],
      });
      BrowserWindow.getAllWindows()[0].setContentSize(1220, 880);
    },
    { repo: f.repo, packages },
  );
  const confirmations = await observeConfirmations(app, {
    accept: ({ message }) => message === "安装此外部插件？",
  });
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
  const grid = by("plugin-section-builtin").locator(".clew-plugin-catalog");
  await by("plugin-catalog-context7").waitFor();
  const row = (id) => area.locator(`[data-plugin-id="${id}"]`);
  const layout = async () =>
    grid.evaluate((node) => ({
      columns: getComputedStyle(node).gridTemplateColumns.split(/\s+/).length,
      cards: [...node.querySelectorAll("[data-plugin-id]")].map((card) => {
        const rect = card.getBoundingClientRect();
        const style = getComputedStyle(card);
        return {
          id: card.dataset.pluginId,
          x: rect.x,
          y: rect.y,
          width: rect.width,
          height: rect.height,
          border: style.borderWidth,
        };
      }),
    }));
  const initial = await layout();
  assert.equal(initial.columns, 2);
  assert.deepEqual(
    initial.cards.map((card) => card.id),
    ["context7", "github", "notion", "google-workspace"],
  );
  assert(initial.cards.every((card) => card.border === "0px"));
  assert.equal(await by("plugin-section-external").count(), 0);
  assert.equal(
    await area.getByRole("heading", { name: "已安装", exact: true }).count(),
    0,
  );
  assert.equal(await by("plugin-empty-installed").count(), 0);
  assert.equal(await grid.locator(".clew-plugin-catalog-add").count(), 4);
  await by("plugin-add-context7").click();
  await button("安装并启用").click();
  await button("停用插件").waitFor();
  await button("返回扩展与插件").click();
  assert.deepEqual(
    await layout(),
    initial,
    "install must not move any builtin row",
  );
  assert.equal(await grid.locator(".clew-plugin-catalog-add").count(), 3);
  assert.equal(
    await row("context7")
      .locator(
        ".clew-plugin-list-status, .clew-plugin-badge, .clew-plugin-status-dot",
      )
      .count(),
    0,
  );
  // Clear returned-row keyboard focus for the resting-state capture.
  await area.getByRole("heading", { name: "内置目录", exact: true }).click();
  await take("04-Clew内置原位布局.png");
  await by("plugin-more-context7").click();
  const menu = area.getByRole("menu", { name: /Context7/ });
  assert.deepEqual(await menu.getByRole("menuitem").allTextContents(), [
    "停用",
    "设置",
    "卸载",
  ]);
  await menu.getByRole("menuitem", { name: "停用", exact: true }).click();
  await row("context7").getByText("已停用", { exact: true }).waitFor();
  assert.deepEqual(
    await layout(),
    initial,
    "disabled label must not move grid positions",
  );
  await by("plugin-more-context7").click();
  await menu.getByRole("menuitem", { name: "启用", exact: true }).click();
  await area.getByText("插件已启用。", { exact: true }).waitFor();
  assert.equal(
    await row("context7").locator(".clew-plugin-list-status").count(),
    0,
  );
  await by("plugin-more-context7").click();
  await menu.getByRole("menuitem", { name: "卸载", exact: true }).click();
  await button("确认卸载").click();
  await by("plugin-add-context7").waitFor();
  assert.deepEqual(
    await layout(),
    initial,
    "uninstall receipt must not move catalog",
  );
  await by("plugin-add-context7").click();
  await button("安装并启用").click();
  await button("停用插件").waitFor();
  await button("返回扩展与插件").click();

  for (const id of ["workspace-notes", "release-guide"]) {
    await by("plugin-manage-menu").click();
    await by("plugin-workflow-install").click();
    await button("本地目录").click();
    await button("选择目录并预览").click();
    await by("external-install-preview").waitFor();
    await button("确认并安装").click();
    await by("external-plugin-detail").waitFor();
    await button("返回插件").click();
    await by("plugin-installed-" + id).waitFor();
  }
  assert.deepEqual(
    await layout(),
    initial,
    "external installs must leave builtin catalog fixed",
  );
  const external = by("plugin-section-external");
  assert.equal(await external.locator(".clew-plugin-row").count(), 2);
  assert.equal(
    await external
      .locator(".clew-plugin-catalog")
      .evaluate(
        (node) =>
          getComputedStyle(node).gridTemplateColumns.split(/\s+/).length,
      ),
    2,
  );
  assert.equal(
    await external.locator(".clew-plugin-action-trigger").count(),
    2,
  );
  assert.equal(
    await external
      .locator(".clew-plugin-list-status, .clew-plugin-badge")
      .count(),
    0,
  );
  await area.getByRole("heading", { name: "内置目录", exact: true }).click();
  await take("05-Clew外部插件双列.png");
  await button("已安装").click();
  const installed = by("plugin-section-installed");
  assert.equal(await installed.locator(".clew-plugin-row").count(), 3);
  assert.equal(await by("plugin-section-builtin").count(), 0);
  assert.equal(await external.count(), 0);
  assert.equal(await installed.locator(".clew-plugin-catalog-add").count(), 0);
  const search = area.getByRole("textbox", { name: "搜索插件", exact: true });
  await search.fill("release-guide");
  assert.equal(await installed.locator(".clew-plugin-row").count(), 1);
  await search.fill("not-an-installed-plugin");
  await by("plugin-empty-search").waitFor();
  await search.fill("");
  await button("全部").click();
  assert.deepEqual(await layout(), initial);
  // Theme is changed through the ordinary settings entry, not injected CSS.
  await by("settings-page").locator("#cba-settings-tab-display").click();
  await by("settings-page")
    .getByRole("button", { name: "深色", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  await take("06-Clew外部插件双列深色.png");
  // Responsive rows keep exactly two grid tracks: content plus trailing action.
  const narrowLayouts = [];
  for (const width of [780, 640]) {
    await app.evaluate(({ BrowserWindow }, width) => {
      const window = BrowserWindow.getAllWindows()[0];
      window.setMinimumSize(600, 600); // Exercise CSS below the usual desktop minimum.
      window.setContentSize(width, 880);
    }, width);
    await page.waitForFunction((width) => innerWidth === width, width);
    const baseline = await layout();
    const controls = await grid
      .locator(".clew-plugin-row")
      .evaluateAll((rows) =>
        rows.map((card) => {
          const rect = card.getBoundingClientRect();
          const action = card.lastElementChild.getBoundingClientRect();
          return {
            columns:
              getComputedStyle(card).gridTemplateColumns.split(/\s+/).length,
            rightInset: rect.right - action.right,
          };
        }),
      );
    assert(controls.every((row) => row.columns === 2));
    assert(
      controls.every((row) => row.rightInset >= 0 && row.rightInset <= 10),
    );
    await by("plugin-more-context7").click();
    await menu.getByRole("menuitem", { name: "停用", exact: true }).click();
    await row("context7").getByText("已停用", { exact: true }).waitFor();
    assert.deepEqual(
      await layout(),
      baseline,
      "narrow disabled status keeps geometry",
    );
    await by("plugin-more-context7").click();
    await menu.getByRole("menuitem", { name: "启用", exact: true }).click();
    await area.getByText("插件已启用。", { exact: true }).waitFor();
    assert.deepEqual(await layout(), baseline);
    narrowLayouts.push({ width, layout: baseline, controls });
  }
  assert.equal(confirmations.records().length, 2);
  assert.deepEqual(pageErrors, []);
  assert.equal(await sha(), expected);
  await writeFile(
    path.join(out, "runtime-catalog-layout.json"),
    JSON.stringify(
      {
        rustSidecarSha256: expected,
        realElectron: true,
        actualRust: true,
        hiddenAndUnfocused: true,
        builtinLayout: initial,
        installAndUninstallPositionsStable: true,
        nonNormalStatusOnly: true,
        externalColumns: 2,
        narrowLayouts,
        installedAggregatesBuiltinAndExternal: true,
        searchAndThemeVerified: true,
        fixtures: ["workspace-notes", "release-guide"],
        externalConnectionsMade: false,
      },
      null,
      2,
    ) + "\n",
  );
  console.log(
    "PASS native catalog fixed grid, external partition, lifecycle positions, filters and themes",
  );
} finally {
  await app?.close();
  await f.clean();
}
