// Real Electron / Rust with a synthetic local provider and isolated app data.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture } from "./fixture.mjs";

const desktop =
  process.env.CLEW_QA_DESKTOP ??
  fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const artifacts = process.env.CLEW_QA_ARTIFACTS;
if (artifacts) await mkdir(artifacts, { recursive: true });

const first = "Synthetic edit first retained prompt",
  second = "Synthetic edit second original prompt",
  replacement = "Synthetic edit second revised prompt",
  draft = "Draft for later, not part of this edit.",
  active = "An active source task to retain",
  steer = "A committed steer later replaced",
  correctedSteer = "A revised steer in the same thread",
  queued = "An unrelated queued message must not run";
let finishFirst, finishSteer;
const firstGate = new Promise((resolve) => {
  finishFirst = resolve;
});
const steerGate = new Promise((resolve) => {
  finishSteer = resolve;
});
const requests = [];
const f = await newFixture({
  async scriptTurn({ user, emit, msgs }) {
    requests.push(msgs);
    if (user === active || user === steer) {
      emit({
        content:
          user === active ? "Before steer." : "Running with previous steer.",
      });
      await (user === active ? firstGate : steerGate);
    }
    emit({ content: `Answer: ${user}` }, "stop");
    return true;
  },
});
let app;
try {
  const launch = async () => {
    app = await _electron.launch({
      executablePath: require("electron"),
      args: [desktop, `--user-data-dir=${f.userData}`],
      cwd: f.repo,
      env: f.env,
    });
    const page = await app.firstWindow();
    page.setDefaultTimeout(12000);
    await app.evaluate(
      ({ app, BrowserWindow, dialog }, { profile, repo }) => {
        if (app.getPath("userData") !== profile) throw Error("fixture only");
        BrowserWindow.getAllWindows()[0].setContentSize(1180, 820);
        dialog.showOpenDialog = async () => ({
          canceled: false,
          filePaths: [repo],
        });
      },
      { profile: f.userData, repo: f.repo },
    );
    return page;
  };
  let page = await launch();
  const composer = () => page.getByTestId("composer-input");
  const answer = (text) => page.getByText(`Answer: ${text}`, { exact: true });
  const inputRow = (text) =>
    page.locator("article.message.user").filter({
      has: page.getByText(text, { exact: true }),
    });
  const send = async (text) => {
    await composer().fill(text);
    await page.getByTestId("send").click();
    await answer(text).waitFor();
    await page.getByTestId("stop").waitFor({ state: "detached" });
  };
  await page.getByTestId("project-open").click();
  await send(first);
  await send(second);
  const sourceTestId = await page
    .locator(".thread-row[aria-current=page]")
    .getAttribute("data-testid");
  assert(sourceTestId?.startsWith("thread-"));
  const threadId = sourceTestId.slice(7);
  const projectId = await page.evaluate(
    async () => (await window.clew.projects())[0].id,
  );
  const statePath = path.join(f.userData, "desktop-state-v1.json");
  const journal = async () => {
    const dir = path.join(f.home, ".clew", "threads");
    const file = (await readdir(dir, { recursive: true })).find(
      (name) => path.basename(name) === threadId + ".jsonl",
    );
    assert(file);
    return (await readFile(path.join(dir, file), "utf8"))
      .trim()
      .split("\n")
      .map(JSON.parse);
  };
  await composer().fill(draft);
  const pencil = () => page.getByRole("button", { name: "编辑已发送消息" });
  await inputRow(second).hover();
  await pencil().waitFor();
  assert.equal(await pencil().count(), 1);
  assert.equal(
    await inputRow(first)
      .getByRole("button", { name: "编辑已发送消息" })
      .count(),
    0,
  );
  await pencil().click();
  const editor = () => page.getByTestId("sent-message-edit-input");
  await editor().waitFor();
  assert.equal(await editor().inputValue(), second);
  assert.equal(await composer().inputValue(), draft);
  await editor().fill("This cancelled edit must not be submitted.");
  await page.getByRole("button", { name: "取消编辑" }).click();
  await editor().waitFor({ state: "detached" });
  assert.equal(await composer().inputValue(), draft);
  assert.equal(requests.length, 2, "opening or cancel does not sample");
  await answer(second).waitFor();

  await inputRow(second).hover();
  await pencil().click();
  await editor().fill(replacement);
  if (artifacts)
    await page.screenshot({ path: path.join(artifacts, "edit-inline.png") });
  // Fault-inject only the first read-after-commit. The edit, its model call,
  // and the subsequent reconciliation still use the real Rust sidecar.
  await app.evaluate(({ app, ipcMain }, profile) => {
    if (app.getPath("userData") !== profile) throw Error("fixture only");
    const channel = "cba:history";
    const original = ipcMain._invokeHandlers.get(channel);
    if (!original) throw Error("expected real history route");
    ipcMain.removeHandler(channel);
    ipcMain.handle(channel, (event, ...args) => {
      if (Number.isSafeInteger(args[4])) {
        ipcMain.removeHandler(channel);
        ipcMain.handle(channel, original);
        throw Error("qa_first_post_edit_history_unavailable");
      }
      return original(event, ...args);
    });
  }, f.userData);
  await page.getByRole("button", { name: "修改并重新发送" }).click();
  await answer(replacement).waitFor();
  await answer(second).waitFor({ state: "detached" });
  const readback = page.getByTestId("edit-readback");
  await readback.getByText(/修改已提交，但未能重新读取历史/).waitFor();
  assert.equal(await readback.getByText(/尚不能确认修改是否提交/).count(), 0);
  await page.getByRole("button", { name: "核对修改结果" }).click();
  await readback.getByText("已确认修改提交。").waitFor();
  await answer(first).waitFor();

  assert.equal(await composer().inputValue(), draft);
  assert.equal(
    await page
      .locator(".thread-row[aria-current=page]")
      .getAttribute("data-testid"),
    sourceTestId,
    "editing stays in the same conversation",
  );
  const actual = JSON.stringify(requests.at(-1));
  assert(actual.includes(first));
  assert(actual.includes(replacement));
  assert(!actual.includes(second));
  assert(!actual.includes(draft));
  assert.equal(requests.length, 3, "one replacement samples");
  await app.close();
  app = undefined;
  page = await launch();
  await answer(replacement).waitFor();
  assert.equal(await answer(second).count(), 0);
  assert.equal(await composer().inputValue(), draft);
  if (!process.env.CLEW_EDIT_TEXT_ONLY) {
    const fork = page
      .locator("article.message.assistant")
      .filter({ has: answer(first) })
      .getByRole("button", { name: "从此回复分叉" });
    await fork.hover();
    if (artifacts)
      await page.screenshot({
        path: path.join(artifacts, "edit-reply-fork.png"),
      });
    await fork.click();
    await page.getByTestId("fork-origin").waitFor();
    await answer(first).waitFor();
    assert.equal(
      await answer(replacement).count(),
      0,
      "earlier reply fork excludes later edit",
    );
    assert.equal(requests.length, 3, "reply fork starts no model request");
    await page.getByRole("button", { name: "打开原会话" }).click();
    await answer(replacement).waitFor();

    await page.getByTestId("settings").click();
    await page
      .getByTestId("settings-page")
      .getByRole("tab", { name: "通用", exact: true })
      .click();
    await page.getByTestId("settings-follow-up").selectOption("queue");
    await page.keyboard.press("Escape");
    await page.getByTestId("settings-page").waitFor({ state: "hidden" });

    const begin = async (text) => {
      await composer().fill(text);
      await page.getByTestId("send").click();
    };
    await begin(active);
    await page.getByText("Before steer.", { exact: true }).waitFor();
    await begin(steer);
    await begin(queued);
    await page.getByTestId("queue-promote").first().click();
    finishFirst();
    await page
      .getByText("Running with previous steer.", { exact: true })
      .waitFor();
    await inputRow(steer).hover();
    await pencil().click();
    await editor().fill(correctedSteer);
    await composer().fill(draft);
    assert.equal(requests.length, 5);
    if (artifacts)
      await page.screenshot({
        path: path.join(artifacts, "edit-active-steer.png"),
      });
    await page.getByRole("button", { name: "停止并重新发送" }).click();
    await answer(correctedSteer).waitFor();
    await page.getByTestId("stop").waitFor({ state: "detached" });
    const activeReplacement = JSON.stringify(requests.at(-1));
    assert(activeReplacement.includes(active));
    assert(activeReplacement.includes(correctedSteer));
    assert(!activeReplacement.includes(steer));
    assert(!activeReplacement.includes(queued));
    assert.equal(requests.length, 6);
    assert.equal(await composer().inputValue(), draft);
    await page
      .getByRole("region", { name: "待发消息" })
      .getByText(queued)
      .waitFor();
    const records = await journal();
    assert(
      records.some(
        (row) =>
          row.event === "user_message_submitted" && row.content === steer,
      ),
    );
    const durable = records.findLast(
      (row) => row.event === "input_replacement",
    );
    assert.equal(durable.content, correctedSteer);
    const pending = {
      projectId,
      threadId,
      operationId: durable.operation_id,
      inputId: durable.input_id,
    };
    const restartWith = async (record) => {
      await app.close();
      app = undefined;
      const state = JSON.parse(await readFile(statePath, "utf8"));
      state.ui.pendingSentEdits = [record];
      await writeFile(statePath, JSON.stringify(state));
      page = await launch();
      await answer(correctedSteer).waitFor();
      await page
        .getByTestId("edit-readback")
        .getByText(/尚不能确认/)
        .waitFor();
      assert.equal(
        requests.length,
        6,
        "cold start never sends the pending edit",
      );
      await page.getByRole("button", { name: "核对修改结果" }).click();
    };
    await restartWith(pending);
    await page
      .getByTestId("edit-readback")
      .getByText("已确认修改提交。")
      .waitFor();
    assert.equal(await answer(correctedSteer).count(), 1);
    await restartWith({
      ...pending,
      operationId: randomUUID(),
      inputId: randomUUID(),
    });
    await page
      .getByTestId("edit-readback")
      .getByText(/未提交修改/)
      .waitFor();
    assert.equal(await composer().inputValue(), draft);
    assert.equal(requests.length, 6, "reconciliation does not resample");
  }
  assert.deepEqual(f.errors, []);
  console.log(
    JSON.stringify({
      passed: true,
      scenario: process.env.CLEW_EDIT_TEXT_ONLY
        ? "edit-sent-text-and-confirmed-readback-retry"
        : "edit-sent-text,confirmed-readback-retry,reply-fork,active-steer,cold-reconcile",
    }),
  );
} finally {
  finishFirst();
  finishSteer();
  await app?.close();
  await f.clean();
}
