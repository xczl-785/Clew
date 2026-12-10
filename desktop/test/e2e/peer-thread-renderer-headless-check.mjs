// Actual Desktop renderer, synthetic IPC only. No native window, real account or provider.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const bundled = await build({
  entryPoints: [desktop + "/src/renderer/index.tsx"],
  bundle: true,
  write: false,
  outdir: desktop,
  jsx: "automatic",
});
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL
    ? { executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL }
    : {}),
  args: ["--disable-background-networking"],
});
try {
  for (const pending of [false, true]) {
    const page = await browser.newPage({ locale: "zh-CN" });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/*", (route) =>
      route.request().url() === "http://peer.fixture.localhost/"
        ? route.fulfill({
            contentType: "text/html",
            body: '<!doctype html><meta charset="utf-8"><div id="root"></div>',
          })
        : route.abort(),
    );
    await page.goto("http://peer.fixture.localhost/");
    await page.evaluate((pending) => {
      const calls = [],
        listeners = [];
      window.qaCalls = calls;
      window.qaEmit = (n) => listeners.forEach((f) => f(n));
      const project = {
        id: "p",
        path: "/synthetic/project",
        name: "Synthetic",
      };
      const saved = {
        drafts: {},
        ...(pending
          ? {
              queuedDrafts: { "p:target": ["human first"] },
              queuedIds: { "p:target": ["human-id"] },
            }
          : {}),
      };
      const methods = {
        onFrame: (f) => {
          listeners.push(f);
          return () => {};
        },
        readUI: async () => saved,
        projects: async () => [project],
        settings: async () => ({
          profiles: [],
          defaultProfile: null,
          version: "1",
          permission: "ask",
        }),
        threads: async () => ({ threads: [], nextOffset: null }),
        catalogRevision: async () => ({ catalog: "1", project: "1" }),
        desktopSources: async () => [],
        modelSettings: async () => ({
          profiles: [],
          services: [],
          providers: [],
          version: "1",
        }),
        language: async () => ({
          locale: "zh-Hans",
          preference: "auto",
          source: "system",
          version: "1",
          writable: true,
        }),
        claimPeerThread: async (...args) => {
          calls.push(args);
          return { accepted: true, status: "started" };
        },
      };
      window.clew = new Proxy(methods, {
        get: (target, key) =>
          target[key] ??
          (String(key).startsWith("on") ? () => () => {} : async () => ({})),
      });
    }, pending);
    for (const file of bundled.outputFiles)
      if (file.path.endsWith(".css"))
        await page.addStyleTag({ content: file.text });
    await page.addScriptTag({
      content: bundled.outputFiles.find((f) => f.path.endsWith(".js")).text,
    });
    await page.getByTestId("composer-input").waitFor();
    await page.evaluate(() =>
      window.qaEmit({
        id: "hidden-target",
        frame: {
          kind: "event",
          seq: 1,
          event: {
            type: "peer_thread_offer",
            dispatch_id: "d",
            project_id: "p",
            thread: "target",
          },
        },
      }),
    );
    await page.waitForTimeout(100);
    assert.deepEqual(
      await page.evaluate(() => window.qaCalls),
      pending ? [] : [["hidden-target", "d"]],
    );
    assert.equal(await page.getByTestId("composer-input").inputValue(), "");
    assert.deepEqual(errors, []);
    await page.close();
  }
  for (const entry of ["notification", "sidebar"]) {
    const page = await browser.newPage({ locale: "zh-CN" });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("**/*", (route) =>
      route.request().url() === "http://peer.fixture.localhost/"
        ? route.fulfill({
            contentType: "text/html",
            body: '<!doctype html><meta charset="utf-8"><div id="root"></div>',
          })
        : route.abort(),
    );
    await page.goto("http://peer.fixture.localhost/");
    const coldThreadId = "thread-peer-0f66a19f7d0930b880497eac728dc6194ceb1857";
    await page.evaluate((coldThreadId) => {
      const calls = [],
        listeners = [];
      let notificationOpen;
      window.qaClipboard = { blocked: false, writes: [], historyReads: 0 };
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: {
          writeText: async (text) => {
            if (window.qaClipboard.blocked) throw Error("fixture denied");
            window.qaClipboard.writes.push(text);
          },
        },
      });
      // Never write to the real system clipboard, including when copy is denied.
      document.execCommand = () => false;
      window.qaNotification = (target) => notificationOpen?.(target);
      window.qaCalls = calls;
      window.qaEmit = (n) => listeners.forEach((f) => f(n));
      const project = {
        id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        path: "/synthetic/project",
        name: "Synthetic",
      };
      const methods = {
        onFrame: (f) => {
          listeners.push(f);
          return () => {};
        },
        onNotificationOpen: (cb) => {
          notificationOpen = cb;
          return () => {
            notificationOpen = undefined;
          };
        },
        readUI: async () => ({
          drafts: {},
          peerThreads: false, // legacy opt-out; no longer read by Desktop
          lastView: {
            projectId: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            threadId: "target",
          },
        }),
        projects: async () => [project],
        settings: async () => ({
          profiles: [],
          defaultProfile: null,
          version: "1",
          permission: "ask",
        }),
        threads: async () => ({
          threads: [
            { id: "target", title: "Target" },
            { id: "source", title: "Source" },
            { id: coldThreadId, title: "Cold peer target" },
          ],
          nextOffset: null,
        }),
        modelSettings: async () => ({
          profiles: [],
          services: [],
          providers: [],
          version: "1",
        }),
        collaborationView: async () => ({ items: [], truncated: false }),
        fileCandidates: async () => ({ status: "ready", items: [] }),
        sessionPermission: async () => ({ mode: "ask" }),
        childAgents: async () => ({ items: [] }),
        projectFileCandidates: async () => ({ status: "ready", items: [] }),
        threadPermission: async () => ({ mode: "ask" }),
        history: async () => {
          window.qaClipboard.historyReads++;
          return { entries: [], before: null, archiveState: "active" };
        },
        archiveState: async () => "active",
        catalogRevision: async () => ({ catalog: "1", project: "1" }),
        desktopSources: async () => [],
        language: async () => ({
          locale: "zh-Hans",
          preference: "auto",
          source: "system",
          version: "1",
          writable: true,
        }),
        peerInbox: async (p, t) => {
          calls.push(["inbox", p, t]);
          return {
            items:
              t === "target"
                ? [
                    {
                      id: "peer:passive",
                      kind: "peer_thread",
                      text: "Synthetic passive note",
                      source_thread_id: "source",
                      source_title: "Source",
                      source_workspace: project.path,
                      passive: true,
                    },
                  ]
                : [],
          };
        },
        peerThreadTarget: async (t, r) => {
          calls.push(["navigate", t, r]);
          return {
            project,
            threadId: t,
            session: {
              id: t === "target" ? "hidden-target" : "source-sid",
              projectId: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              threadId: t,
              restored: null,
            },
          };
        },
        approvePeerWorkspace: async (...args) => {
          calls.push(["approval", ...args]);
        },
      };
      window.clew = new Proxy(methods, {
        get: (target, key) =>
          target[key] ??
          (String(key).startsWith("on")
            ? () => () => {}
            : async (...args) => {
                calls.push([key, ...args]);
                return {};
              }),
      });
    }, coldThreadId);
    for (const file of bundled.outputFiles)
      if (file.path.endsWith(".css"))
        await page.addStyleTag({ content: file.text });
    await page.addScriptTag({
      content: bundled.outputFiles.find((f) => f.path.endsWith(".js")).text,
    });
    await page.waitForTimeout(500);
    await page.getByTestId("peer-thread-message").waitFor({ timeout: 1500 });
    assert.match(
      await page.getByTestId("peer-thread-message").innerText(),
      /尚未送入运行轮/,
    );
    assert.equal(
      (await page.evaluate(() => window.qaCalls)).some((c) =>
        ["open", "start", "claimPeerThread"].includes(c[0]),
      ),
      false,
    );
    if (entry === "sidebar") {
      const editor = page.getByTestId("composer-input");
      await editor.fill("unchanged draft");
      const row = page.getByTestId("thread-" + coldThreadId);
      const trigger = row.locator("..").getByRole("button", {
        name: "整理会话 Cold peer target",
      });
      const before = await page.evaluate(() => [
        window.qaClipboard.historyReads,
        window.qaCalls.length,
      ]);
      const copyAction = page.getByRole("menuitem", {
        name: "复制会话 ID",
        exact: true,
      });
      await trigger.click();
      await copyAction.click();
      await page.getByText("已复制会话 ID", { exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(() => window.qaClipboard.writes), [
        coldThreadId,
      ]);
      assert.ok(await trigger.evaluate((el) => el === document.activeElement));

      await page.evaluate(() => {
        window.qaClipboard.blocked = true;
      });
      await row.press("Shift+F10");
      await copyAction.press("Enter");
      await page.getByText("未能复制会话 ID", { exact: true }).waitFor();
      assert.ok(await row.evaluate((el) => el === document.activeElement));
      assert.deepEqual(
        await page.evaluate(() => [
          window.qaClipboard.historyReads,
          window.qaCalls.length,
        ]),
        before,
      );
      assert.equal(
        await page.getByTestId("thread-target").getAttribute("aria-current"),
        "page",
      );
      assert.equal(await editor.inputValue(), "unchanged draft");
      await editor.fill("");
      await page
        .getByTestId("catalog-notice")
        .getByRole("button", { name: "关闭操作提示" })
        .click();
      console.log(
        "PASS actual renderer: full cold-thread ID copied, no navigation/open, focus and draft preserved, clipboard denial visible",
      );
    }
    await page
      .getByRole("button", { name: "打开来源会话", exact: true })
      .click();
    await page.waitForTimeout(250);
    await page.evaluate(() =>
      window.qaEmit({
        id: "source-sid",
        frame: {
          kind: "event",
          seq: 1,
          event: {
            type: "peer_workspace_approval",
            request_id: "approval-one",
            source_thread_id: "source",
            repo: String.raw`\\?\D:\Fixture\plain directory`,
          },
        },
      }),
    );
    await page.waitForTimeout(100);
    const folderCard = page.getByRole("region", { name: "跨会话目录审批" });
    await folderCard.waitFor({ timeout: 1500 });
    assert.equal(
      await folderCard.locator("code").textContent(),
      String.raw`D:\Fixture\plain directory`,
    );
    assert.equal(
      await folderCard.getByText("待审批", { exact: true }).count(),
      1,
    );
    const dayStyles = await folderCard.evaluate((node) => ({
      borderWidth: getComputedStyle(node).borderInlineStartWidth,
      radius: getComputedStyle(node).borderRadius,
    }));
    assert.deepEqual(dayStyles, { borderWidth: "3px", radius: "12px" });
    await folderCard
      .getByRole("button", { name: "登记并创建", exact: true })
      .click();
    assert.deepEqual(
      (await page.evaluate(() => window.qaCalls)).filter(
        (c) => c[0] === "approval",
      ),
      [["approval", "source-sid", "approval-one", true]],
    );
    await page.evaluate(() =>
      window.qaEmit({
        id: "source-sid",
        frame: {
          kind: "event",
          seq: 2,
          event: {
            type: "peer_workspace_approval_closed",
            request_id: "approval-one",
          },
        },
      }),
    );
    await page
      .getByRole("region", { name: "跨会话目录审批" })
      .waitFor({ state: "detached" });
    await page.evaluate(() =>
      window.qaEmit({
        id: "source-sid",
        frame: {
          kind: "event",
          seq: 3,
          event: {
            type: "peer_workspace_approval",
            request_id: "approval-two",
            source_thread_id: "source",
            repo: String.raw`\\?\UNC\fixture\share\folder`,
          },
        },
      }),
    );
    await folderCard.waitFor({ timeout: 1500 });
    assert.equal(
      await folderCard.locator("code").textContent(),
      String.raw`\\fixture\share\folder`,
    );
    await folderCard.getByRole("button", { name: "拒绝", exact: true }).click();
    assert.deepEqual(
      (await page.evaluate(() => window.qaCalls))
        .filter((c) => c[0] === "approval")
        .at(-1),
      ["approval", "source-sid", "approval-two", false],
    );
    await page.evaluate(() =>
      window.qaEmit({
        id: "source-sid",
        frame: {
          kind: "event",
          seq: 4,
          event: {
            type: "peer_workspace_approval_closed",
            request_id: "approval-two",
          },
        },
      }),
    );
    await page
      .getByRole("region", { name: "跨会话目录审批" })
      .waitFor({ state: "detached" });
    // B is a previously viewed historical record, not the selected live writer.
    // The Rust Ask can arrive before its turn_started trace; neither frame
    // turns an approval on by itself or navigates away from the active source.
    await page.evaluate(() => {
      const send = (frame) => window.qaEmit({ id: "hidden-target", frame });
      send({
        kind: "event",
        seq: 1,
        event: {
          type: "peer_thread_offer",
          dispatch_id: "d-command",
          project_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          thread: "target",
        },
      });
      send({
        kind: "approval",
        request: {
          request_id: 21,
          thread_id: "target",
          session_id: "target-runtime",
          turn: 1,
          step: 1,
          call: 3,
          tool: "run_command",
          arguments: { command: "echo fixture", cwd: "/synthetic/project" },
          reason: "Target command requires approval",
          command_policy_reason: null,
        },
      });
      send({
        kind: "event",
        seq: 2,
        event: {
          type: "turn_started",
          thread: "target",
          session: "target-runtime",
          turn: 1,
          trigger: "peer_thread",
        },
      });
    });
    const targetRow = page.getByTestId("thread-target");
    await targetRow
      .locator('[data-activity="approval"]')
      .waitFor({ timeout: 2500 });
    assert.equal(await page.getByTestId("approve-once").count(), 0);
    assert.equal(
      (await page.evaluate(() => window.qaCalls)).some(
        (c) => c[0] === "approve",
      ),
      false,
    );
    assert.equal(
      await page.getByTestId("thread-source").getAttribute("aria-current"),
      "page",
    );
    // Both explicit navigation routes adopt B's writer, not a new session.
    if (entry === "sidebar") await targetRow.click();
    else
      await page.evaluate(() =>
        window.qaNotification({
          projectId: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          threadId: "target",
        }),
      );
    await page.getByTestId("approve-once").waitFor({ timeout: 2500 });
    assert.match(
      await page.getByRole("group", { name: "待审批的操作" }).innerText(),
      /Target command requires approval/,
    );
    assert.equal(
      (await page.evaluate(() => window.qaCalls)).some(
        (c) => c[0] === "approve",
      ),
      false,
    );
    await page
      .getByTestId(entry === "sidebar" ? "approve-deny" : "approve-once")
      .click();
    assert.deepEqual(
      (await page.evaluate(() => window.qaCalls)).filter(
        (c) => c[0] === "approve",
      ),
      [["approve", "hidden-target", 21, entry === "sidebar" ? "deny" : "once"]],
    );
    await page.getByTestId("approve-once").waitFor({ state: "detached" });
    console.log(
      `PASS actual renderer: hidden target Ask badged, ${entry} visits existing writer; only explicit decision applies to exact target request`,
    );
    // Legacy false does not hide passive messages; settings no longer contains
    // an opt-out. Navigating settings must not cancel a live approval request.
    await page.evaluate(() =>
      window.qaEmit({
        id: "hidden-target",
        frame: {
          kind: "event",
          seq: 3,
          event: {
            type: "peer_workspace_approval",
            source_thread_id: "target",
            request_id: "held-through-settings",
            repo: "/synthetic/unregistered",
          },
        },
      }),
    );
    const pendingWorkspace = page.getByRole("region", {
      name: "跨会话目录审批",
    });
    await pendingWorkspace.waitFor({ timeout: 2500 });
    await page.getByTestId("settings").click();
    await page.getByRole("tab", { name: "通用", exact: true }).click();
    assert.equal(await page.getByTestId("settings-peer-threads").count(), 0);
    await page.getByTestId("settings-back").click();
    await page.getByTestId("settings-page").waitFor({ state: "detached" });
    assert.equal(
      await page.getByTestId("thread-target").getAttribute("aria-current"),
      "page",
    );
    await pendingWorkspace.waitFor();
    await page.evaluate(() =>
      window.qaEmit({
        id: "hidden-target",
        frame: { kind: "disconnected", reason: "fixture closed" },
      }),
    );
    await pendingWorkspace.waitFor({ state: "detached" });
    console.log(
      "PASS actual renderer: legacy false ignored, no opt-out, pending approval survives settings and clears on disconnect",
    );
    await page.close();
    console.log(
      "PASS actual renderer: passive inbox without wake, exact source navigation, shared approval card with drive/UNC path display and exact approve/deny",
    );
  }
  console.log(
    "PASS actual renderer: hidden target claims only without persisted human FIFO; no selection or draft change",
  );
} finally {
  await browser.close();
}
