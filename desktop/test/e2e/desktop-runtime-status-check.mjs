// Real Electron + matching stdio + controlled model. No user files/accounts.
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { readFile, writeFile, mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const out = process.env.CLEW_RENDERER_OUTPUT;
if (out) await mkdir(out, { recursive: true });
const gate = () => {
  let release;
  const promise = new Promise((r) => (release = r));
  return { promise, release };
};
const thinking = gate(),
  streamFinish = gate(),
  first = gate(),
  second = gate(),
  stopped = gate();
let attempts = 0;
const f = await newFixture({
  async scriptTurn({ user, emit }) {
    if (user === "STATUS seed") {
      await thinking.promise;
      emit({ role: "assistant", content: "STATUS first streamed content." });
      await streamFinish.promise;
    }
    emit(
      {
        role: "assistant",
        content: "Synthetic retained history. ".repeat(600),
      },
      "stop",
    );
    return true;
  },
  async scriptCompact({ body, res }) {
    attempts++;
    if (attempts === 1) {
      await first.promise;
      res.writeHead(503, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          error: { message: "synthetic unavailable", type: "server_error" },
        }),
      );
      return true;
    }
    if (attempts === 2) await second.promise;
    if (attempts === 3) await stopped.promise;
    const content = "Retained synthetic context.";
    if (body.stream) {
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.end(
        "data: " +
          JSON.stringify({
            id: "qa-compact",
            object: "chat.completion.chunk",
            created: 1,
            model: "qa-model",
            choices: [
              {
                index: 0,
                delta: { role: "assistant", content },
                finish_reason: "stop",
              },
            ],
          }) +
          "\n\ndata: [DONE]\n\n",
      );
    } else {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          id: "qa-compact",
          object: "chat.completion",
          created: 1,
          model: "qa-model",
          choices: [
            {
              index: 0,
              message: { role: "assistant", content },
              finish_reason: "stop",
            },
          ],
        }),
      );
    }
    return true;
  },
});
const configPath = path.join(f.home, ".clew/config.json");
const config = JSON.parse(await readFile(configPath, "utf8"));
config.models.profiles.qa.wait_notice_seconds = 1;
await writeFile(configPath, JSON.stringify(config));
let app, page;
const errors = [],
  marks = [];
const by = (id) => page.getByTestId(id);
const phase = () => by("runtime-status");
const timeline = () => page.locator(".timeline");
const checkpoint = () => by("context-compacted");
const navThread = (name) =>
  page
    .getByRole("navigation", { name: "项目与会话" })
    .getByText(name, { exact: true });
const phaseInTimeline = async () => {
  assert.equal(await phase().count(), 1);
  assert.equal(
    await phase().evaluate(
      (node) =>
        node.parentElement.matches(".transcript") &&
        !node.closest(".composer-wrap"),
    ),
    true,
    "live phase belongs to the conversation tail, not the composer toolbar",
  );
};
const withinTimeline = async (item) => {
  const [slot, viewport] = await Promise.all([
    item.boundingBox(),
    timeline().boundingBox(),
  ]);
  return (
    !!slot &&
    !!viewport &&
    slot.y >= viewport.y - 1 &&
    slot.y + slot.height <= viewport.y + viewport.height + 1
  );
};
const waitTail = () =>
  page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return t.scrollHeight - t.scrollTop - t.clientHeight < 3;
  });
