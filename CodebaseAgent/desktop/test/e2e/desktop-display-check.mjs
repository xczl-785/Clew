// Real Desktop app, matching Rust sidecar, isolated Git and loopback-only fixtures.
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
const web = "QA: propose a site";
const webAgain = "QA: re-propose exact site";
const bogus = "QA: inert tool-like text";
const bad = "QA: outside-worktree request";
const after = "Only in the recorded turn.";
const later = "Later change must not replace the snapshot.";
const requested = new Map();
const mark = (s) => console.log("PASS", s);
let visits = 0;
const guest = createServer((req, res) => {
  if (req.url === "/display") visits++;
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end("<title>Display candidate</title><p>Only upon user approval.</p>");
});
await new Promise((resolve) => guest.listen(0, "127.0.0.1", resolve));
const address = `http://127.0.0.1:${guest.address().port}/display`;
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
    if (![first, repeat, diff, web, webAgain, bad, changes].includes(user))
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
    const target =
      user === web || user === webAgain
        ? { kind: "web", url: address }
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
  await finish(web);
  assert.equal(requested.get(web).status, "awaiting_user");
  await by("desktop-display-link").waitFor();
  assert.equal(visits, 0, "agent is not network permission");
  assert.equal(
    await panel()
      .getByRole("tab", { name: /浏览器/ })
      .count(),
    0,
  );
  await side(second).click();
  assert.equal(await by("desktop-display-link").count(), 0);
  await side(first).click();
  await by("desktop-display-link")
    .getByRole("button", { name: "在浏览器中打开" })
    .click();
  const browserTab = panel().getByRole("tab", { name: /^浏览器/ });
  await browserTab.waitFor();
  await page.waitForFunction(() =>
    document
      .querySelector(".right-workspace [role=tab][aria-selected=true]")
      ?.textContent.includes("浏览器"),
  );
  for (let i = 0; i < 100 && visits === 0; i++)
    await new Promise((r) => setTimeout(r, 25));
  assert.equal(visits, 1);
  await hideWorkspace();
  await begin(webAgain);
  await finish(webAgain);
  await by("desktop-display-link")
    .getByRole("button", { name: "在浏览器中打开" })
    .click();
  await browserTab.waitFor();
  assert.equal(await browserTab.count(), 1);
  assert.equal(visits, 1, "same live same-source page reused");
  mark(
    "model URL creates a scoped user action with no browser guest/traffic before click; no cross-talk and exact page reused",
  );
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
  if (app) await app.close().catch(() => {});
  guest.closeAllConnections();
  await new Promise((resolve) => guest.close(resolve));
  await rm(outside, { recursive: true, force: true });
  await f.clean();
}
