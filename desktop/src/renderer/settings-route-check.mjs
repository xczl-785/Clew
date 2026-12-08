// Isolated Chromium layout + interaction check. No Rust process, provider or OS UI.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN || undefined,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--no-first-run",
  ],
});
const page = await browser.newPage({
  viewport: { width: 1240, height: 820 },
  colorScheme: "light",
});
page.setDefaultTimeout(6000);
const errors = [];
page.on("pageerror", (error) => errors.push(error.message));
try {
  await page.addInitScript(() => {
    const project = {
      id: "cb".repeat(16),
      name: "Settings route project",
      path: "/fixture/cba-route",
    };
    const thread = "settings-route-thread";
    let settingsVersion = 12;
    let permission = "ask";
    let defaultProfile = "origin-model";
    let effort = "low";
    let saved = { drafts: {}, theme: "system" };
    const refs = {
      settings: [],
      models: [],
      permissions: [],
      defaults: [],
      efforts: [],
      open: [],
      sends: [],
      releases: [],
    };
    const settings = () => ({
      version: String(settingsVersion),
      status: "configured",
      diagnostic: "configured",
      profiles: [
        {
          id: "origin-model",
          model: "Isolation fixture",
          service: "fixture",
          backend: "custom",
          credentialStatus: "not_required",
          displayName: "Configured route model",
        },
        {
          id: "other-model",
          model: "Another fixture",
          service: "fixture",
          backend: "custom",
          credentialStatus: "not_required",
          reasoning: { mode: "enabled", effort },
          reasoningChoices: [
            { value: "low", mode: "enabled", effort: "low" },
            { value: "high", mode: "enabled", effort: "high" },
          ],
          reasoningSource: "declared",
        },
      ],
      services: [
        {
          id: "fixture",
          backend: "custom",
          displayName: "Fixture service",
          baseUrl: "https://example.fixture/v1",
          visible: true,
          authKind: "none",
          credentialStatus: "not_required",
        },
      ],
      defaultProfile,
      permission,
      providers: [
        {
          backend: "custom",
          label: "自定义服务",
          baseUrl: "",
          protocols: ["responses", "chat_completions"],
        },
      ],
    });
    window.settingsRouteFixture = { refs, thread, projectId: project.id };
    window.clew = {
      projects: async () => [project],
      catalogRevision: async () => ({ catalog: "steady", project: "steady" }),
      threads: async () => ({
        threads: [
          { id: thread, title: "Settings continuity fixture", updatedAt: 1 },
        ],
        nextOffset: null,
      }),
      history: async () => ({
        entries: [{ id: "1", text: "Original saved discussion", kind: "user" }],
        archiveState: "active",
        before: null,
      }),
      archiveState: async () => "active",
      readUI: async () => saved,
      saveUI: async (value) => {
        saved = value;
      },
      onBeforeClose: () => () => {},
      onFrame: () => () => {},
      settings: async (id) => {
        refs.settings.push(id);
        return settings();
      },
      modelSettings: async (id) => {
        refs.models.push(id);
        return settings();
      },
      setPermission: async (id, mode, version) => {
        refs.permissions.push({ id, mode, version });
        if (mode === "full_access") throw Error("confirmation_cancelled");
        if (version !== String(settingsVersion))
          throw Error("version_conflict");
        permission = mode;
        settingsVersion++;
        return settings();
      },
      setProfile: async (id, profile, version) => {
        refs.defaults.push({ id, profile, version });
        if (version !== String(settingsVersion))
          throw Error("version_conflict");
        defaultProfile = profile;
        settingsVersion++;
        return settings();
      },
      setReasoning: async (id, profile, selected, version) => {
        refs.efforts.push({ id, profile, selected, version });
        if (version !== String(settingsVersion))
          throw Error("version_conflict");
        effort = selected;
        settingsVersion++;
        return settings();
      },
      openSession: async (...args) => {
        refs.open.push(args);
        throw Error("unexpected_send");
      },
      send: async (...args) => {
        refs.sends.push(args);
      },
      release: async (...args) => {
        refs.releases.push(args);
      },
      childAgents: async () => ({ items: [], truncated: false }),
      reviewFiles: async () => ({ kind: "git", files: [], truncated: false }),
    };
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  const settingsPage = by("settings-page");
  const entry = by("settings");
  const categoryList = () =>
    settingsPage.getByRole("tablist", { name: "设置分类", exact: true });
  const category = (name) =>
    categoryList().getByRole("tab", { name, exact: true });
  const active = async (name) => {
    const tab = category(name);
    await tab.waitFor();
    assert.equal(await tab.getAttribute("aria-selected"), "true");
    assert.equal(await tab.getAttribute("tabindex"), "0");
    await settingsPage.getByRole("tabpanel", { name, exact: true }).waitFor();
    assert.equal(await settingsPage.getByRole("tabpanel").count(), 1);
    for (const sibling of await categoryList().getByRole("tab").all()) {
      if ((await sibling.getAttribute("aria-selected")) === "false")
        assert.equal(await sibling.getAttribute("tabindex"), "-1");
    }
  };
  const noSend = async () => {
    const actions = await page.evaluate(() => window.settingsRouteFixture.refs);
    assert.deepEqual(actions.open, []);
    assert.deepEqual(actions.sends, []);
    assert.deepEqual(actions.releases, []);
  };
  const thread = await page.evaluate(() => window.settingsRouteFixture.thread);
  await by("thread-" + thread).click();
  await page.getByText("Original saved discussion", { exact: true }).waitFor();
  const draft = "待发草稿：切换设置不能发送";
  const composer = by("composer-input");
  await composer.fill(draft);
  await by("review-toggle").click();
  await page.getByRole("complementary", { name: "改动审阅" }).waitFor();
  await entry.click();
  await settingsPage.waitFor();
  await active("模型与接入");
  assert.equal(
    await page.getByRole("dialog", { name: "设置", exact: true }).count(),
    0,
  );
  assert.equal(await by("settings-manage-models").count(), 0);
  await by("model-management").waitFor();
  assert.equal(
    await categoryList().getAttribute("aria-orientation"),
    "vertical",
  );
  await category("模型与接入").focus();
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(() => {
    const current = document.activeElement;
    return (
      current?.getAttribute("role") === "tab" &&
      current.getAttribute("aria-selected") === "true" &&
      !current.textContent.includes("模型与接入")
    );
  });
  await page.keyboard.press("ArrowUp");
  await active("模型与接入");
  await page.keyboard.press("End");
  assert.equal(
    await categoryList().getByRole("tab").last().getAttribute("aria-selected"),
    "true",
  );
  await page.keyboard.press("Home");
  assert.equal(
    await categoryList().getByRole("tab").first().getAttribute("aria-selected"),
    "true",
  );
  await category("桌面外观").click();
  await active("桌面外观");
  await settingsPage.getByRole("button", { name: "深色", exact: true }).click();
  assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
  assert.equal(
    await settingsPage
      .getByRole("button", { name: "深色", exact: true })
      .getAttribute("aria-pressed"),
    "true",
  );
  assert.equal(await composer.evaluate((n) => !!n.closest("[inert]")), true);
  await composer.evaluate((n) => n.focus());
  assert.equal(
    await composer.evaluate((n) => document.activeElement === n),
    false,
  );
  await category("桌面外观").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+f");
  assert.equal(await by("thread-find-input").count(), 0);
  await noSend();
  await page.keyboard.press("Escape");
  await settingsPage.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "settings",
  );
  assert.equal(await composer.inputValue(), draft);
  await page.getByText("Original saved discussion", { exact: true }).waitFor();
  await page.getByRole("complementary", { name: "改动审阅" }).waitFor();
  console.log(
    "PASS one-step full-page model entry, roving focus, theme, guarded background, origin focus and draft/review retention",
  );

  await composer.focus();
  await page.keyboard.press("Control+,");
  await settingsPage.waitFor();
  await active("模型与接入");
  await by("settings-default-model").waitFor();
  assert.equal(await by("settings-default-model").inputValue(), "origin-model");
  await page.setViewportSize({ width: 680, height: 510 });
  await category("权限与执行").click();
  await active("权限与执行");
  assert.equal(
    await categoryList().getAttribute("aria-orientation"),
    "horizontal",
  );
  const compact = await categoryList().evaluate((node) => {
    const bounds = node.getBoundingClientRect();
    const content = document.querySelector(
      '[data-testid="settings-page"] [role="tabpanel"]:not([hidden])',
    );
    let scroller = content;
    while (
      scroller &&
      !/auto|scroll/.test(getComputedStyle(scroller).overflowY)
    )
      scroller = scroller.parentElement;
    return {
      navAbovePanel:
        !!content && bounds.bottom <= content.getBoundingClientRect().top + 2,
      docFits:
        document.documentElement.scrollWidth <=
        document.documentElement.clientWidth + 1,
      contentFits: !!content && content.scrollWidth <= content.clientWidth + 1,
      hasPanelScroller: !!scroller && scroller !== document.documentElement,
    };
  });
  assert.deepEqual(compact, {
    navAbovePanel: true,
    docFits: true,
    contentFits: true,
    hasPanelScroller: true,
  });
  await category("权限与执行").focus();
  await page.keyboard.press("ArrowLeft");
  await page.waitForFunction(
    () => !document.activeElement.textContent.includes("权限与执行"),
  );
  await page.keyboard.press("ArrowRight");
  await active("权限与执行");
  await settingsPage
    .getByRole("region", { name: "共享默认权限", exact: true })
    .waitFor();
  const scope = settingsPage.getByRole("region", {
    name: "共享默认权限",
    exact: true,
  });
  await scope.getByText(/只影响新建会话/).waitFor();
  const permission = scope.getByRole("combobox", { name: "默认权限" });
  await permission.waitFor();
  assert.equal(await permission.inputValue(), "ask");
  await permission.selectOption("auto");
  await page.waitForFunction(
    () =>
      document.querySelector(
        '[data-testid="settings-page"] select:not(:disabled)',
      )?.value === "auto" ||
      window.settingsRouteFixture.refs.permissions.length > 0,
  );
  await page.waitForFunction(() =>
    [
      ...document.querySelectorAll('[role="tabpanel"]:not([hidden]) select'),
    ].some((el) => !el.disabled && el.value === "auto"),
  );
  await permission.selectOption("full_access");
  await page.waitForFunction(
    () =>
      window.settingsRouteFixture.refs.permissions.length === 2 &&
      [
        ...document.querySelectorAll('[role="tabpanel"]:not([hidden]) select'),
      ].some((el) => !el.disabled && el.value === "auto"),
  );
  const permissionCalls = await page.evaluate(() => {
    const { refs, projectId } = window.settingsRouteFixture;
    return { actions: refs.permissions, projectId };
  });
  assert.deepEqual(permissionCalls.actions, [
    { id: permissionCalls.projectId, mode: "auto", version: "12" },
    { id: permissionCalls.projectId, mode: "full_access", version: "13" },
  ]);
  // The Model panel was already mounted at v12. The successful permission
  // write takes it to v13; the canceled higher tier must not advance it.
  await category("模型与接入").click();
  await active("模型与接入");
  await by("settings-default-model").selectOption("other-model");
  await by("settings-reasoning").waitFor();
  await by("settings-reasoning").selectOption("high");
  await settingsPage
    .getByText("已更新此配置的思考等级", { exact: false })
    .waitFor();
  const cas = await page.evaluate(() => window.settingsRouteFixture.refs);
  assert.deepEqual(cas.defaults, [
    { id: permissionCalls.projectId, profile: "other-model", version: "13" },
  ]);
  assert.deepEqual(cas.efforts, [
    {
      id: permissionCalls.projectId,
      profile: "other-model",
      selected: "high",
      version: "14",
    },
  ]);
  assert.equal(await by("settings-reasoning").inputValue(), "high");
  await by("settings-back").click();
  await settingsPage.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "composer-input",
  );
  assert.equal(await composer.inputValue(), draft);
  await noSend();
  assert.deepEqual(errors, []);
  console.log(
    "PASS narrow layout, mock permission CAS advances mounted models (cancel does not), explicit back, and no conversation requests",
  );
} finally {
  await browser.close();
}
