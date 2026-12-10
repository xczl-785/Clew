import { releaseSession, releaseState } from "./thread-menu.mjs";
// Cold starts of actual Electron + Rust using a single isolated data root.
// CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-working-model-check.mjs
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import {
  modelProbeQuestion,
  longQuestion,
  navStreamQuestion,
  newFixture,
} from "./fixture.mjs";
import { peer, deadline } from "./sidecar-check.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const bin = path.join(desktop, "resources", "bin", "clew");
const f = await newFixture();
let app, page;
const sessions = [];
const nameA = "Cold Fixture Alpha";
const nameB = "Cold Fixture Beta";
const modelA = "cold-model-a";
const modelB = "cold-model-b";
const configPath = path.join(f.home, ".clew", "config.json");
const choose = async (name) => {
  await page.getByTestId("composer-model").click();
  await page.getByRole("option", { name }).click();
  await page
    .getByRole("dialog", { name: "模型配置" })
    .waitFor({ state: "hidden" });
};
const send = async (text) => {
  await page.getByTestId("composer-input").fill(text);
  await page.getByTestId("send").click();
};
const latest = () =>
  f.seen.findLast((request) => request.user === modelProbeQuestion);
const startup = async (first = false) => {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.profile)
        throw Error("unexpected user profile");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { profile: f.userData, repo: f.repo },
  );
  if (first) await page.getByTestId("project-open").click();
  await page.getByTestId("composer-model").waitFor();
};
const shut = async () => {
  await app.close();
  app = undefined;
};
const byModel = async (name) =>
  await page.waitForFunction(
    (name) =>
      document
        .querySelector('[data-testid="composer-model"]')
        ?.title.includes(name),
    name,
  );

