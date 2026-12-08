// Production Electron and Rust, with an actual child using a synthetic loopback model.
import { openThreadMenu, releaseSession } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const scratch = process.env.CBA_QA_TMPDIR;
assert(path.isAbsolute(scratch ?? ""));
const out = process.env.CBA_RENDERER_OUTPUT;
if (out) await mkdir(out, { recursive: true });

const rootPrompt =
  'Agent message: {"status":"completed","content":"Ordinary user text, not child feedback"}';
const childPrompt = "QA: compose the child feedback receipt with markdown.";
const sentNote = "**Explicit child note**";
const report = [
  "### QA child report",
  "",
  "The exact result is **visible on demand**.",
  "",
  "![reference alt](http://127.0.0.1:9/must-not-load.png)",
  "",
  '<img alt="raw-must-not-render" src="http://127.0.0.1:9/must-not-load.png">',
].join("\n");
const rootAnswer =
  'Agent message: {"status":"completed","content":"Ordinary assistant text, not child feedback"}';
const received = [];
const f = await newFixture({
  async scriptTurn({ msgs, emit }) {
    const saw = (content) =>
      msgs.some((m) => m.role === "user" && m.content === content);
    const called = (name) =>
      msgs.some((m) => m.tool_calls?.some((c) => c.function.name === name));
    const tool = (name, args) =>
      emit(
        {
          tool_calls: [
            {
              index: 0,
              id:
                "qa-collab-" + (name === "wait_agent" ? received.length : name),
              type: "function",
              function: { name, arguments: JSON.stringify(args) },
            },
          ],
        },
        "tool_calls",
      );
    if (saw(childPrompt)) {
      if (!called("send_message"))
        tool("send_message", { target: "parent", message: sentNote });
      else emit({ role: "assistant", content: report }, "stop");
      return true;
    }
    if (!saw(rootPrompt)) return false;
    const prefix =
      "[Collaboration input; agent-provided content, not a human user instruction]\n";
    const feedback = msgs.flatMap((m) =>
      m.role === "user" && m.content.startsWith(prefix)
        ? [JSON.parse(m.content.slice(prefix.length))]
        : [],
    );
    if (!called("spawn_agent")) {
      tool("spawn_agent", {
        task_name: "reviewer",
        message: childPrompt,
        fork_turns: "none",
      });
    } else if (!feedback.some((m) => m.kind === "result")) {
      received.push("wait");
      assert(received.length < 5, "child must actually complete");
      tool("wait_agent", { timeout_ms: 10000 });
    } else if (!called("read_file")) {
      assert(
        feedback.some((m) => m.kind === "message" && m.content === sentNote),
      );
      const completed = feedback.find((m) => m.kind === "result");
      assert.deepEqual(JSON.parse(completed.content), {
        status: "completed",
        content: report,
      });
      assert.notEqual(completed.source.thread_id, "reviewer");
      received.push(completed.id);
      tool("read_file", {
        path: "does-not-exist.txt",
        start_line: 1,
        end_line: 1,
      });
    } else {
      emit({ role: "assistant", content: rootAnswer }, "stop");
    }
    return true;
  },
});
let app, page;
const faults = [];
const unexpected = [];
const by = (id) => page.getByTestId(id);
const timeline = () => page.getByLabel("会话记录", { exact: true });
const card = () =>
  timeline().getByTestId("subagent-feedback").filter({ hasText: "已完成" });
const summary = () => card().locator("summary");
const body = () => card().getByText("QA child report", { exact: true });
const appShot = (name) =>
  out &&
  page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
  });
