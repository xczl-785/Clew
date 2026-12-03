// Real Desktop app, matching Rust sidecar and isolated fixtures; optional anonymous public page.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { beforeText, newFixture, receipt } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const deferred = () => {
  let release;
  const wait = new Promise((resolve) => {
    release = resolve;
  });
  return { wait, release };
};
const allowA = deferred();
const allowChanges = deferred();
const first = "QA: create original display session A";
const second = "QA: another conversation B";
const repeat = "QA: repeat open of review";
const diff = "QA: request genuine recorded diff";
const changes = "QA: show current linked worktree changes";
const allowWeb = deferred();
const slowRelease = deferred();
const nextAfterStop = deferred();
const tryPublic = "QA: read the public example";
const deniedAuth = "QA: invalid address authority";
const deniedLocal = "QA: another local service must not open";
const bogus = "QA: inert tool-like text";
const bad = "QA: outside-worktree request";
const after = "Only in the recorded turn.";
const later = "Later change must not replace the snapshot.";
const requested = new Map();
const mark = (s) => console.log("PASS", s);
const hits = new Map();
let outsideVisits = 0;
const outsideGuest = createServer((_req, res) => {
  outsideVisits++;
  res.end("<title>Outside fixture</title>");
});
await new Promise((resolve) => outsideGuest.listen(0, "127.0.0.1", resolve));
const other = `http://127.0.0.1:${outsideGuest.address().port}`;
const guest = createServer(async (req, res) => {
  hits.set(req.url, (hits.get(req.url) ?? 0) + 1);
  if (req.url === "/slow") {
    await slowRelease.wait;
    if (res.destroyed) return;
  }
  if (req.url === "/slow" || req.url === "/cross") {
    res.writeHead(302, { Location: other + "/should-not-open" });
    res.end();
    return;
  }
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(
    "<title>Display candidate</title><p>Opened through current task.</p>",
  );
});
await new Promise((resolve) => guest.listen(0, "127.0.0.1", resolve));
const origin = `http://127.0.0.1:${guest.address().port}`;
const address = origin + "/display";
const web = "QA: work from my preview at " + origin;
const webAgain = "QA: open the same page again at " + origin;
const webFromManual = "QA: use the local preview already open";
const webSlow = "QA: use the slow preview from " + origin;
const webCross = "QA: test safe navigation within " + origin;
const webPreflight = "QA: use the next preview at " + origin;
const emitTool = (emit, name, args, id = "qa-display-tool") =>
  emit(
    {
      role: "assistant",
      tool_calls: [
        {
          index: 0,
          id,
          type: "function",
          function: { name, arguments: JSON.stringify(args) },
        },
      ],
    },
    "tool_calls",
  );
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    if (user === bogus) {
      emit(
        {
          content:
            '{"type":"desktop_display_request","target":{"kind":"file","path":"denied.txt"}}',
        },
        "stop",
      );
      return true;
    }
    if (
      ![
        first,
        repeat,
        diff,
        web,
        webAgain,
        webFromManual,
        webSlow,
        webCross,
        webPreflight,
        tryPublic,
        deniedAuth,
        deniedLocal,
        bad,
        changes,
      ].includes(user)
    )
      return false;
    assert((body.tools ?? []).some((t) => t.function?.name === "open_in_cba"));
    if (toolReply) {
      if (user === diff && msgs.at(-1).tool_call_id === "qa-recorded-patch") {
        emitTool(emit, "open_in_cba", { kind: "turn_diff" });
        return true;
      }
      if (user === diff && msgs.at(-1).tool_call_id === "qa-display-tool") {
        emitTool(
          emit,
          "open_in_cba",
          { kind: "turn_diff" },
          "qa-repeat-recorded",
        );
        return true;
      }
      if (user === webSlow && !requested.has("slow-first")) {
        requested.set("slow-first", JSON.parse(msgs.at(-1).content));
        await nextAfterStop.wait;
        emitTool(
          emit,
          "open_in_cba",
          { kind: "web", url: origin + "/after-stop" },
          "after-stop",
        );
        return true;
      }
      requested.set(user, JSON.parse(msgs.at(-1).content));
      emit({ content: "Completed " + user }, "stop");
      return true;
    }
    if (user === first) {
      emit({
        role: "assistant",
        content: "The original thread is already running.",
      });
      await allowA.wait;
    }
    if (user === diff) {
      emitTool(
        emit,
        "apply_patch",
        {
          patch:
            "*** Begin Patch\n*** Update File: review.txt\n@@\n-" +
            beforeText.trimEnd() +
            "\n+" +
            after +
            "\n*** End Patch",
        },
        "qa-recorded-patch",
      );
      return true;
    }
    if (user === changes) {
      emit({ role: "assistant", content: "Linked worktree request is live." });
      await allowChanges.wait;
    }
    if (user === web) {
      emit({ role: "assistant", content: "The webpage task is live in A." });
      await allowWeb.wait;
    }
    const urls = {
      [web]: address,
      [webAgain]: address,
      [webFromManual]: origin + "/from-manual",
      [tryPublic]: "https://example.com/",
      [deniedAuth]: "https://user@127.0.0.1:" + guest.address().port + "/never",
      [deniedLocal]: other + "/guess",
      [webSlow]: origin + "/slow",
      [webCross]: origin + "/cross",
      [webPreflight]: origin + "/before-stop",
    };
    const target = urls[user]
      ? { kind: "web", url: urls[user] }
      : user === changes
        ? { kind: "changes" }
        : { kind: "file", path: user === bad ? "escape.txt" : "review.txt" };
    emitTool(emit, "open_in_cba", target);
    return true;
  },
});
const outside = await mkdtemp(path.join(f.root, "outside-"));
await writeFile(path.join(outside, "outside.txt"), "never opened");
await symlink(
  path.join(outside, "outside.txt"),
  path.join(f.repo, "escape.txt"),
  "file",
);
let app, page;
const issues = [];
const by = (id) => page.getByTestId(id);
const panel = () => by("right-workspace");
const compose = () => by("composer-input");
const tab = (name, additional = {}) =>
  panel().getByRole("tab", { name, exact: true, ...additional });