try {
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.models.services.qa.reasoning = {
    dialect: "glm",
    supported_levels: ["high"],
  };
  Object.assign(config.models.profiles.qa, {
    model: modelA,
    display_name: nameA,
    reasoning: { mode: "off" },
  });
  Object.assign(config.models.profiles["qa-alternate"], {
    model: modelB,
    display_name: nameB,
    reasoning: { mode: "off" },
  });
  const previous = JSON.stringify(config);
  await writeFile(configPath, previous);
  await startup(true);
  await byModel(nameA);
  await page.getByTestId("composer-input").fill("persist this synthetic draft");
  await choose(nameB);
  await byModel(nameB);
  await page.getByTestId("composer-reasoning").click();
  await page
    .getByTestId("composer-effort-option")
    .filter({ hasText: "高" })
    .click();
  await page
    .getByRole("dialog", { name: "思考等级" })
    .waitFor({ state: "hidden" });
  await page
    .getByTestId("composer-reasoning")
    .getByText("高", { exact: true })
    .waitFor();
  assert.equal(
    await page.getByTestId("composer-input").inputValue(),
    "persist this synthetic draft",
  );
  assert.equal(await readFile(configPath, "utf8"), previous);
  const stateName = (await readdir(path.dirname(configPath))).find((name) =>
    name.endsWith(".model-state.json"),
  );
  assert(stateName);
  const statePath = path.join(path.dirname(configPath), stateName);
  const remembered = JSON.parse(await readFile(statePath, "utf8"));
  assert.equal(remembered.last_selection.profile, "qa-alternate");
  assert.deepEqual(remembered.preferences["qa-alternate"].policy, {
    mode: "enabled",
    effort: "high",
  });

  await send(navStreamQuestion);
  await page.getByTestId("stop").waitFor();
  await page.getByTestId("composer-model").click();
  await page.getByText("请等本轮结束再切换。", { exact: true }).waitFor();
  assert.equal(await page.getByRole("option", { name: nameA }).count(), 0);
  assert.deepEqual(JSON.parse(await readFile(statePath, "utf8")), remembered);
  await page.keyboard.press("Escape");
  f.advanceNavigationStream();
  f.finishNavigationStream();
  await page.getByTestId("stop").waitFor({ state: "hidden" });
  await page.getByText("NAVSTREAMFINISHED.", { exact: true }).waitFor();
  await page.getByTestId("composer-reasoning").click();
  await page.getByText("最近采用：高", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await choose(nameA);
  await byModel(nameA);
  await choose(nameB);
  await byModel(nameB);
  await send(modelProbeQuestion);
  await page.getByText("391", { exact: true }).waitFor();
  assert.equal(latest().model, modelB);
  await shut();

  await startup();
  await byModel(nameB);
  await page.getByText("391", { exact: true }).waitFor(); // read-only historical view
  assert.equal(
    f.seen.filter((request) => request.user === modelProbeQuestion).length,
    1,
  );
  await send(modelProbeQuestion);
  await page.getByTestId("stop").waitFor({ state: "hidden" });
  await page.waitForFunction(() =>
    document
      .querySelector('[data-testid="composer-model"]')
      ?.title.includes("最近采用的模型"),
  );
  assert.equal(latest().model, modelB);
  await shut();

  // Changing startup preference must not rewrite this thread's selection.
  delete config.models.default_profile;
  await writeFile(configPath, JSON.stringify(config));
  await startup();
  await byModel(nameB);
  await page
    .getByTestId("composer-reasoning")
    .getByText("高", { exact: true })
    .waitFor();
  await shut();
  const cli = peer(bin, ["app-server", "--stdio", "--repo", f.repo], f);
  sessions.push(cli);
  await deadline(cli.request("hello", { version: 1 }));
  const version = createHash("sha256")
    .update(await readFile(configPath))
    .digest("hex");
  const beforeInvalid = await readFile(statePath, "utf8");
  await assert.rejects(
    cli.request("select_model", {
      profile: "qa",
      revision: "wrong",
    }),
    /version_conflict/,
  );
  await assert.rejects(
    cli.request("select_model", {
      profile: "not-found",
      revision: version,
    }),
    /invalid_profile/,
  );
  assert.equal(await readFile(statePath, "utf8"), beforeInvalid);
  await deadline(
    cli.request("start", { input_id: "cold-cli", text: modelProbeQuestion }),
  );
  const event = await deadline(
    cli.wait(
      (frame) => frame.kind === "event" && frame.event.type === "turn_started",
    ),
  );
  assert.deepEqual(event.event.model?.reasoning, {
    mode: "enabled",
    effort: "high",
  });
  await deadline(
    cli.wait(
      (frame) => frame.kind === "event" && frame.event.type === "turn_result",
    ),
  );
  assert.equal(latest().model, modelB);
  const bad = await deadline(
    cli.request("select_model", {
      profile: "qa",
      revision: version,
      reasoning: { mode: "enabled", effort: "unsupported" },
    }),
  );
  assert.equal(bad.problem, "model_selection_restored");
  assert.equal(bad.replaced, true);
  assert.equal(bad.workingModel.model, modelB);
  assert.equal(await readFile(statePath, "utf8"), beforeInvalid);
  await deadline(
    cli.request("start", {
      input_id: "restored-old",
      text: modelProbeQuestion,
    }),
  );
  const next = await deadline(
    cli.wait(
      (frame) =>
        frame.kind === "event" &&
        frame.event.type === "turn_started" &&
        frame.seq > event.seq,
    ),
  );
  assert.equal(next.event.thread, event.event.thread);
  assert.notEqual(next.event.session, event.event.session);
  assert.deepEqual(next.event.model?.reasoning, {
    mode: "enabled",
    effort: "high",
  });
  await deadline(
    cli.wait(
      (frame) =>
        frame.kind === "event" &&
        frame.event.type === "turn_result" &&
        frame.seq > next.seq,
    ),
  );
  assert.equal(latest().model, modelB);
  await deadline(
    cli.request("start", { input_id: "busy-guard", text: longQuestion }),
  );
  const running = await deadline(
    cli.wait(
      (frame) =>
        frame.kind === "event" &&
        frame.event.type === "turn_started" &&
        frame.seq > next.seq,
    ),
  );
  await assert.rejects(
    cli.request("select_model", { profile: "qa", revision: version }),
    /turn_busy/,
  );
  assert.equal(await readFile(statePath, "utf8"), beforeInvalid);
  f.releaseStream();
  await deadline(
    cli.wait(
      (frame) =>
        frame.kind === "event" &&
        frame.event.type === "turn_result" &&
        frame.seq > running.seq,
    ),
  );
  await deadline(cli.request("close"));
  assert.equal((await deadline(cli.exit)).code, 0);
  const tui = await promisify(execFile)(
    "python3",
    [path.join(desktop, "test/e2e/cli-lifecycle-pty.py"), bin, f.repo, ""],
    {
      cwd: f.repo,
      env: { ...f.env, QA_TUI_SELECT_PROFILE: "qa" },
      timeout: 22000,
    },
  );
  const terminal = JSON.parse(tui.stdout.trim());
  assert(terminal.realTui && !terminal.exitCode && !terminal.recordsCreated);
  await startup();
  await byModel(nameB); // Changing the default via TUI did not change this old thread.
  const sidebar = page.locator(".sidebar-toggle");
  if ((await sidebar.getAttribute("aria-expanded")) !== "true") await sidebar.click();
  const old = page.locator(".thread-row.selected");
  await old.waitFor();
  const oldId = await old.getAttribute("data-testid");
  assert(oldId);
  await page.getByTestId("new-thread").click();
  await byModel(nameA); // A is now the remembered default for newly created conversations.
  await send(modelProbeQuestion);
  await page.getByText("391", { exact: true }).waitFor();
  assert.equal(latest().model, modelA);
  await releaseState(page, "ready").waitFor();
  await choose(nameB); // Change this new thread without sampling B.
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await byModel(nameB);
  await page.getByTestId(oldId).click();
  await byModel(nameB);
  const before = f.seen.filter((request) => request.user === modelProbeQuestion).length;
  await send(modelProbeQuestion);
  await page.waitForFunction(() => document.querySelector('[data-testid="composer-model"]')?.title.includes("最近采用的模型"));
  assert.equal(f.seen.filter((request) => request.user === modelProbeQuestion).length, before + 1);
  assert.equal(latest().model, modelB);
  await shut();
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS native GUI selections, no configuration rewrite, idle same-thread changes, active guard, cold restore uses thread model; new conversation uses the TUI default; release preserves unsampled selection",
  );
} finally {
  await app?.close().catch(() => {});
  await Promise.allSettled(sessions.map((s) => s.dispose()));
  await f.clean();
}
