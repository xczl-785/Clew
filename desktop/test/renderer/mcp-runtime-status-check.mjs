// Isolated renderer regression check. Publication responses are controlled fixtures.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN || undefined,
  headless: true,
});
try {
  const page = await browser.newPage({
    viewport: { width: 1210, height: 780 },
  });
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(() => {
    const project = { id: "workspace", path: "/isolated", name: "Workspace" };
    const threadIds = ["alpha", "beta"];
    const workingModel = {
      profile: "profile",
      model: "fixture",
      name: "Fixture model",
      reasoning: { mode: "off" },
    };
    const modelSettings = {
      version: "1",
      status: "configured",
      diagnostic: "configured",
      defaultProfile: "profile",
      workingModel,
      permission: "ask",
      profiles: [
        {
          id: "profile",
          model: "fixture",
          service: "fixture",
          credentialStatus: "not_required",
        },
      ],
      providers: [],
      services: [
        { id: "fixture", backend: "custom", visible: true, authKind: "none" },
      ],
    };
    const mock = {
      reads: [],
      checks: [],
      writes: [],
      opens: [],
      sends: [],
      status: { alpha: { state: "inactive" }, beta: { state: "pending" } },
      version: 1,
      enabled: false,
      holdRead: false,
      finishRead: undefined,
      invalid: false,
    };
    window.mcpFixture = mock;
    const snapshot = () => {
      if (mock.invalid) throw Error("invalid_configuration");
      return {
        version: String(mock.version),
        servers: [
          {
            id: "fixture",
            transport: "streamable_http",
            enabled: mock.enabled,
            enabledTools: ["lookup"],
            allowResources: false,
            httpOrigin: "https://mcp.fixture",
          },
        ],
      };
    };
    let receiver;
    window.clew = {
      projects: async () => [project],
      catalogRevision: async () => ({ catalog: "stable", project: "stable" }),
      threads: async () => ({
        threads: threadIds.map((id) => ({ id, title: id, updatedAt: 1 })),
        nextOffset: null,
      }),
      history: async (_project, id) => ({
        entries: [{ id: "saved", kind: "user", text: "Saved " + id }],
        archiveState: "active",
        before: null,
      }),
      archiveState: async () => "active",
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async () => {},
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [] }),
      onFrame: (listener) => {
        receiver = listener;
        return () => {};
      },
      desktopSources: async () => ({ platform: "darwin", sources: [] }),
      settings: async () => modelSettings,
      modelSettings: async () => modelSettings,
      fileCandidates: async () => ({ status: "empty", items: [] }),
      threadPermission: async () => ({ mode: "ask" }),
      sessionPermission: async () => ({
        mode: "ask",
        version: 1,
        autoAvailable: true,
      }),
      openSession: async (_project, id) => {
        mock.opens.push(id);
        return { id, projectId: project.id, threadId: id, workingModel };
      },
      send: async (id) => {
        mock.sends.push(id);
        receiver({
          id,
          frame: {
            kind: "event",
            seq: 1,
            event: { type: "turn_started", thread: id, turn: 1 },
          },
        });
      },
      mcpPublishedTools: async (id) => ({
        tools:
          mock.status[id]?.state === "ready" ? ["mcp__fixture__lookup"] : [],
      }),
      pluginsSettings: async () => ({ version: "1", items: [] }),
      pluginsExternalUpdateStatus: async () => [],
      mcpSettings: async () => snapshot(),
      mcpRuntimeStatus: async (id) => {
        mock.reads.push(id);
        const observed = { ...mock.status[id] };
        if (mock.holdRead) {
          mock.holdRead = false;
          return new Promise((done) => {
            mock.finishRead = () => done(observed);
          });
        }
        return observed;
      },
      mcpWrite: async (_project, version, edit) => {
        if (version !== String(mock.version)) throw Error("version_conflict");
        mock.writes.push({ version, edit });
        mock.version++;
        mock.enabled = edit.enabled;
        mock.status.alpha = { state: "pending" };
        return snapshot();
      },
      mcpCheck: async (_project, _version, id) => {
        mock.checks.push(id);
        return {
          status: "available",
          tools: [{ name: "lookup", schemaSupported: true }],
          code: null,
          cleanup: "transportClosed",
        };
      },
    };
  });

  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (id) => page.getByTestId(id);
  const openRuntimeDetails = async () => {
    const details = page.locator(".cba-mcp-runtime-details");
    const trigger = details.locator("[data-ui=disclosure-trigger]");
    if ((await trigger.getAttribute("aria-expanded")) !== "true") {
      await trigger.click();
    }
    await details.locator("[data-ui=disclosure-content]").waitFor();
  };
  const openSettings = async () => {
    await by("settings").click();
    await by("settings-page")
      .locator('[aria-controls="cba-settings-panel-mcp"]')
      .click();
    await page.getByRole("tab", { name: "MCP 服务", exact: true }).click();
    await openRuntimeDetails();
  };
  const closeSettings = async () => {
    await by("settings-back").click();
    await by("settings-page").waitFor({ state: "hidden" });
  };
  const status = (state) =>
    page
      .locator(`[data-testid="mcp-runtime-status"][data-state="${state}"]`)
      .waitFor();
  const setState = (id, state) =>
    page.evaluate(
      ([id, state]) => {
        window.mcpFixture.status[id] = state;
      },
      [id, state],
    );
  const start = async () => {
    try {
      await by("composer-input").fill("start controlled turn");
      await by("send").click();
      await by("stop").waitFor();
    } catch (error) {
      const calls = await page.evaluate(() => window.mcpFixture);
      throw Error(
        JSON.stringify({
          calls,
          errors,
          ui: await page.locator("body").innerText(),
        }),
        { cause: error },
      );
    }
  };

  const projectRow = by("project-workspace");
  if ((await projectRow.getAttribute("aria-expanded")) === "false") {
    await projectRow.click();
  }
  await by("thread-alpha").click();
  await page.getByText("Saved alpha").waitFor();
  await openSettings();
  await by("mcp-runtime-status")
    .getByText(/打开会话/)
    .waitFor();
  assert.deepEqual(await page.evaluate(() => window.mcpFixture.opens), []);
  assert.deepEqual(await page.evaluate(() => window.mcpFixture.reads), []);
  await closeSettings();
  await start();
  await openSettings();
  await status("inactive");

  await page.evaluate(() => {
    window.mcpFixture.holdRead = true;
  });
  await page.waitForFunction(() => window.mcpFixture.finishRead);
  await by("mcp-enabled-fixture").click();
  await status("pending");
  await page.evaluate(() => window.mcpFixture.finishRead());
  assert.equal(
    await by("mcp-runtime-status").getAttribute("data-state"),
    "pending",
  );
  await by("mcp-enabled-fixture").click();
  await status("pending");
  assert.deepEqual(
    await page.evaluate(() =>
      window.mcpFixture.writes.map((write) => write.version),
    ),
    ["1", "2"],
  );
  await by("mcp-server-fixture").getByTestId("mcp-details").click();
  await by("mcp-check").click();
  await by("mcp-check-result")
    .getByText(/上次检查通过/)
    .waitFor();
  await status("pending");
  assert.deepEqual(await page.evaluate(() => window.mcpFixture.checks), [
    "fixture",
  ]);
  await setState("alpha", { state: "refreshing" });
  await status("refreshing");
  await setState("alpha", {
    state: "partial",
    serverErrors: { serverA: "McpTimeout", serverB: "McpCatalogBudget" },
  });
  await status("partial");
  assert.match(
    await by("mcp-runtime-status").innerText(),
    /serverA.*McpTimeout.*serverB.*McpCatalogBudget/,
  );
  await setState("alpha", { state: "failed", code: "McpTimeout" });
  await status("failed");
  await by("mcp-back").click();
  await openRuntimeDetails();
  await by("mcp-enabled-fixture").click();
  await status("pending");
  await setState("alpha", { state: "ready" });
  await status("ready");
  await page
    .getByRole("region", { name: "当前会话 MCP 工具" })
    .getByText("mcp__fixture__lookup", { exact: true })
    .waitFor();
  await by("mcp-runtime-status")
    .getByText("当前会话已连接 MCP 服务并更新工具目录。", { exact: true })
    .waitFor();
  await closeSettings();

  await by("thread-beta").click();
  await start();
  await openSettings();
  await status("pending");
  await closeSettings();
  await by("thread-alpha").click();
  await openSettings();
  await status("ready");
  await page
    .getByRole("region", { name: "当前会话 MCP 工具" })
    .getByText("mcp__fixture__lookup", { exact: true })
    .waitFor();
  await closeSettings();
  await page.evaluate(() => {
    window.mcpFixture.invalid = true;
  });
  await setState("alpha", { state: "failed", code: "McpInvalidConfig" });
  await openSettings();
  await status("failed");
  await by("mcp-runtime-status")
    .getByText(/无法读取有效/)
    .waitFor();
  assert.deepEqual(await page.evaluate(() => window.mcpFixture.opens), [
    "alpha",
    "beta",
  ]);
  assert.deepEqual(errors, []);
  console.log(
    "MCP settings show independent live publication only, including stale reads and config failures.",
  );
} finally {
  await browser.close();
}
