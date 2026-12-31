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
    let shown = true;
    let language = {
      preference: "zh-Hans",
      locale: "zh-Hans",
      source: "fixture",
      version: "1",
      writable: true,
    };
    const refs = {
      settings: [],
      models: [],
      permissions: [],
      profiles: [],
      languages: [],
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
          visible: shown,
          contextWindowTokens: 65536,
          maxOutputTokens: 4096,
        },
        {
          id: "other-model",
          model: "Another fixture",
          visible: true,
          contextWindowTokens: 65536,
          maxOutputTokens: 4096,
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
      workingModel: {
        profile: "origin-model",
        model: "Isolation fixture",
        name: "Configured route model",
        reasoning: { mode: "service_default" },
      },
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
      onBrowserPreview: () => () => {},
      pluginsSettings: async () => ({ version: "1", items: [] }),
      pluginsExternalUpdateStatus: async () => [],
      mcpSettings: async () => ({ version: "1", servers: [] }),
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      language: async () => language,
      setLanguage: async (value, version) => {
        refs.languages.push({ value, version });
        if (version !== language.version) throw Error("version_conflict");
        language = {
          ...language,
          preference: value,
          locale: value === "auto" ? "zh-Hans" : value,
          version: String(Number(language.version) + 1),
        };
        return language;
      },
      setBackgroundNotifications: async (enabled) => {
        saved = { ...saved, backgroundNotifications: enabled };
      },
      desktopSources: async () => ({
        sharedConfig: "/fixture/config.json",
        desktopState: "/fixture/desktop.json",
      }),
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
      modelProfileAction: async (id, version, action) => {
        refs.profiles.push({ id, version, action });
        if (version !== String(settingsVersion))
          throw Error("version_conflict");
        if (
          action.profileId !== "origin-model" ||
          action.action !== "visibility"
        )
          throw Error("unexpected_profile_action");
        shown = action.visible;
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
  await active("通用");
  const divider = settingsPage
    .getByRole("tabpanel", { name: "通用", exact: true })
    .locator(".cba-settings-row + .cba-settings-row")
    .first();
  await divider.waitFor();
  assert.deepEqual(
    await divider.evaluate((el) => {
      const style = getComputedStyle(el);
      return [
        style.borderTopWidth,
        style.borderRightWidth,
        style.borderBottomWidth,
        style.borderLeftWidth,
      ].map(parseFloat);
    }),
    [1, 0, 0, 0],
    "settings row divider must be a single top rule, not default medium borders",
  );
  assert.deepEqual(
    await divider.evaluate((el) => {
      const style = getComputedStyle(el.closest(".cba-settings-group"));
      return [
        style.paddingTop,
        style.paddingRight,
        style.paddingBottom,
        style.paddingLeft,
      ].map(parseFloat);
    }),
    [0, 0, 0, 0],
    "grouped settings rows own their gutters; card padding must not be duplicated",
  );
  await category("模型与接入").click();
  await active("模型与接入");
  assert.equal(
    await page.getByRole("dialog", { name: "设置", exact: true }).count(),
    0,
  );
  assert.equal(await by("settings-manage-models").count(), 0);
  await by("model-management").waitFor();
  await page.waitForFunction(
    () =>
      document
        .querySelector("#cba-settings-tab-mcp")
        ?.getAttribute("aria-disabled") !== "true",
  );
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
  await category("外观").click();
  await active("外观");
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
  await category("外观").focus();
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
  await active("通用");
  await category("模型与接入").click();
  await active("模型与接入");
  const visibleModel = () =>
    page.getByRole("switch", {
      name: "在模型选择中显示 Configured route model",
      exact: true,
    });
  await visibleModel().waitFor();
  assert.equal(await visibleModel().getAttribute("aria-checked"), "true");
  await page.setViewportSize({ width: 680, height: 510 });
  await category("权限与安全").click();
  await active("权限与安全");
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
  if (!compact.navAbovePanel)
    console.error(
      await page.evaluate(() =>
        Object.fromEntries(
          [
            ".cba-settings-page",
            ".cba-settings-navigation",
            ".cba-settings-tablist",
            ".cba-settings-main",
            ".cba-settings-content",
            '[role="tabpanel"]:not([hidden])',
          ].map((selector) => {
            const el = document.querySelector(selector),
              style = getComputedStyle(el);
            return [
              selector,
              {
                rect: el.getBoundingClientRect().toJSON(),
                grid: style.gridTemplateColumns,
                rows: style.gridTemplateRows,
                scroll: el.scrollTop,
                padding: style.padding,
                display: style.display,
              },
            ];
          }),
        ),
      ),
    );
  assert.deepEqual(compact, {
    navAbovePanel: true,
    docFits: true,
    contentFits: true,
    hasPanelScroller: true,
  });
  await category("权限与安全").focus();
  await page.keyboard.press("ArrowLeft");
  await page.waitForFunction(
    () => !document.activeElement.textContent.includes("权限与安全"),
  );
  await page.keyboard.press("ArrowRight");
  await active("权限与安全");
  const scope = settingsPage.getByRole("region", {
    name: "默认权限模式",
    exact: true,
  });
  await scope.getByText(/决定新建会话/).waitFor();
  const mode = (value) => by("settings-permission-" + value);
  assert.equal(await mode("ask").getAttribute("aria-checked"), "true");
  await mode("ask")
    .getByText(
      "工作区内常规读写直接执行，普通命令在沙箱内免审运行；需要审批时由你确认。",
      { exact: true },
    )
    .waitFor();
  await mode("auto")
    .getByText(
      "与询问模式使用相同的资源范围；需要审批时由模型审核，显式 prompt 规则仍需人工确认。",
      { exact: true },
    )
    .waitFor();
  await mode("full_access")
    .getByText(
      "关闭命令沙箱并允许联网；显式 forbidden、prompt 规则仍拒绝命令，受控文件工具范围不变（启用前需确认）。",
      { exact: true },
    )
    .waitFor();
  await mode("auto").click();
  await mode("auto").and(page.locator('[aria-checked="true"]')).waitFor();
  await mode("full_access").click();
  await page.waitForFunction(
    () => window.settingsRouteFixture.refs.permissions.length === 2,
  );
  await mode("auto")
    .and(page.locator('[aria-checked="true"]:not(:disabled)'))
    .waitFor();
  const permissionCalls = await page.evaluate(() => ({
    actions: window.settingsRouteFixture.refs.permissions,
    projectId: window.settingsRouteFixture.projectId,
  }));
  assert.deepEqual(permissionCalls.actions, [
    { id: permissionCalls.projectId, mode: "auto", version: "12" },
    { id: permissionCalls.projectId, mode: "full_access", version: "13" },
  ]);
  // The still-mounted model-management surface must consume the new config revision.
  // Current model settings manage visibility rather than the removed shared default/effort select.
  await category("模型与接入").click();
  await active("模型与接入");
  await visibleModel().click();
  await visibleModel()
    .and(page.locator('[aria-checked="false"]:not(:disabled)'))
    .waitFor();
  await visibleModel().click();
  await visibleModel()
    .and(page.locator('[aria-checked="true"]:not(:disabled)'))
    .waitFor();
  const profileCalls = await page.evaluate(
    () => window.settingsRouteFixture.refs.profiles,
  );
  assert.deepEqual(profileCalls, [
    {
      id: permissionCalls.projectId,
      version: "13",
      action: {
        profileId: "origin-model",
        action: "visibility",
        visible: false,
      },
    },
    {
      id: permissionCalls.projectId,
      version: "14",
      action: {
        profileId: "origin-model",
        action: "visibility",
        visible: true,
      },
    },
  ]);
  // Exercise the current settings-only inputs, Radix values and real locale rerender.
  await category("通用").click();
  await active("通用");
  const choose = async (id, value) => {
    const trigger = by(id);
    await trigger.click();
    await page
      .getByRole("option")
      .and(page.locator(`[data-value=${JSON.stringify(value)}]`))
      .click();
    await trigger
      .and(page.locator(`[data-value=${JSON.stringify(value)}]`))
      .waitFor();
  };
  await choose("settings-send-key", "modifier");
  await choose("settings-follow-up", "queue");
  const notifications = by("settings-background-notifications");
  await notifications.click();
  await notifications.and(page.locator('[aria-checked="true"]')).waitFor();
  await page.getByText("快捷键一览", { exact: true }).click();
  await page.getByRole("table").waitFor();
  await page.getByText("本地数据与配置路径", { exact: true }).click();
  await by("settings-path-shared-config").waitFor();
  assert.equal(
    await by("settings-path-shared-config").innerText(),
    "/fixture/config.json",
  );
  await choose("settings-language", "en");
  await page.getByRole("tab", { name: "General", exact: true }).waitFor();
  await choose("settings-language", "zh-Hant");
  await page.getByRole("tab", { name: "一般", exact: true }).waitFor();
  await choose("settings-language", "zh-Hans");
  assert.equal(await page.locator("html").getAttribute("lang"), "zh-Hans");
  await category("外观").click();
  await active("外观");
  const context = by("settings-context-usage");
  await context.click();
  await context.and(page.locator('[aria-checked="false"]')).waitFor();
  await by("settings-ui-font").fill("18");
  await by("settings-code-font").fill("16");
  await by("settings-diff-preview").waitFor();
  assert.equal(
    await by("settings-diff-preview").evaluate(
      (el) => getComputedStyle(el).fontSize,
    ),
    "16px",
  );
  await by("settings-font-reset").click();
  await page.evaluate(() => {
    const login = (window.loginFixture = {});
    Object.assign(window.clew, {
      pluginsSettings: async () => ({
        version: "1",
        items: [
          {
            id: "github",
            name: "GitHub",
            description: "GitHub",
            icon: "github",
            version: "1.0.0",
            installed: true,
            enabled: true,
            options: [],
            authKind: "githubDevice",
            githubDeviceLogin: true,
            status: "enabled",
            mcpStatus: "not_checked",
            skillStatus: "mounted",
            mcp: {
              id: "clew_github",
              transport: "streamable_http",
              enabledTools: [],
              endpoint: "https://api.githubcopilot.com/mcp/",
            },
          },
        ],
      }),
      onGithubLoginProgress: (listener) => {
        login.progress = listener;
        return () => {
          delete login.progress;
        };
      },
      pluginsOAuthStart: (_project, _version, _plugin, attemptId) =>
        new Promise((_, reject) => {
          login.attemptId = attemptId;
          login.fail = (code) => reject(Error(code));
        }),
      pluginsOAuthCancel: async (attemptId) => {
        login.cancelled = attemptId;
        login.progress({ attemptId, phase: "browser" });
      },
    });
  });
  await category("扩展与插件").click();
  await by("plugin-catalog-github").click();
  const device = by("github-device-section");
  const signIn = device.getByRole("button", { name: "登录 GitHub" });
  const request = device.getByText("正在向 GitHub 申请设备码…");
  const progress = (phase) =>
    page.evaluate((phase) => {
      const { progress, attemptId } = window.loginFixture;
      progress({ attemptId, phase });
    }, phase);
  await signIn.click();
  await request.waitFor();
  await device.getByRole("button", { name: "取消授权" }).click();
  await page.waitForFunction(() => window.loginFixture.cancelled);
  assert.equal(await request.isVisible(), true);
  await page.evaluate(() => window.loginFixture.fail("oauth_cancelled"));
  await device.getByText("已取消授权。").waitFor();
  assert.equal(
    await page.evaluate(() => !!window.loginFixture.progress),
    false,
  );
  await signIn.click();
  await page.evaluate(() => {
    const { progress, cancelled } = window.loginFixture;
    progress({ attemptId: cancelled, phase: "browser" });
  });
  await request.waitFor();
  await progress("confirming");
  await device.getByText("请在弹窗中确认打开 GitHub").waitFor();
  await progress("browser");
  await device.getByText("正在等待浏览器授权…").waitFor();
  await page.evaluate(() => window.loginFixture.fail("github_device_timeout"));
  await device.getByText(/连接或请求超时/).waitFor();
  assert.doesNotMatch(await device.innerText(), /设备码已过期/);
  await signIn.click();
  await page.evaluate(() =>
    window.loginFixture.fail("github_device_unavailable"),
  );
  await device.getByText(/无法连接到 GitHub/).waitFor();
  await signIn.click();
  await progress("confirming");
  await page.evaluate(() =>
    window.loginFixture.fail("github_browser_unavailable"),
  );
  await device.getByText(/请检查默认浏览器设置/).waitFor();
  await signIn.click();
  await page.evaluate(() => window.loginFixture.fail("github_device_expired"));
  await device.getByText(/设备码已过期/).waitFor();
  console.log("PASS GitHub device login progress, cancellation and errors");
  await by("settings-back").click();
  await settingsPage.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "composer-input",
  );
  assert.equal(await composer.inputValue(), draft);
  await noSend();
  assert.deepEqual(errors, []);
  console.log(
    "PASS narrow layout, mock permission CAS advances mounted profile controls (cancel does not), true settings primitives, locale/typing preferences, explicit back, and no conversation requests",
  );
} catch (error) {
  console.error(await page.locator("body").innerText());
  console.error(errors);
  throw error;
} finally {
  await browser.close();
}
