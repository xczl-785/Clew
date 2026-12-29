// Full renderer entry with only a test-owned locale bridge and isolated wire/data.
// No real application profile, provider, files or approval actions are used.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
import { chromium } from "playwright-core";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
const cwd = fileURLToPath(new URL("../../", import.meta.url));
const out = process.env.CLEW_RENDERER_OUTPUT;
if (!out)
  throw Error("CLEW_RENDERER_OUTPUT must be an isolated evidence directory");
const bundle = path.join(out, "locale-renderer");
await mkdir(bundle, { recursive: true });
await build({
  absWorkingDir: cwd,
  plugins: [rendererStyles()],
  stdin: {
    contents: `import './src/renderer/index'; import {applyLanguage} from './src/renderer/i18n'; window.localeFixture = (locale) => applyLanguage({preference:locale,locale,source:'fixture',version:'fixture',writable:false});`,
    resolveDir: cwd,
    loader: "tsx",
  },
  outfile: path.join(bundle, "index.js"),
  bundle: true,
  platform: "browser",
  jsx: "automatic",
  target: "chrome134",
  define: { "process.env.NODE_ENV": '"production"', __CLEW_UI_KIT__: "false" },
  logLevel: "silent",
});
await writeFile(
  path.join(bundle, "index.html"),
  await readFile(path.join(cwd, "src/renderer/index.html")),
);
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CHROME_BIN,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
  });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on("pageerror", (e) => {
    errors.push(e.message);
    console.error(e.message);
  });
  await page.addInitScript(() => {
    const p = { id: "fixture", name: "Presentation fixture", path: "/fixture" };
    let receiver,
      seq = 0;
    window.executionFixture = {
      emit: (frame) => receiver?.({ id: "fixture-session", frame }),
    };
    window.clew = {
      projects: async () => [p],
      readUI: async () => ({ theme: "light", drafts: {} }),
      saveUI: async () => {},
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => [],
      messageActions: async () => [],
      onFrame: (f) => {
        receiver = f;
        return () => {};
      },
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async () => ({ catalog: "x", project: "x" }),
      settings: async () => ({
        profiles: [
          { id: "fixture", model: "fixture", credentialStatus: "not_required" },
        ],
        defaultProfile: "fixture",
        permission: "ask",
        version: "1",
      }),
      openSession: async () => ({ id: "fixture-session", projectId: p.id }),
      send: async () => {
        for (const event of [
          { type: "turn_started" },
          { type: "input_recorded", content: "Review fixture content" },
          {
            type: "assistant_committed",
            content: "Review fixture ready. 原始消息不翻译。",
          },
        ])
          receiver?.({
            id: "fixture-session",
            frame: {
              kind: "event",
              seq: ++seq,
              event: {
                thread: "root",
                session: "runtime",
                turn: 1,
                step: 1,
                call: 1,
                ...event,
              },
            },
          });
      },
      childAgents: async () => ({ items: [], truncated: false }),
      collaborationView: async () => ({
        items: [],
        truncated: false,
        authority: "parent_runtime_view",
      }),
      permissionSnapshot: async () => ({
        default: "ask",
        version: "1",
        thread: null,
        active: null,
      }),
      reviewFiles: async () => ({
        kind: "git",
        truncated: false,
        files: [
          {
            path: "src/原始文件.ts",
            status: " M",
            staged: false,
            unstaged: true,
          },
        ],
      }),
      reviewPatch: async () => ({
        path: "src/原始文件.ts",
        patch:
          'diff --git a/src/原始文件.ts b/src/原始文件.ts\n--- a/src/原始文件.ts\n+++ b/src/原始文件.ts\n@@ -1 +1 @@\n-old\n+const 原文 = "unchanged payload";\n',
        binary: false,
        truncated: false,
      }),
      answer: async () => {
        throw Error("No approval action allowed in this presentation fixture");
      },
    };
  });
  await page.goto(pathToFileURL(path.join(bundle, "index.html")).href);
  await page.getByTestId("composer-input").fill("Review fixture content");
  await page.getByTestId("send").click();
  await page
    .getByText("Review fixture ready. 原始消息不翻译。", { exact: true })
    .waitFor();
  await page.evaluate(() =>
    window.executionFixture.emit({
      kind: "approval",
      request: {
        request_id: 11,
        tool: "apply_patch",
        arguments: { patch: "*** Update File: src/原始文件.ts" },
        reason: "Exact original reason 原因",
        host_scope: { network: true, readwrite: ["/fixture/原始文件.ts"] },
        scope: { network: true, readwrite: ["/fixture/原始文件.ts"] },
        extra_permissions: null,
        policy: null,
      },
    }),
  );
  for (const locale of ["en", "zh-Hant"]) {
    await page.evaluate((locale) => window.localeFixture(locale), locale);
    const english = locale === "en";
    await page
      .getByRole("group", {
        name: english ? "Operation awaiting approval" : "待核准的操作",
        exact: true,
      })
      .waitFor();
    const approval = page.locator(".approval-card");
    await approval
      .locator(".approval-card-details")
      .getByRole("button")
      .click();
    await approval
      .getByText(english ? "Host permission scope" : "宿主權限範圍", {
        exact: true,
      })
      .waitFor();
    assert.match(await approval.innerText(), /src\/原始文件.ts/);
    assert.match(await approval.innerText(), /Exact original reason 原因/);
    await page.getByTestId("thread-find-toggle").click();
    await page.getByTestId("thread-find-input").fill("Review fixture");
    await page
      .getByText(
        english
          ? "Searches displayed content only; tool titles, not payloads."
          : "僅搜尋目前已顯示內容；工具只搜尋標題。",
        { exact: true },
      )
      .waitFor();
    await page.screenshot({
      path: path.join(out, `b-approval-find-${locale}.png`),
    });
    await page.getByTestId("thread-find-close").click();
    const diffLabel = english ? "View diff" : "查看差異";
    const diffEntry = page.getByRole("button", {
      name: diffLabel,
      exact: true,
    });
    assert.equal(await diffEntry.getAttribute("title"), diffLabel);
    await diffEntry.click();
    await page
      .getByRole("complementary", {
        name: english ? "Review changes" : "改動審閱",
        exact: true,
      })
      .waitFor();
    await page.getByTestId("review-file").click();
    await page
      .getByRole("button", {
        name: english ? "Wrap lines" : "長行換行",
        exact: true,
      })
      .waitFor();
    assert.equal(
      await page.locator(".review-file-status").getAttribute("data-status"),
      "修改",
    );
    assert.equal(
      await page.locator(".review-file-status").innerText(),
      english ? "Modified" : "修改",
    );
    assert.match(
      await page.locator(".review-code").innerText(),
      /const 原文 = "unchanged payload";/,
    );
    await page
      .getByRole("button", {
        name: english ? "Comment on new line 1" : "為第 1 行寫回饋（新）",
        exact: true,
      })
      .click();
    await page
      .getByLabel(english ? "Feedback on new line 1" : "對 新 1 行的回饋", {
        exact: true,
      })
      .fill("Original feedback 草稿");
    await page
      .getByRole("button", {
        name: english ? "Add to conversation draft" : "加入對話草稿",
        exact: true,
      })
      .waitFor();
    for (const width of [1440, 980]) {
      await page.setViewportSize({ width, height: 900 });
      await page.waitForTimeout(150);
      assert(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
        "no document horizontal overflow",
      );
      assert(
        await page.evaluate(
          () => document.documentElement.scrollHeight <= innerHeight,
        ),
        "no document vertical overflow",
      );
      await page.screenshot({
        path: path.join(out, `b-review-${locale}-${width}.png`),
      });
    }
    await page
      .getByRole("button", { name: english ? "Cancel" : "取消", exact: true })
      .click();
    await page
      .getByRole("button", {
        name: english ? "Close review" : "關閉審閱",
        exact: true,
      })
      .click();
    await approval
      .locator(".approval-card-details")
      .getByRole("button")
      .click();
    await page.setViewportSize({ width: 1440, height: 900 });
  }
  assert.deepEqual(errors, []);
  console.log(
    "Execution locale real renderer PASS: English/Traditional Chinese Review, line note, find, approval; exact paths/diff/reason preserved; 1440/980 no document overflow.",
  );
} finally {
  await browser.close();
}
