// Production renderer and browser DOM. Host notices/window-state notifications
// are controlled; this is not evidence about native Guest or OS window focus.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: ["--disable-background-networking", "--no-first-run"],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1260, height: 800 },
  });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.addInitScript(() => {
    const project = {
      id: "a".repeat(32),
      name: "Display fixture",
      path: "/fixture",
    };
    let receive,
      display,
      restore,
      seq = 0,
      next = 0,
      scope;
    const acknowledgements = {};
    const event = (type, extra = {}) =>
      receive({
        id: "writer",
        frame: {
          kind: "event",
          seq: ++seq,
          event: {
            type,
            thread: "display-source",
            session: "runtime",
            turn: 1,
            ...extra,
          },
        },
      });
    window.displayFixture = {
      native: "visible",
      get scope() {
        return scope;
      },
      restore: () => restore(),
      query(target, overrides = {}) {
        const id = ++next;
        display({
          id,
          connection: "writer",
          projectId: project.id,
          thread: "display-source",
          session: "runtime",
          turn: 1,
          call: id,
          target,
          expiresAt: Date.now() + 6000,
          windowVisible: true,
          workspaceScope: scope,
          ...overrides,
        });
        return id;
      },
      ack: (id) => acknowledgements[id],
    };
    const review = { kind: "not-repo", files: [], truncated: false };
    window.clew = {
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async () => {},
      projects: async () => [project],
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async () => ({ catalog: "stable", project: "stable" }),
      archiveState: async () => "active",
      settings: async () => ({
        profiles: [
          { id: "fixture", model: "fixture", credentialStatus: "not_required" },
        ],
        defaultProfile: "fixture",
        permission: "ask",
        version: "local",
      }),
      fileCandidates: async () => ({ status: "empty", items: [] }),
      childAgents: async () => ({ items: [], truncated: false }),
      messageActions: async () => [],
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => [],
      onFrame: (f) => {
        receive = f;
        return () => {};
      },
      onDesktopDisplay: (f) => {
        display = f;
        return () => {};
      },
      claimDesktopDisplay: async () => true,
      acknowledgeDesktopDisplay: async (_sid, id, outcome) => {
        acknowledgements[id] = outcome;
      },
      workbenchWindowPresentation: async () => window.displayFixture.native,
      onWorkbenchRestored: (f) => {
        restore = f;
        return () => {};
      },
      workspaceFilesList: async () => ({ items: [], limited: false }),
      workspaceFilesPreview: async (_id, path) => ({
        kind: "text",
        text: "first\nsecond\nthird\nLine four of " + path + "\nfifth",
        size: 64,
      }),
      reviewFiles: async () => review,
      openSession: async () => ({ id: "writer", projectId: project.id }),
      send: async (_sid, text, _skills, _permission, id, source) => {
        scope = source;
        event("turn_started", { task_kind: "regular" });
        event("input_recorded", { content: text, input_id: id });
      },
      interrupt: async () => {
        event("turn_cancelled");
        event("turn_result", { outcome: "cancelled" });
      },
    };
  });
  const by = (id) => page.getByTestId(id);
  const panel = by("right-workspace");
  const closed = async () =>
    assert.equal(
      await panel.evaluate((el) => !!el?.open).catch(() => false),
      false,
    );
  const request = async (target, overrides = {}) => {
    const id = await page.evaluate(
      ({ target, overrides }) => window.displayFixture.query(target, overrides),
      { target, overrides },
    );
    await page.waitForFunction((id) => !!window.displayFixture.ack(id), id);
    return page.evaluate((id) => window.displayFixture.ack(id), id);
  };
  const open = (path, presentation, line) =>
    request({ kind: "file", path, presentation, line });
  const query = () =>
    request({ kind: "workspace", action: { action: "query" } });
  const activate = (id, line) =>
    request({
      kind: "workspace",
      action: { action: "activate", tab_id: id, line },
    });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  await by("composer-input").fill("fixture source turn");
  await by("send").click();
  await page.getByTestId("stop").waitFor();

  const { workspace: backdrop } = await open("prepared.txt", "background", 1);
  assert.equal(backdrop.status, "opened");
  assert.equal(backdrop.panel_visible, false);
  assert.equal((await query()).workspace.tabs[0].tab_id, backdrop.tab_id);
  await closed();

  const { workspace: shown } = await open("visible.txt", "show", 4);
  assert.equal(shown.panel_visible, true);
  assert.equal(shown.selected_tab_id, shown.tab_id);
  assert.equal(shown.line_status, "presented");
  await panel.getByText("Line four of visible.txt", { exact: true }).waitFor();
  const { workspace: missing } = await activate(shown.tab_id, 99);
  assert.equal(missing.status, "line_unavailable");

  // Check the existing user opener/close state, not CSS visibility alone.
  await panel
    .getByRole("button", { name: "关闭右侧工作区", exact: true })
    .click();
  await closed();
  await page.evaluate(() => {
    window.displayFixture.native = "minimized";
  });
  const { workspace: pending } = await open("after-restore.txt", "show", 4);
  assert.equal(pending.panel_visible, false);
  assert.equal(pending.presentation_pending, true, JSON.stringify(pending));
  await closed();
  await page.evaluate(() => {
    window.displayFixture.native = "visible";
    window.displayFixture.restore();
  });
  await panel
    .getByText("Line four of after-restore.txt", { exact: true })
    .waitFor();
  assert.equal((await query()).workspace.selected_tab_id, pending.tab_id);

  const { workspace: removed } = await request({
    kind: "workspace",
    action: { action: "close", tab_id: shown.tab_id },
  });
  assert.equal(removed.status, "closed");
  assert.equal(
    removed.tabs.some((tab) => tab.tab_id === shown.tab_id),
    false,
  );
  assert.equal((await activate(shown.tab_id)).workspace.status, "unknown_tab");

  await by("new-thread").click();
  await by("composer-input").fill("do not disturb this draft");
  const { workspace: behind } = await open("other-session.txt", "show", 1);
  assert.equal(behind.panel_visible, false);
  assert.equal(behind.presentation_reason, "background_conversation");
  assert.equal(
    await by("composer-input").inputValue(),
    "do not disturb this draft",
  );
  assert.equal(
    await by("composer-input").evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(
    await request(
      { kind: "changes", presentation: "show" },
      { session: "old-runtime" },
    ),
    "client_unavailable",
  );
  assert.equal(
    await request(
      { kind: "changes", presentation: "show" },
      { workspaceScope: "bogus" },
    ),
    "client_unavailable",
  );
  await by("thread-display-source").click();
  await closed();
  await page.setViewportSize({ width: 700, height: 800 });
  // A remembered visible sidebar becomes the narrow navigation drawer. Close
  // that real obstruction before testing the separate narrow-window policy.
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  if (await page.locator("[data-nav-drawer=true]").isVisible()) {
    await page.locator(".sidebar-toggle").click();
    await page.locator("[data-nav-drawer=true]").waitFor({ state: "hidden" });
  }
  const { workspace: narrow } = await open("too-narrow.txt", "show", 1);
  assert.equal(narrow.panel_visible, false);
  assert.equal(narrow.presentation_reason, "narrow_window");
  assert.equal(narrow.presentation_pending, undefined);
  await page.setViewportSize({ width: 750, height: 800 });
  const { workspace: threshold } = await open(
    "threshold-narrow.txt",
    "show",
    1,
  );
  assert.equal(threshold.presentation_reason, "narrow_window");
  assert.equal(threshold.panel_visible, false);
  await page.setViewportSize({ width: 1260, height: 800 });
  await closed();

  await by("stop").click();
  assert.equal(await open("after-stop.txt", "show", 4), "client_unavailable");
  assert.deepEqual(errors, []);
  console.log(
    "PASS production display routing: background/explicit show & line, narrow window, simulated native restore, tab close, cross-conversation focus, stale scope, Stop",
  );
} finally {
  await browser.close();
}
