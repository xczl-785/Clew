// Production Electron, stdio sidecar and process receipts using synthetic loopback data only.
import assert from "node:assert/strict";
import { mkdir, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { _electron } from "playwright-core";
import {
  afterText,
  beforeText,
  deniedQuestion,
  newFixture,
  question,
  receipt,
  transcriptFinal,
  transcriptProgress,
  transcriptQuestion,
} from "./fixture.mjs";

const out = process.env.CLEW_RENDERER_OUTPUT;
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
if (out) await mkdir(out, { recursive: true });
const baseline = process.env.CLEW_QA_BASELINE_DESKTOP;
const desktop = baseline ?? fileURLToPath(new URL("../..", import.meta.url));
const interruptedWork = "QA: work through split tool results.";
const followUp = "QA: keep both follow-up messages.";
const finishedWork = "QA: split work finished.";
let releaseCalls, releaseAnswer;
const callsGate = new Promise((resolve) => {
  releaseCalls = resolve;
});
const answerGate = new Promise((resolve) => {
  releaseAnswer = resolve;
});
const f = await newFixture({
  async scriptTurn({ msgs, emit, toolReply }) {
    if (!msgs.some((m) => m.role === "user" && m.content === interruptedWork))
      return false;
    if (!toolReply && !msgs.some((m) => m.role === "tool")) {
      emit({ role: "assistant", content: "QA: preparing the tool batch." });
      await callsGate;
      const calls = [
        ["read_file", { path: "review.txt", start_line: 1, end_line: 1 }],
        ["read_file", { path: "not-present.txt", start_line: 1, end_line: 1 }],
        ["list_files", { path: "." }],
        [
          "apply_patch",
          {
            patch:
              "*** Begin Patch\n*** Update File: denied.txt\n@@\n-Before independent review.\n+blocked test\n*** End Patch",
          },
        ],
      ];
      emit(
        {
          tool_calls: calls.map(([name, args], index) => ({
            index,
            id: "qa-split-" + index,
            type: "function",
            function: { name, arguments: JSON.stringify(args) },
          })),
        },
        "tool_calls",
      );
    } else {
      assert.equal(
        msgs.filter((m) => m.role === "user" && m.content === followUp).length,
        2,
      );
      await answerGate;
      emit({ role: "assistant", content: finishedWork }, "stop");
    }
    return true;
  },
});
const errors = [];
let app, page;
const by = (id) => page.getByTestId(id);
const timeline = () => page.getByLabel("会话记录", { exact: true });
const summary = () =>
  timeline().locator(".turn-work > [data-ui=disclosure-trigger]");
const group = () => timeline().locator(".turn-work");
const final = () => timeline().getByText(transcriptFinal, { exact: true });
const progress = () =>
  timeline().getByText(transcriptProgress, { exact: true });
const checkPath = (text) => path.join(f.repo, text);
const waitToolBatch = async () => {
  const until = Date.now() + 10000;
  while (Date.now() < until) {
    assert.deepEqual(f.errors, []);
    if (f.seen.some((e) => e.user === transcriptQuestion && e.toolReply))
      return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw Error("tool batch was not observed");
};
async function start() {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(14000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData) throw Error("not isolated");
      const w = BrowserWindow.getAllWindows()[0];
      w.hide();
      w.setContentSize(1180, 800);
      dialog.showOpenDialog = async () => ({
        filePaths: [repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
}
async function setView(width, color) {
  await app.evaluate(({ BrowserWindow }, width) => {
    BrowserWindow.getAllWindows()[0].setContentSize(width, 800);
  }, width);
  await page.emulateMedia({ colorScheme: color });
  await page.waitForFunction((width) => innerWidth === width, width);
  await page.waitForFunction(
    (color) => matchMedia("(prefers-color-scheme: " + color + ")").matches,
    color,
  );
}
async function shot(name) {
  if (out)
    await page.screenshot({
      path: path.join(out, name + ".png"),
      animations: "disabled",
    });
}
async function send(text) {
  await by("composer-input").fill(text);
  await by("send").click();
}
async function showSidebar() {
  if (!(await by("new-thread").first().isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
}
const assertOutsideWork = (loc) =>
  loc.evaluate((el) => !el.closest(".turn-work"));
async function expectSplitFailureBeforeContinuing() {
  const tools = timeline().locator(".message-activity");
  assert.deepEqual(
    await tools.evaluateAll((items) =>
      items.map((el) => [
        el.querySelector(".message-tool-name")?.textContent,
        el.getAttribute("data-tool-state"),
      ]),
    ),
    [
      ["read_file", "success"],
      ["read_file", "failure"],
      ["list_files", "success"],
      ["apply_patch", "failure"],
    ],
  );
}

try {
  await start();
  await by("project-open").click();
  await by("new-thread").first().click();
  await send(transcriptQuestion);
  await waitToolBatch();
  await summary().first().waitFor();
  if (baseline) {
    await timeline().getByText("read_file", { exact: true }).first().waitFor();
  } else {
    const user = timeline().getByText(transcriptQuestion, { exact: true });
    await user.waitFor();
    await progress().waitFor();
    assert.equal(
      await progress().evaluate(
        (el) => el.closest(".message-activity") === null,
      ),
      true,
    );
    assert.equal(await assertOutsideWork(user), true);
    assert.equal(await final().count(), 0);
    assert.equal(await group().count(), 1);
    assert.equal(
      await group().evaluate((el) => el.dataset.state === "open"),
      true,
    );
    assert.equal(
      await group().locator(".message-activity-title").count(),
      2,
      "the expanding summary must not erase the two true tool calls",
    );
  }
  await shot("01-live-wide-light");

  f.finishTranscript();
  await final().waitFor();
  assert(await final().evaluate((el) => el.tagName === "STRONG"));
  assert.equal(await assertOutsideWork(final()), true);
  // Wait for the actual turn result, not just a streamed answer preview.
  await by("send").waitFor();
  if (!baseline) {
    await timeline()
      .locator(".turn-work[data-state=closed] > [data-ui=disclosure-trigger]")
      .waitFor();
    await summary().getByText(/耗时/).waitFor();
    assert.equal(await progress().isVisible(), false);
    assert.equal(
      await timeline().locator("article.assistant ol li").count(),
      2,
    );
  }
  await shot("02-completed-wide-light");

  await setView(680, "dark");
  const drawer = page.getByRole("button", { name: "关闭侧栏", exact: true });
  if (await drawer.isVisible()) await drawer.click();
  await final().waitFor();
  await shot("03-completed-narrow-dark");
  assert(
    await page.evaluate(() => {
      const t = document.querySelector(".timeline");
      return (
        document.documentElement.scrollWidth <= innerWidth &&
        t.scrollWidth <= t.clientWidth
      );
    }),
    "transcript must not horizontally overflow a narrow window",
  );
  if (!baseline) {
    await summary().focus();
    await summary().press("Enter");
    await progress().waitFor();
    assert.equal(
      await summary().evaluate((el) => el === document.activeElement),
      true,
    );
    const tool = group().locator(".message-activity").first();
    await tool.locator("[data-ui=disclosure-trigger]").click();
    await tool.locator(".message-activity-body").waitFor();
    assert.match(await tool.innerText(), /review\.txt|denied\.txt/);
    await shot("04-expanded-verified-detail-narrow-dark");
    await app.close();
    await start();
    const restored = await final()
      .waitFor({ timeout: 4500 })
      .then(
        () => true,
        () => false,
      );
    if (!restored) {
      await showSidebar();
      await page
        .getByRole("navigation", { name: "项目与会话" })
        .getByText(transcriptQuestion, { exact: true })
        .click();
    }
    await final().waitFor();
    assert.equal(
      await group().evaluate((el) => el.dataset.state === "open"),
      false,
    );
    await summary().getByText(/耗时/).waitFor();
    assert.equal(await timeline().locator(".turn-duration").count(), 0);
    await summary().click();
    await progress().waitFor();
    await summary().click();
    assert.equal(await progress().isVisible(), false);
  }

  await setView(1180, "light");
  await showSidebar();
  await by("new-thread").first().click();
  await send(question);
  const approval = page.getByRole("group", { name: "待审批的操作" });
  await approval.waitFor();
  assert.equal(await assertOutsideWork(approval), true);
  assert.equal(await readFile(checkPath("review.txt"), "utf8"), beforeText);
  await shot("05-pending-approval-wide-light");
  await by("approve-once").click();
  await timeline().getByText(receipt, { exact: true }).waitFor();
  let changed = false;
  for (let i = 0; i < 40; i++) {
    if ((await readFile(checkPath("review.txt"), "utf8")) === afterText) {
      changed = true;
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 40));
  }
  assert(changed, "the controlled patch did not reflect the explicit approval");
  if (!baseline) {
    const patch = timeline().locator(".message-activity").first();
    await patch.waitFor();
    assert.equal(await assertOutsideWork(patch), true);

    await by("new-thread").first().click();
    await send(deniedQuestion);
    await approval.waitFor();
    await by("approve-deny").click();
    await timeline().getByText(receipt, { exact: true }).waitFor();
    assert.equal(await readFile(checkPath("denied.txt"), "utf8"), beforeText);
    const rejected = timeline().locator(".message-activity").first();
    await rejected.waitFor();
    assert.equal(await assertOutsideWork(rejected), true);
  }
  if (!baseline) {
    await by("new-thread").first().click();
    await send(interruptedWork);
    const phase = by("runtime-status");
    await phase.getByText("正在思考", { exact: true }).waitFor();
    await phase.getByText("模型响应较慢，仍在等待", { exact: true }).waitFor();

    for (let n = 1; n <= 2; n++) {
      await send(followUp);
      await timeline()
        .locator("[data-pending-steer]")
        .nth(n - 1)
        .waitFor();
    }
    const text = timeline().getByText(followUp, { exact: true });
    assert.equal(await text.count(), 2);
    const keys = await timeline()
      .locator("[data-pending-steer]")
      .evaluateAll((items) =>
        items.map((item) =>
          item
            .closest("[data-transcript-entry]")
            .getAttribute("data-steer-row"),
        ),
      );
    assert.equal(new Set(keys).size, 2);
    await by("new-thread").first().click();
    assert.equal(await page.locator("[data-pending-steer]").count(), 0);
    await page
      .getByRole("navigation", { name: "项目与会话" })
      .getByText(interruptedWork, { exact: true })
      .click();
    await text.last().waitFor();
    assert.equal(
      await timeline().getByText("等待加入本轮", { exact: true }).count(),
      2,
    );
    await shot("07-paused-model-pending-steer");

    releaseCalls();
    await approval.waitFor();
    assert.equal(
      await phase.getByText("模型响应较慢，仍在等待", { exact: true }).count(),
      0,
    );
    await phase.waitFor({ state: "hidden" }); // The approval card is the one visible owner.
    assert.equal(await summary().count(), 1);
    assert.equal(
      await summary().getByText("4 项操作", { exact: true }).count(),
      1,
    );
    await by("approve-deny").click();
    await phase.getByText("正在思考", { exact: true }).waitFor();
    await timeline()
      .locator("[data-pending-steer]")
      .first()
      .waitFor({ state: "hidden" });
    assert.equal(await text.count(), 2);
    assert.deepEqual(
      await timeline()
        .locator("[data-steer-row]")
        .evaluateAll((items) =>
          items.map((item) => item.getAttribute("data-steer-row")),
        ),
      keys,
    );
    await expectSplitFailureBeforeContinuing();
    releaseAnswer();
    await timeline().getByText(finishedWork, { exact: true }).waitFor();
    await phase.waitFor({ state: "hidden" });
    await summary().getByText(/耗时/).waitFor();
    assert.equal(await summary().count(), 1);
    assert.equal(
      await summary().getByText("4 项操作", { exact: true }).count(),
      1,
    );
    assert(
      await timeline()
        .locator("[data-tool-state='failure']")
        .first()
        .isVisible(),
    );
    await shot("08-single-summary-failures-remain-visible");
    await page.keyboard.press("Control+KeyF");
    await by("thread-find-input").fill("list_files");
    await timeline()
      .locator(".turn-work-continuation .message-tool-name")
      .getByText("list_files", { exact: true })
      .waitFor();
    assert.equal(
      await group().evaluate((el) => el.dataset.state === "open"),
      true,
    );
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    baseline
      ? "Baseline: actual isolated Electron evidence frames created."
      : "PASS: isolated Electron + Rust, live tool batch, final and default fold, keyboard reopen and original detail, narrow layout, settled restart, pending approval, resulting patch and rejection kept outside.",
  );
} catch (error) {
  await shot("failure").catch(() => {});
  if (page)
    console.error(
      (
        await timeline()
          .innerText()
          .catch(() => "")
      ).slice(-6000),
    );
  throw error;
} finally {
  releaseCalls();
  releaseAnswer();
  f.finishTranscript();
  if (app) await app.close().catch(() => {});
  await f.clean();
}
