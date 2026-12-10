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
  {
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
    await page.evaluate(() => {
      const calls = [],
        listeners = [];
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
        readUI: async () => ({
          drafts: {},
          peerThreads: true,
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
        history: async (p, t) => ({
          entries: [],
          before: null,
          archiveState: "active",
        }),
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
              id: "source-sid",
              projectId: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              threadId: t,
              restored: null,
            },
          };
        },
        approvePeerWorkspace: async (...args) => {
          calls.push(["approval", ...args]);
        },
        setPeerThreads: async (value) => {
          calls.push(["preference", value]);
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
    });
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
            repo: "/synthetic/unregistered",
          },
        },
      }),
    );
    await page.waitForTimeout(100);
    await page
      .getByRole("region", { name: "跨会话目录审批" })
      .waitFor({ timeout: 1500 });
    await page.getByRole("button", { name: "登记并创建", exact: true }).click();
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
            repo: "/synthetic/other",
          },
        },
      }),
    );
    await page.getByRole("button", { name: "拒绝", exact: true }).click();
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
    await page.getByTestId("settings").click();
    await page.waitForTimeout(100);
    await page
      .getByRole("tab", { name: "通用", exact: true })
      .click({ timeout: 1500 });
    const toggle = page.getByTestId("settings-peer-threads");
    await toggle.waitFor();
    assert.equal(await toggle.isChecked(), true);
    await toggle.uncheck();
    assert.deepEqual(
      (await page.evaluate(() => window.qaCalls)).filter(
        (c) => c[0] === "preference",
      ),
      [["preference", false]],
    );
    assert.deepEqual(errors, []);
    await page.close();
    console.log(
      "PASS actual renderer: passive inbox without wake, exact source navigation, folder approve+deny/close and persisted opt-out click",
    );
  }
  console.log(
    "PASS actual renderer: hidden target claims only without persisted human FIFO; no selection or draft change",
  );
} finally {
  await browser.close();
}
