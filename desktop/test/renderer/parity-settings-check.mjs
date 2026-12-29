// Real compiled renderer; only the native bridge/account outcome is a fixture.
// No provider credentials, system browser or real user conversation are touched.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { chromium } from "playwright-core";
const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
const out = process.env.CLEW_RENDERER_OUTPUT;
if (out) await mkdir(out, { recursive: true });
const errors = [];
const page = await browser.newPage({
  viewport: { width: 1264, height: 860 },
});
try {
  page.setDefaultTimeout(8000);
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    const project = { id: "p", name: "Isolated settings", path: "/isolated" };
    let receiver,
      seq = 0,
      version = 1,
      skillVersion = 1;
    const skill = {
      id: "a".repeat(64),
      name: "fixture",
      description: "A local fixture skill",
      shortDescription: "Fixture method",
      source: "project",
      origin: "project",
      enabled: true,
      implicit: false,
    };
    const profiles = [
      {
        id: "sdk-model",
        service: "sdk",
        model: "fixture-sdk-model",
        displayName: "SDK model",
        credentialStatus: "not_required",
        contextWindowTokens: 65536,
        maxOutputTokens: 4096,
        contextMode: "manual",
        compactThresholdMode: "manual",
        protocol: "responses",
      },
    ];
    const workingModel = {
      profile: "sdk-model",
      model: "fixture-sdk-model",
      name: "SDK model",
      reasoning: { mode: "off" },
    };
    const state = {
      toggles: [],
      refreshes: [],
      budget: [],
      logins: [],
      cancels: [],
      adoption: "applied",
      savedUI: null,
      platform: "win32",
      pendingLogin: null,
    };
    window.parityC = state;
    const snapshot = () => ({
      version: String(version),
      status: "configured",
      diagnostic: "configured",
      workingModel,
      defaultProfile: null,
      profiles: structuredClone(profiles),
      permission: "ask",
      providers: [],
      services: [
        {
          id: "sdk",
          backend: "openai_sdk",
          displayName: "SDK service",
          authKind: "none",
          visible: true,
          connected: true,
        },
        {
          id: "account",
          backend: "siwc",
          displayName: "Test account",
          authKind: "account",
          visible: true,
        },
      ],
    });
    const catalog = () => ({
      version: String(skillVersion),
      items: [structuredClone(skill)],
      complete: true,
      diagnosticCount: 0,
    });
    window.clew = {
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      messageActions: async () => [],
      pluginsSettings: async () => ({ version: "1", items: [] }),
      pluginsExternalUpdateStatus: async () => [],
      projects: async () => [project],
      catalogRevision: async () => ({ catalog: "1", project: "1" }),
      threads: async () => ({
        threads: [{ id: "t", title: "Synthetic session", updatedAt: 1 }],
        nextOffset: null,
      }),
      history: async () => ({
        entries: [{ id: "u", kind: "user", text: "Fixture history" }],
        archiveState: "active",
        before: null,
      }),
      archiveState: async () => "active",
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async (s) => {
        state.savedUI = s;
      },
      onBeforeClose: () => () => {},
      onFrame: (cb) => {
        receiver = cb;
        return () => {};
      },
      settings: async () => snapshot(),
      modelSettings: async () => snapshot(),
      desktopSources: async () => ({ platform: state.platform, sources: [] }),
      fileCandidates: async () => ({ status: "empty", items: [] }),
      threadPermission: async () => ({ mode: "ask" }),
      sessionPermission: async () => ({ mode: "ask", version: 1 }),
      openSession: async () => ({
        id: "sid",
        projectId: "p",
        threadId: "t",
        workingModel,
      }),
      send: async () => {
        receiver({
          id: "sid",
          frame: {
            kind: "event",
            seq: ++seq,
            event: { type: "turn_started", thread: "t", session: "s", turn: 1 },
          },
        });
      },
      release: async () => {},
      cancel: async () => {},
      skills: async () => catalog(),
      setSkillEnabled: async (p, id, enabled, v, sid) => {
        if (id !== skill.id || v !== String(skillVersion)) throw Error("stale");
        state.toggles.push({ p, id, enabled, v, sid });
        skill.enabled = enabled;
        skillVersion++;
        return {
          ...catalog(),
          sessionUpdate: sid ? state.adoption : undefined,
        };
      },
      refreshSessionSkills: async (sid) => {
        state.refreshes.push(sid);
        return { status: "queued" };
      },
      modelProfileAction: async (p, v, a) => {
        state.budget.push(a);
        if (a.action !== "automaticBudget" || v !== String(version))
          throw Error("invalid");
        profiles[0].contextMode = "auto";
        profiles[0].compactThresholdMode = "auto";
        version++;
        return snapshot();
      },
      chatgptLogin: async (p, v, s, id) => {
        state.logins.push({ p, v, s, id });
        return new Promise(
          (resolve, reject) => (state.pendingLogin = { id, resolve, reject }),
        );
      },
      cancelChatgptLogin: async (id) => {
        state.cancels.push(id);
        if (state.pendingLogin?.id === id) {
          state.pendingLogin.reject(Error("account_cancelled"));
          state.pendingLogin = null;
        }
      },
      mcpSettings: async () => ({ version: "m", servers: [] }),
      mcpRuntimeStatus: async () => ({ state: "ready" }),
      mcpPublishedTools: async () => ({ tools: ["mcp__fixture__lookup"] }),
    };
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  await by("thread-t").click();
  await page.getByText("Fixture history", { exact: true }).waitFor();
  const skills = page.getByRole("dialog", { name: "技能" });
  const openSkills = async () => {
    await by("composer-add").click();
    await by("composer-skills").click();
    await skills.waitFor();
  };
  await by("composer-input").fill("draft $fix");
  await page.getByRole("option").filter({ hasText: "fixture" }).click();
  assert.match(await by("composer-input").inputValue(), /\$fixture/);
  await openSkills();
  await skills
    .getByRole("button", { name: "清除草稿技能引用", exact: true })
    .click();
  await page.keyboard.press("Escape");
  assert.equal(
    (await by("composer-input").inputValue()).includes("$fixture"),
    false,
  );
  await openSkills();
  await skills.getByRole("switch").click();
  await skills.getByRole("switch", { checked: false }).waitFor();
  assert.equal(
    (await page.evaluate(() => window.parityC.toggles))[0].id,
    "a".repeat(64),
  );
  await page.keyboard.press("Escape");
  await by("composer-input").fill("start fixture");
  await by("send").click();
  await by("stop").waitFor();
  await page.evaluate(() => (window.parityC.adoption = "unavailable"));
  await openSkills();
  await skills.getByRole("switch").click();
  await skills.getByText(/已保存，但当前会话未采用/).waitFor();
  assert.equal(
    await skills.getByRole("switch").getAttribute("aria-checked"),
    "true",
  );
  await skills
    .getByRole("button", { name: "刷新当前会话技能", exact: true })
    .click();
  await skills.getByText(/刷新已请求/).waitFor();
  assert.deepEqual(await page.evaluate(() => window.parityC.refreshes), [
    "sid",
  ]);
  if (out) await page.screenshot({ path: out + "/skills-session.png" });
  await page.keyboard.press("Escape");
  const settings = async (panel) => {
    await by("settings").click();
    await by("settings-page")
      .locator(`[aria-controls="cba-settings-panel-${panel}"]`)
      .click();
  };
  await settings("models");
  const auto = page.getByRole("button", {
    name: "使用自动预算：SDK model",
    exact: true,
  });
  await auto.click();
  await page.waitForFunction(() => window.parityC.budget.length === 1);
  await auto.waitFor();
  assert.equal(await auto.isDisabled(), true);
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  await page
    .getByRole("button", { name: "重新授权 Test account", exact: true })
    .click();
  await page.getByRole("button", { name: "取消登录", exact: true }).click();
  await page.getByText(/登录未完成或已取消/).waitFor();
  assert.equal(
    (await page.evaluate(() => window.parityC.logins))[0].s,
    "account",
  );
  assert.equal((await page.evaluate(() => window.parityC.cancels)).length, 1);
  if (out) await page.screenshot({ path: out + "/account-fixture.png" });
  await by("settings-back").click();
  await settings("mcp");
  await page.getByRole("tab", { name: "MCP 服务", exact: true }).click();
  await page.getByText(/当前会话运行状态/).click();
  await page.getByText("mcp__fixture__lookup", { exact: true }).waitFor();
  await page
    .getByText(/当前会话已连接 MCP 服务并更新工具目录/)
    .first()
    .waitFor();
  if (out) await page.screenshot({ path: out + "/mcp-session.png" });
  assert.deepEqual(errors, []);
  console.log(
    "C renderer: exact skill toggle/readback, clear references, live refresh/adoption failure, automatic budget, account cancel and MCP runtime directory passed.",
  );
} catch (error) {
  console.error(await page.locator("body").innerText());
  console.error(errors);
  throw error;
} finally {
  await browser.close();
}