const side = (title) => page.locator(".thread-row").filter({ hasText: title });
const begin = async (s) => {
  await compose().fill(s);
  await by("send").click();
};
const finish = (s) =>
  page.getByText("Completed " + s, { exact: true }).waitFor();
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const waitFor = async (predicate, label) => {
  for (let i = 0; i < 240; i++) {
    if (await predicate()) return;
    await delay(30);
  }
  throw Error("Timed out: " + label);
};
const nativeViews = () =>
  app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows().find(
      (w) => w.getParentWindow() === null,
    );
    return window.contentView.children
      .filter(
        (view) => view.webContents && view.webContents !== window.webContents,
      )
      .map((view) => ({
        id: view.webContents.id,
        url: view.webContents.getURL(),
        visible: view.getVisible(),
      }));
  });
const hideWorkspace = () =>
  panel()
    .getByRole("button", { name: /^(关闭右侧工作区|关闭审阅)$/ })
    .click();
try {
  app = await _electron.launch({
    executablePath:
      process.env.CBA_QA_ELECTRON ?? createRequire(import.meta.url)("electron"),
    args: [
      ...(!process.env.CBA_QA_ELECTRON ? [desktop] : []),
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => issues.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      const window = BrowserWindow.getAllWindows()[0];
      window.setContentSize(1320, 840);
      window.show();
      let picks = 0;
      dialog.showOpenDialog = async () => ({
        filePaths: [picks++ ? f.worktree : f.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo, worktree: f.worktree },
  );
  await by("project-open").click();
  await page
    .locator(".nav-project-row[aria-current=true]")
    .filter({
      hasText: path.basename(f.repo),
    })
    .waitFor();

  await begin(second);
  await page.getByText(receipt, { exact: true }).waitFor();
  await by("new-thread").first().click();
  await begin(first);
  await page
    .getByText("The original thread is already running.", { exact: true })
    .waitFor();
  await page.waitForFunction(
    (label) =>
      [...document.querySelectorAll(".thread-row")].some(
        (el) =>
          el.textContent.includes(label) &&
          el.dataset.testid.startsWith("thread-"),
      ),
    first,
  );
  await side(second).click();
  await compose().fill("Progress on B must not change.");
  await by("right-workspace-toggle").click();
  await tab("新标签页", { selected: true }).waitFor();
  await compose().focus();
  allowA.release();
  await new Promise((resolve, reject) => {
    const deadline = setTimeout(() => {
      clearInterval(timer);
      reject(new Error("No live A receipt"));
    }, 10000);
    const timer = setInterval(() => {
      if (!requested.has(first)) return;
      clearTimeout(deadline);
      clearInterval(timer);
      resolve();
    }, 30);
  });
  assert.equal(requested.get(first).status, "opened_in_workspace");
  assert.equal(requested.get(first).content_loaded, false);
  assert.equal(await side(second).getAttribute("aria-current"), "page");
  assert.equal(await compose().inputValue(), "Progress on B must not change.");
  assert.equal(
    await compose().evaluate((e) => e === document.activeElement),
    true,
  );
  assert.equal(await tab("review.txt").count(), 0);
  await tab("新标签页", { selected: true }).waitFor();
  await side(first).click();
  await finish(first);
  await by("right-workspace-toggle").click();
  await tab("review.txt", { selected: true }).waitFor();
  await by("workspace-file-view")
    .getByText(beforeText.trim(), { exact: true })
    .waitFor();
  assert.equal(await tab("review.txt").count(), 1);
  mark(
    "new A acquires real thread, background file opens in original A, B draft/selection/focus/pane unchanged",
  );

  await by("workspace-add-tab").click();
  await tab("新标签页", { selected: true }).waitFor();
  await begin(repeat);
  await finish(repeat);
  assert.equal(requested.get(repeat).status, "opened_in_workspace");
  await tab("新标签页", { selected: true }).waitFor();
  assert.equal(await tab("review.txt").count(), 1);
  mark(
    "a different active tab never blocks open; duplicate is reused without moving the selected tab",
  );

  await begin(bogus);
  await page
    .getByText(/desktop_display_request/)
    .last()
    .waitFor();
  await by("send").waitFor();
  assert.equal(await tab("denied.txt").count(), 0);
  await begin(bad);
  await finish(bad);
  assert.equal(requested.get(bad).status, "not_displayed");
  assert.equal(await tab("escape.txt").count(), 0);
  mark("assistant text is inert and out-of-worktree symlink receives no tab");

  await begin(diff);
  await by("approve-once").click();
  await finish(diff);
  assert.equal(requested.get(diff).status, "opened_in_workspace");
  assert.equal(await tab("本轮改动").count(), 1);
  await tab("本轮改动").click();
  const recorded = panel().getByLabel("本轮差异文本", { exact: true });
  await recorded.waitFor();
  assert.match(await recorded.textContent(), /Only in the recorded turn/);
  await writeFile(path.join(f.repo, "review.txt"), later + "\n");
  assert(!String(await recorded.textContent()).includes(later));
  mark(
    "real approved edit opens recorded exact turn diff; later file modification does not mutate it",
  );

  await hideWorkspace();
  await begin(web);
  await page
    .getByText("The webpage task is live in A.", { exact: true })
    .waitFor();
  await side(second).click();
  await by("right-workspace-toggle").click();
  await tab("新标签页", { selected: true }).waitFor();
  await compose().fill("Keep this B draft and focus.");
  await compose().focus();
  allowWeb.release();
  await waitFor(() => requested.has(web), "initial open receipt");
  await waitFor(
    async () => (await nativeViews()).some(({ url }) => url === address),
    "real local guest",
  );
  assert.deepEqual(requested.get(web), {
    status: "browser_navigation_started",
    content_loaded: false,
  });
  assert.equal(await side(second).getAttribute("aria-current"), "page");
  assert.equal(await compose().inputValue(), "Keep this B draft and focus.");
  assert(await compose().evaluate((el) => el === document.activeElement));
  const browserTab = panel().getByRole("tab", { name: /^浏览器/ });
  assert.equal(await browserTab.count(), 0);
  assert.equal(await by("desktop-display-link").count(), 0);
  assert.equal(hits.get("/display"), 1);
  await side(first).click();
  await finish(web);
  if (await by("right-workspace-toggle").isVisible())
    await by("right-workspace-toggle").click();
  await browserTab.first().waitFor();
  await begin(webAgain);
  await finish(webAgain);
  assert.deepEqual(requested.get(webAgain), {
    status: "browser_reused",
    content_loaded: false,
  });
  assert.equal(await browserTab.count(), 1);
  assert.equal(
    hits.get("/display"),
    1,
    "exact same source URL did not request again",
  );
  mark(
    "direct local URL opened in A while B stayed selected and focused, no card click, same tab reused",
  );

  await browserTab.first().click();
  const addressInput = by("browser-preview-address").filter({ visible: true });
  await addressInput.fill(address);
  await addressInput.press("Enter");
  await waitFor(() => hits.get("/display") === 2, "manual source local origin");
  await by("right-workspace")
    .getByRole("status")
    .filter({ hasText: "正在加载…" })
    .waitFor({ state: "hidden" });
  await begin(webFromManual);
  await finish(webFromManual);
  assert.equal(
    requested.get(webFromManual).status,
    "browser_navigation_started",
  );
  await waitFor(
    () => hits.get("/from-manual") === 1,
    "same user-opened local origin",
  );
  await waitFor(
    async () =>
      (await nativeViews()).some(({ url }) => url === origin + "/from-manual"),
    "same-origin guest commit",
  );
  for (const request of [deniedAuth, deniedLocal]) {
    await begin(request);
    await finish(request);
    assert.equal(requested.get(request).status, "not_displayed");
    assert.equal(
      requested.get(request).code,
      request === deniedAuth
        ? "invalid_display_target"
        : "browser_target_blocked",
    );
  }
  assert.equal(outsideVisits, 0);
  assert(!hits.has("/never"));
  await begin(webCross);
  await finish(webCross);
  assert.equal(requested.get(webCross).status, "browser_navigation_started");
  await waitFor(() => hits.get("/cross") === 1, "initial redirect response");
  await panel().getByRole("tab", { name: "浏览器 3", exact: true }).click();
  await panel().getByRole("alert").filter({ hasText: "地址" }).waitFor();
  assert.equal(outsideVisits, 0);
  mark(
    "manual source origin is accepted without naming it again; guessed local, credentials and redirects to another origin cannot fetch",
  );

  // Hold the tested guest's native setup before dispatch. The production
  // permission path is unchanged; this makes the ordering deterministic.
  await app.evaluate(({ session }) => {
    const original = session.fromPartition;
    session.fromPartition = function (...args) {
      const profile = original.apply(this, args);
      if (String(args[0]).startsWith("cba-preview-")) {
        session.fromPartition = original;
        const native = profile.setProxy.bind(profile);
        profile.setProxy = (...policy) =>
          new Promise((resolve, reject) => {
            globalThis.__qaReleaseBrowserProxy = () =>
              native(...policy).then(resolve, reject);
          });
      }
      return profile;
    };
  });
  const beforePending = (await nativeViews()).length;
  await begin(webPreflight);
  await by("browser-control-stop").waitFor();
  await waitFor(
    () => app.evaluate(() => !!globalThis.__qaReleaseBrowserProxy),
    "held guest setup",
  );
  await by("browser-control-stop").click();
  await finish(webPreflight);
  assert.equal(requested.get(webPreflight).code, "browser_stopped");
  assert.equal((await nativeViews()).length, beforePending);
  await app.evaluate(() => {
    globalThis.__qaReleaseBrowserProxy();
    delete globalThis.__qaReleaseBrowserProxy;
  });
  assert(!hits.has("/before-stop"));
  assert.equal(await browserTab.count(), beforePending);
  mark(
    "Stop before native navigation sends no HTTP request and leaves no late tab",
  );

  const beforeSlow = (await nativeViews()).length;
  await begin(webSlow);
  await waitFor(
    () => requested.has("slow-first"),
    "opening receipt for stop fixture",
  );
  assert.equal(
    requested.get("slow-first").status,
    "browser_navigation_started",
    JSON.stringify(requested.get("slow-first")),
  );
  await waitFor(() => hits.get("/slow") === 1, "slow fixture reached");
  await by("browser-control-stop").click();
  await by("browser-control-bar").waitFor({ state: "hidden" });
  slowRelease.release();
  nextAfterStop.release();
  await finish(webSlow);
  assert.deepEqual(requested.get("slow-first"), {
    status: "browser_navigation_started",
    content_loaded: false,
  });
  assert.equal(requested.get(webSlow).code, "browser_stopped");
  assert.equal(outsideVisits, 0);
  assert(!hits.has("/after-stop"));
  assert.equal((await nativeViews()).length, beforeSlow + 1);
  assert((await nativeViews()).some(({ url }) => url === address));
  mark(
    "trusted Stop revokes direct navigation before any browser_control call and blocks next open without discarding unrelated tabs",
  );

  if (process.env.CBA_QA_PUBLIC_HTTPS === "1") {
    await begin(tryPublic);
    await finish(tryPublic);
    assert.deepEqual(requested.get(tryPublic), {
      status: "browser_navigation_started",
      content_loaded: false,
    });
    await waitFor(
      async () =>
        (await nativeViews()).some(({ url }) => url === "https://example.com/"),
      "legitimate anonymous public guest",
    );
    assert.equal(await by("desktop-display-link").count(), 0);
    mark(
      "ordinary public HTTPS opened without click or user naming URL; receipt does not claim to read a page",
    );
  }
  await writeFile(
    path.join(f.worktree, "linked-only.txt"),
    "Visible only in the linked tree.\n",
  );
  await by("project-open").click();
  await page.getByRole("heading", { name: "新对话", exact: true }).waitFor();
  await begin(changes);
  await page
    .getByText("Linked worktree request is live.", { exact: true })
    .waitFor();
  await compose().focus();
  if (process.env.CBA_QA_CONTROL_FOREGROUND === "1") {
    // Only in the isolated test process. A remote/headless login session may
    // not give the test window OS foreground; exercise the real DOM focus
    // and passive opening branch without activating somebody's desktop.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0].isFocused = () => true;
    });
    await page.evaluate(() => {
      Object.defineProperty(document, "hasFocus", { value: () => true });
    });
  }
  const foreground =
    (await page.evaluate(() => document.hasFocus())) &&
    (await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].isFocused(),
    ));
  allowChanges.release();
  await finish(changes);
  assert.equal(
    await compose().evaluate((e) => e === document.activeElement),
    true,
  );

  assert(
    ["view_presented", "opened_in_workspace"].includes(
      requested.get(changes).status,
    ),
  );
  if (foreground) {
    assert.equal(requested.get(changes).status, "view_presented");
    assert(await panel().isVisible());
    mark(
      (process.env.CBA_QA_CONTROL_FOREGROUND === "1"
        ? "[controlled foreground signal] "
        : "") +
        "active wide window can show a closed workbench without taking composer focus",
    );
  }
  if (await by("right-workspace-toggle").isVisible())
    await by("right-workspace-toggle").click();
  await tab("更改", { selected: true }).waitFor();
  await panel().getByText("linked-only.txt", { exact: true }).waitFor();
  assert.equal(
    await panel().getByText("review.txt", { exact: true }).count(),
    0,
  );
  assert.equal(await browserTab.count(), 0);
  mark(
    "current changes resolve the registered linked worktree, not another project's review or browser",
  );
  assert.deepEqual(issues, []);
  assert.deepEqual(f.errors, []);
} catch (error) {
  console.error(
    "Fixture errors:",
    f.errors,
    "model calls:",
    f.seen,
    "renderer:",
    issues,
  );
  throw error;
} finally {
  allowA.release();
  allowChanges.release();
  allowWeb.release();
  slowRelease.release();
  nextAfterStop.release();
  if (app) await app.close().catch(() => {});
  guest.closeAllConnections();
  await new Promise((resolve) => guest.close(resolve));
  outsideGuest.closeAllConnections();
  await new Promise((resolve) => outsideGuest.close(resolve));
  await rm(outside, { recursive: true, force: true });
  await f.clean();
}