async function send(text) {
  await by("composer-input").fill(text);
  await by("send").click();
}
try {
  const desktop = fileURLToPath(new URL("../..", import.meta.url));
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
    ],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  page.on("pageerror", (e) => errors.push(e.message));
  await by("project-open").waitFor();
  await app.evaluate(
    ({ app, dialog, BrowserWindow }, { repo, userData }) => {
      if (app.getPath("userData") !== userData) throw Error("not isolated");
      const w = BrowserWindow.getAllWindows()[0];
      w.hide();
      w.setContentSize(1180, 800);
      dialog.showOpenDialog = async () => ({
        filePaths: [repo],
        canceled: false,
      });
    },
    { repo: f.repo, userData: f.userData },
  );
  await page.evaluate(() => {
    window.qaFrames = [];
    window.clew.onFrame((f) => window.qaFrames.push(f));
  });
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await by("new-thread").first().click();
  await send("STATUS seed");
  await phase().getByText("正在思考", { exact: true }).waitFor();
  await phaseInTimeline();
  await navThread("STATUS seed").waitFor();
  await by("new-thread").first().click();
  await phase().waitFor({ state: "hidden" });
  await navThread("STATUS seed").click();
  await phase()
    .getByText(/正在思考|仍在等待/)
    .waitFor();
  await waitTail();
  if (out)
    await page.screenshot({
      path: path.join(out, "thinking-current-tail.png"),
    });
  await phase()
    .getByText(/仍在等待/)
    .waitFor();
  thinking.release();
  await timeline()
    .getByText("STATUS first streamed content.", { exact: true })
    .waitFor();
  await phase().waitFor({ state: "hidden" });
  assert(
    await page.evaluate(() =>
      window.qaFrames.some(
        (f) =>
          f.frame.event?.type === "preview" &&
          f.frame.event.text === "STATUS first streamed content.",
      ),
    ),
    "visible output came from real provider streaming, not a committed reply",
  );
  if (out)
    await page.screenshot({
      path: path.join(out, "streaming-without-stale-wait.png"),
    });
  streamFinish.release();
  marks.push(
    "real thinking / same-source switch / flowing output withdraws ordinary wait",
  );
  await page.waitForFunction(() =>
    window.qaFrames.some((f) => f.frame.event?.type === "turn_result"),
  );
  await by("send").waitFor();
  await send("/compact");
  await phase().getByText("正在压缩上下文", { exact: true }).waitFor();
  await page.waitForFunction(() =>
    window.qaFrames.some((f) => f.frame.event?.type === "compaction_started"),
  );
  await phase()
    .getByText(/压缩：.*仍在等待/)
    .waitFor();
  const frames = () =>
    page.evaluate(() =>
      window.qaFrames
        .filter((f) => f.frame.kind === "event")
        .map((f) => f.frame.event),
    );
  let facts = await frames();
  assert.equal(
    facts.filter((e) => e.type === "turn_started").at(-1).task_kind,
    "compact",
  );
  assert.equal(
    facts.find((e) => e.type === "compaction_wait_threshold").threshold_millis,
    1000,
  );
  await phaseInTimeline();
  await waitTail();

  assert(
    await withinTimeline(phase()),
    "following displays the phase inside the viewport",
  );
  if (out)
    await page.screenshot({
      path: path.join(out, "manual-compaction-wait.png"),
    });
  await timeline().evaluate((el) => (el.scrollTop = 45));
  await page.waitForFunction(() => {
    const t = document.querySelector(".timeline");
    return (
      t.scrollTop === 45 && t.scrollHeight - t.clientHeight - t.scrollTop > 120
    );
  });
  assert.equal(
    await withinTimeline(phase()),
    false,
    "reading old text does not pin the runtime status to the viewport",
  );
  first.release();
  await phase()
    .getByText(/压缩：.*准备重试.*1/)
    .waitFor();
  assert.equal(await timeline().evaluate((el) => el.scrollTop), 45);
  assert.equal(await withinTimeline(phase()), false);
  await by("thread-find-toggle").click();
  await by("thread-jump-latest").click();
  await waitTail();
  assert(
    await withinTimeline(phase()),
    "returning to latest reveals the current phase",
  );
  await page.keyboard.press("Escape");
  marks.push("manual compaction / slow threshold / reading anchor and follow");
  await phase()
    .getByText(/压缩：正在重试.*2/)
    .waitFor();
  facts = await frames();
  assert.equal(
    facts.find((e) => e.type === "compaction_retry_scheduled").failed_attempt,
    1,
  );
  assert.equal(
    facts.find((e) => e.type === "compaction_retry_started").attempt,
    2,
  );
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(680, 800),
  );
  await page.waitForFunction(() => window.innerWidth === 680);
  const drawer = page.getByRole("button", { name: "关闭侧栏", exact: true });
  if (await drawer.isVisible()) await drawer.click();
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth > innerWidth,
    ),
    false,
  );
  marks.push("compaction backoff / attempt 2 / narrow layout");
  second.release();
  await page.waitForFunction(() =>
    window.qaFrames.some(
      (f) =>
        f.frame.event?.type === "turn_result" &&
        f.frame.event.task_kind === "compact",
    ),
  );
  await phase().waitFor({ state: "hidden" });
  assert((await frames()).some((e) => e.type === "compaction_succeeded"));
  await checkpoint().getByText("上下文已压缩", { exact: true }).waitFor();
  assert.equal(
    await checkpoint().count(),
    1,
    "durable checkpoint is shown once before reopen",
  );
  await checkpoint().scrollIntoViewIfNeeded();
  assert(
    await withinTimeline(checkpoint()),
    "live checkpoint is visibly inside the conversation",
  );
  if (out)
    await page.screenshot({ path: path.join(out, "live-checkpoint.png") });
  await send("STATUS seed again");
  await page.waitForFunction(
    () =>
      window.qaFrames.filter((f) => f.frame.event?.type === "turn_result")
        .length === 3,
  );
  await by("send").waitFor();
  await send("/compact");
  await phase().getByText("正在压缩上下文", { exact: true }).waitFor();
  await by("stop").click();
  await page.waitForFunction(() =>
    window.qaFrames.some(
      (f) =>
        f.frame.event?.type === "turn_result" &&
        f.frame.event.task_kind === "compact" &&
        f.frame.event.outcome === "cancelled",
    ),
  );
  await phase().waitFor({ state: "hidden" });
  assert(
    (await frames()).some(
      (e) =>
        e.type === "turn_result" &&
        e.task_kind === "compact" &&
        e.outcome === "cancelled",
    ),
  );
  stopped.release();
  assert.equal(
    await checkpoint().count(),
    1,
    "cancelled compact must not invent another checkpoint",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await checkpoint().getByText("上下文已压缩", { exact: true }).waitFor();
  assert.equal(
    await checkpoint().count(),
    1,
    "reopening saved history replaces instead of duplicating the live fact",
  );
  assert.equal(await phase().count(), 0);
  const scope = await checkpoint().evaluate(
    (node) =>
      node.closest("[data-transcript-entry]")?.parentElement?.textContent,
  );
  assert.equal(scope, "上下文已压缩");
  await checkpoint().scrollIntoViewIfNeeded();
  assert(
    await withinTimeline(checkpoint()),
    "reopened checkpoint is visibly inside the conversation",
  );
  if (out)
    await page.screenshot({
      path: path.join(out, "saved-checkpoint-no-live-phase.png"),
    });
  marks.push(
    "successful compact once live and reopened / next compact cancellation truthful",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  if (out)
    await writeFile(
      path.join(out, "runtime-status.json"),
      JSON.stringify({ marks, events: await frames() }, null, 2),
    );
  console.log(JSON.stringify({ passed: marks, windows: "not tested" }));
} catch (error) {
  console.error(
    "OBSERVED",
    JSON.stringify({
      attempts,
      errors,
      fixtureErrors: f.errors,
      text: page ? (await page.locator("body").innerText()).slice(-6000) : "",
      frames: page ? await page.evaluate(() => window.qaFrames) : [],
    }),
  );
  throw error;
} finally {
  thinking.release();
  streamFinish.release();
  first.release();
  second.release();
  stopped.release();
  if (app) await app.close();
  await f.clean();
}