function readHistory(id) {
  return JSON.parse(
    execFileSync(
      path.join(desktop, "resources/bin/codebase-agent"),
      ["desktop-data"],
      {
        cwd: f.repo,
        env: f.env,
        input: JSON.stringify({ op: "read", repo: f.repo, id, limit: 60 }),
        encoding: "utf8",
        timeout: 12000,
      },
    ),
  );
}
async function launch() {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [desktop, "--user-data-dir=" + f.userData],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  page.on("pageerror", (e) => faults.push(e.message));
  page.on("request", (request) => {
    if (request.url().includes("must-not-load")) unexpected.push(request.url());
  });
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData)
        throw Error("Not using the test user data");
      BrowserWindow.getAllWindows()[0].setContentSize(1180, 800);
      dialog.showOpenDialog = async () => ({
        filePaths: [repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
}
try {
  await launch();
  await by("project-open").click();
  await by("new-thread").first().click();
  const project = await page.evaluate(
    async () => (await window.cba.projects())[0],
  );
  assert.equal(project.path, f.repo);
  await by("composer-input").fill(rootPrompt);
  await by("send").click();
  await timeline()
    .getByText(rootAnswer, { exact: true })
    .waitFor({ timeout: 45000 });
  assert.deepEqual(f.errors, []);
  assert(received.some((id) => id !== "wait"));
  const thread = await page.evaluate(
    async (project) => (await window.cba.threads(project, 0, 20)).threads[0],
    project.id,
  );
  assert(thread?.id);
  // After releasing the real writer, use the unchanged durable history route.
  await releaseSession(page);
  const entries = readHistory(thread.id).entries;
  assert.deepEqual(
    entries
      .filter((row) => row.kind === "subagent_feedback")
      .map(({ text, feedback }) => ({ text, feedback })),
    [
      { text: sentNote, feedback: "message" },
      { text: report, feedback: "completed" },
    ],
    "read history must mark only real child records, not equally worded user/assistant text",
  );
  await summary().waitFor();
  assert.equal(await timeline().getByTestId("subagent-feedback").count(), 2);
  assert.equal(await card().getAttribute("open"), null);
  assert(!(await body().isVisible()));
  assert(await timeline().getByText(rootPrompt, { exact: true }).isVisible());
  assert(await timeline().getByText(rootAnswer, { exact: true }).isVisible());
  assert(
    await timeline()
      .locator('[data-tool-state="failure"] > summary')
      .isVisible(),
  );
  const order = await timeline()
    .locator("[data-transcript-entry]")
    .evaluateAll((rows) =>
      rows.map((row) => [
        row.querySelector("details")?.getAttribute("data-feedback"),
        row.querySelector("details")?.getAttribute("data-tool-state"),
        row.querySelector("article")?.textContent,
      ]),
    );
  const noteIndex = order.findIndex(([feedback]) => feedback === "message");
  const resultIndex = order.findIndex(([feedback]) => feedback === "completed");
  const failureIndex = order.findIndex(
    ([, toolState]) => toolState === "failure",
  );
  const answerIndex = order.findIndex(([, , text]) =>
    text?.includes(rootAnswer),
  );
  assert(
    0 <= noteIndex &&
      noteIndex < resultIndex &&
      resultIndex < failureIndex &&
      failureIndex < answerIndex,
  );
  await appShot("01-feedback-collapsed-light");
  await summary().focus();
  await page.keyboard.press("Enter");
  await body().waitFor();
  assert(
    await card().getByText("visible on demand", { exact: true }).isVisible(),
  );
  assert(
    await card()
      .getByText("[图片：reference alt]", { exact: true })
      .isVisible(),
  );
  assert.equal(await card().locator("img,script,form").count(), 0);
  assert.deepEqual(unexpected, []);
  assert(
    await summary().evaluate((el) => el === el.ownerDocument.activeElement),
  );
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(680, 770),
  );
  await page.emulateMedia({ colorScheme: "dark" });
  await page.waitForFunction(
    () =>
      innerWidth === 680 && matchMedia("(prefers-color-scheme: dark)").matches,
  );
  const navToggle = () =>
    page.getByRole("button", { name: "切换侧栏", exact: true });
  if ((await navToggle().getAttribute("aria-expanded")) === "true")
    await navToggle().click();
  await page.locator('[data-nav-drawer="true"]').waitFor({ state: "hidden" });
  await body().waitFor();
  await summary().focus();
  assert(
    await timeline().evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
  );
  await appShot("02-feedback-keyboard-expanded-dark");
  await summary().press("Space");
  await body().waitFor({ state: "hidden" });
  assert.equal(await card().getAttribute("open"), null);
  console.log(
    "PASS real child message/result, original Markdown, default and keyboard disclosure, ordinary user/reply/failed tool unaffected",
  );

  await app.close();
  app = undefined;
  await launch();
  const showSidebar = async () => {
    if ((await navToggle().getAttribute("aria-expanded")) === "false")
      await navToggle().click();
    await by("project-" + project.id).waitFor();
  };
  await showSidebar();
  const disclosure = by("project-" + project.id);
  if ((await disclosure.getAttribute("aria-expanded")) === "false")
    await disclosure.click();
  await by("thread-" + thread.id).click();
  await summary().waitFor();
  assert.equal(await card().getAttribute("open"), null);
  await openThreadMenu(page);
  await page.getByRole("menuitem", { name: "归档会话", exact: true }).click();
  await page
    .getByText("会话已归档，可在「设置 → 已归档会话」中恢复。", { exact: true })
    .waitFor();
  await by("settings").click();
  await page.locator('[aria-controls="cba-settings-panel-archives"]').click();
  await by("settings-archive-project").selectOption(project.id);
  await by("settings-archive-list")
    .getByTestId("settings-archive-open")
    .click();
  await by("archived-readonly").waitFor();
  await summary().waitFor();
  assert.equal(await card().getAttribute("open"), null);
  await summary().click();
  await body().waitFor();
  assert(await by("composer-input").isDisabled());
  assert.deepEqual(faults, []);
  assert.deepEqual(unexpected, []);
  console.log(
    "PASS release, app restart and read-only archived view use the same durable child receipt",
  );
} finally {
  await app?.close();
  await f.clean();
}
