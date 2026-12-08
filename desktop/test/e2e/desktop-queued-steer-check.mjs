// Actual Electron + Rust sidecar, isolated desktop state and loopback provider.
// CBA_QA_BASELINE_DESKTOP optionally points to a pre-feature dev app (expected red).
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const baseline = process.env.CBA_QA_BASELINE_DESKTOP;
const desktop = baseline ?? fileURLToPath(new URL("../..", import.meta.url));
const output = process.env.CBA_RENDERER_OUTPUT;
const original = "QA: keep the original turn open.";
const same = "QA: two queued items have exactly this text.";
const tail = "QA: tail must follow the remaining first item.";
const stopTurn = "QA: do not promote past Stop.";
const disconnectTurn = "QA: lose the sidecar before input recording.";
const writtenTurn =
  "QA: retain the original durable receipt across a cold start.";
const writtenSteer =
  "QA: this input is durably recorded but the UI copy is stale.";
const stopped = "  QA: preserve this unsent body after Stop.\n  ";
const unconfirmed = "  QA: preserve this original body until checked.\n";
const drafted = "QA: unrelated composer draft.";
const gates = new Map();
const gate = (key) => {
  let open;
  const promise = new Promise((resolve) => (open = resolve));
  gates.set(key, { promise, open });
  return open;
};
const openOriginal = gate(original);
const finishOriginal = gate("original-with-steer");
gate(stopTurn);
gate(disconnectTurn);
const openWritten = gate(writtenTurn);
gate(writtenSteer);
const providerCalls = [];
let sameCalls = 0;
const f = await newFixture({
  async scriptTurn({ user, msgs, emit }) {
    providerCalls.push({
      latest: user,
      users: msgs.filter((m) => m.role === "user").map((m) => m.content),
    });
    if (
      user === original ||
      user === stopTurn ||
      user === disconnectTurn ||
      user === writtenTurn
    ) {
      await gates.get(user).promise;
      emit({ role: "assistant", content: "QA: first sample settled." }, "stop");
      return true;
    }
    if (user === writtenSteer) {
      await gates.get(writtenSteer).promise;
      emit(
        { role: "assistant", content: "QA: recorded follow-up finished." },
        "stop",
      );
      return true;
    }
    if (user === same && ++sameCalls === 1) {
      await gates.get("original-with-steer").promise;
      emit(
        {
          role: "assistant",
          content: "QA: original turn accepted the selected steer.",
        },
        "stop",
      );
      return true;
    }
    emit(
      { role: "assistant", content: "QA: following turn finished." },
      "stop",
    );
    return true;
  },
});
const statePath = path.join(f.userData, "desktop-state-v1.json");
let app, page;
const faults = [];
const by = (id) => page.getByTestId(id);
const input = () => by("composer-input");
const queue = () => page.getByRole("region", { name: "待发消息" });
const timeline = () => page.getByLabel("会话记录", { exact: true });
const rows = () => queue().locator("li");
const texts = () => rows().locator(".queued-text").allTextContents();
const shell = async () => JSON.parse(await readFile(statePath, "utf8")).ui;
async function until(read, accept, description) {
  const deadline = Date.now() + 12000;
  let latest, error;
  while (Date.now() < deadline) {
    try {
      latest = await read();
      if (accept(latest)) return latest;
    } catch (caught) {
      error = caught;
    }
    await pause(35);
  }
  throw Error(description + "; last=" + JSON.stringify(latest), {
    cause: error,
  });
}
async function trail(thread) {
  const dir = path.join(f.home, ".cba", "threads");
  const files = await readdir(dir, { recursive: true });
  const file = files.find((name) => path.basename(name) === thread + ".jsonl");
  assert(file, "Missing synthetic Thread journal: " + thread);
  const bytes = await readFile(path.join(dir, file), "utf8");
  // Ignore the last fragmented write while polling a live append-only journal.
  return bytes
    .split("\n")
    .slice(0, -1)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}
const isInput = ({ event }) =>
  event === "user_message_submitted" ||
  event === "skill_user_message_submitted";
const notices = () => page.evaluate(() => window.__qaQueueNotices);
async function turnFor(text) {
  const all = await until(
    notices,
    (all) =>
      all.some(
        ({ frame }) =>
          frame.kind === "event" &&
          frame.event.type === "input_recorded" &&
          frame.event.content === text,
      ),
    "durable input receipt for " + text,
  );
  const { id, frame } = all.find(
    ({ frame }) =>
      frame.event?.type === "input_recorded" && frame.event.content === text,
  );
  const { thread, session, turn } = frame.event;
  return { connection: id, thread, session, turn };
}
const queueKey = async (thread) => {
  const ui = await until(
    shell,
    ({ queuedDrafts }) =>
      Object.keys(queuedDrafts ?? {}).some((key) => key.endsWith(":" + thread)),
    "persist queue under its source Thread",
  );
  return Object.keys(ui.queuedDrafts).find((key) => key.endsWith(":" + thread));
};
async function waitRows(expected) {
  await until(
    texts,
    (actual) => JSON.stringify(actual) === JSON.stringify(expected),
    "render queue in its original order",
  );
}
async function send(text) {
  await input().fill(text);
  await by("send").click();
}
async function enqueue(text) {
  await send(text);
  await until(
    () => input().inputValue(),
    (value) => value === "",
    "enqueued draft clears",
  );
}
async function start() {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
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
  page.on("pageerror", (error) => faults.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, data) => {
      if (app.getPath("userData") !== data.userData)
        throw Error("Unexpected profile");
      const window = BrowserWindow.getAllWindows()[0];
      window.hide();
      window.setContentSize(1180, 800);
      dialog.showOpenDialog = async () => ({
        filePaths: [data.repo],
        canceled: false,
      });
    },
    { repo: f.repo, userData: f.userData },
  );
  await page.evaluate(() => {
    window.__qaQueueNotices = [];
    window.cba.onFrame((notice) => window.__qaQueueNotices.push(notice));
  });
}
async function shot(name) {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.screenshot({
    path: path.join(output, name + ".png"),
    animations: "disabled",
  });
}
async function newTurn(text) {
  await by("new-thread").first().click();
  await send(text);
  const scope = await turnFor(text);
  await by("stop").waitFor();
  await until(
    () => providerCalls,
    (calls) => calls.some(({ latest }) => latest === text),
    "loopback request reached",
  );
  return scope;
}
async function sameIds(key, expected) {
  await until(
    shell,
    ({ queuedIds }) =>
      JSON.stringify(queuedIds?.[key]) === JSON.stringify(expected),
    "durable queue identities and relative positions",
  );
}
async function pending(scope, row) {
  await rows().nth(row).getByTestId("queue-promote").click();
  const key = await queueKey(scope.thread);
  const ui = await until(
    shell,
    ({ queuedSteers }) => queuedSteers?.[key]?.connection === scope.connection,
    "write pending claim before delivery",
  );
  await page.locator("[data-pending-steer]").waitFor();
  return { key, claim: ui.queuedSteers[key] };
}
async function shut() {
  await app.close();
  app = undefined;
}
// Test only: abruptly terminate the single app-server child of *this fixture*
// Electron process. No global executable/task names are used to target a PID.
function disconnectFixtureSidecar() {
  const host = app.process().pid;
  const children = execFileSync("/bin/ps", ["-axo", "pid=,ppid=,command="], {
    encoding: "utf8",
  })
    .split("\n")
    .map((line) => line.trim().match(/^(\d+)\s+(\d+)\s+(.+)$/))
    .filter(
      (row) =>
        row &&
        Number(row[2]) === host &&
        row[3].startsWith(
          path.join(desktop, "resources/bin/codebase-agent") +
            " app-server --stdio",
        ),
    );
  assert.equal(
    children.length,
    1,
    "Expected one owned, isolated app-server child",
  );
  process.kill(Number(children[0][1]), "SIGKILL");
}

try {
  await start();
  await by("project-open").click();
  await by("settings").click();
  await by("settings-page")
    .getByRole("tab", { name: "通用", exact: true })
    .click();
  await by("settings-follow-up").selectOption("queue");
  await page.keyboard.press("Escape");
  await by("settings-page").waitFor({ state: "hidden" });

  await send(original);
  const active = await turnFor(original);
  await by("stop").waitFor();
  await until(
    () => providerCalls,
    (calls) => calls.length === 1,
    "first request reached the loopback gate",
  );
  for (const text of [same, same, tail]) await enqueue(text);
  await waitRows([same, same, tail]);
  if (baseline)
    assert.equal(
      await by("queue-promote").count(),
      3,
      "Baseline enqueues real messages but exposes no per-row conversion action",
    );

  const key = await queueKey(active.thread);
  const disk = await until(
    shell,
    ({ queuedIds }) => queuedIds?.[key]?.length === 3,
    "persist 3 queue row identities",
  );
  const ids = disk.queuedIds[key];
  assert.equal(new Set(ids).size, 3);
  const countBefore = providerCalls.length;
  await rows().nth(1).getByTestId("queue-promote").focus();
  await shot("00-second-row-conversion-action");
  const selected = await pending(active, 1);
  assert.deepEqual(selected.claim, { ...active, id: ids[1] });
  await waitRows([same, same, tail]);
  await sameIds(key, ids);
  assert.equal(
    providerCalls.length,
    countBefore,
    "acceptance and pending preview cannot imply a new model call",
  );
  await shot("01-only-middle-awaits-receipt");

  openOriginal();
  await until(
    () => providerCalls,
    (calls) => calls.length === countBefore + 1 && calls.at(-1).latest === same,
    "one follow-up reached original turn",
  );
  assert.equal(
    providerCalls.at(-1).users.filter((text) => text === same).length,
    1,
  );
  await waitRows([same, tail]);
  await sameIds(key, [ids[0], ids[2]]);
  const readOriginal = await trail(active.thread);
  assert.deepEqual(
    readOriginal
      .filter(isInput)
      .slice(1)
      .map(({ input_id, turn_id, session_id }) => [
        input_id,
        turn_id,
        session_id,
      ]),
    [[ids[1], active.turn, active.session]],
  );
  assert.equal(await timeline().getByText(same, { exact: true }).count(), 1);
  assert.equal(await page.locator("[data-pending-steer]").count(), 0);
  await shot("02-one-durable-steer-original-turn");

  finishOriginal();
  await until(
    () => trail(active.thread),
    (records) =>
      records.filter(({ event }) => event === "turn_completed").length === 3,
    "original and both remaining queue turns have durable success",
  );
  await queue().waitFor({ state: "hidden" });
  const committed = (await trail(active.thread)).filter(isInput).slice(1);
  assert.deepEqual(
    committed.map(({ input_id, content }) => [input_id, content]),
    [
      [ids[1], same],
      [ids[0], same],
      [ids[2], tail],
    ],
  );
  assert.equal(committed[0].turn_id, active.turn);
  assert(
    committed[1].turn_id > committed[0].turn_id &&
      committed[2].turn_id > committed[1].turn_id,
  );
  assert.deepEqual(
    providerCalls.map(({ latest }) => latest),
    [original, same, same, tail],
  );
  console.log(
    "PASS: selecting the second same-text item steers only that ID; remaining IDs keep order and run separately",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });

  const stopping = await newTurn(stopTurn);
  for (const text of [same, stopped, tail]) await enqueue(text);
  const stopKey = await queueKey(stopping.thread);
  const baseStop = await until(
    shell,
    ({ queuedIds }) => queuedIds[stopKey].length === 3,
    "three stopped queue slots",
  );
  const stopIds = baseStop.queuedIds[stopKey];
  await input().fill(drafted);
  await pending(stopping, 1);
  await by("stop").click();
  await page.locator('[data-state="stopped"]').waitFor();
  await until(
    shell,
    ({ queuedSteers }) => !queuedSteers?.[stopKey],
    "confirmed Stop has no pending claim",
  );
  await sameIds(stopKey, stopIds);
  await waitRows([same, stopped, tail]);
  assert.deepEqual((await shell()).queuedDrafts[stopKey], [
    same,
    stopped,
    tail,
  ]);
  assert.equal(await input().inputValue(), drafted);
  assert.equal((await trail(stopping.thread)).filter(isInput).length, 1);
  assert.deepEqual(
    providerCalls.map(({ latest }) => latest),
    [original, same, same, tail, stopTurn],
  );
  await shot("03-stop-retains-original-order");
  console.log(
    "PASS: Stop after attempted conversion retains the exact original row, adjacent rows and independent draft; no resend",
  );
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });

  if (process.platform === "darwin") {
    const interrupted = await newTurn(disconnectTurn);
    for (const text of [same, unconfirmed, tail]) await enqueue(text);
    const interruptedKey = await queueKey(interrupted.thread);
    const before = await until(
      shell,
      ({ queuedIds, lastView }) =>
        queuedIds?.[interruptedKey]?.length === 3 &&
        lastView?.threadId === interrupted.thread,
      "three queue IDs and last source Thread persisted",
    );
    const interruptedIds = before.queuedIds[interruptedKey];
    await pending(interrupted, 1);
    const beforeDisconnect = providerCalls.length;
    // Earlier fixture writers were explicitly released; this is the only
    // app-server child. Cold restore should read without opening a writer.
    disconnectFixtureSidecar();
    await by("queue-reconcile").waitFor();
    await until(
      shell,
      ({ queuedSteers }) => queuedSteers?.[interruptedKey]?.uncertain === true,
      "disconnect persists the uncertain claim",
    );
    await shut();
    await start();
    await waitRows([same, unconfirmed, tail]);
    await by("queue-reconcile").waitFor();
    assert.equal(await by("queue-promote").count(), 0);
    assert.equal(await by("queue-next").count(), 0);
    assert.equal(
      await by("stop").count(),
      0,
      "cold restore must not open an active turn",
    );
    assert.equal(
      providerCalls.length,
      beforeDisconnect,
      "cold restoration must not replay",
    );
    await shot("04-cold-recovery-check-delivery");
    await by("queue-reconcile").click();
    await by("queue-reconcile").waitFor({ state: "hidden" });
    await sameIds(interruptedKey, interruptedIds);
    await waitRows([same, unconfirmed, tail]);
    await until(
      shell,
      ({ queuedSteers }) => !queuedSteers?.[interruptedKey],
      "exact durable check settles definite non-delivery",
    );
    assert.equal(
      providerCalls.length,
      beforeDisconnect,
      "receipt check must not send",
    );
    assert.equal((await trail(interrupted.thread)).filter(isInput).length, 1);
    assert.equal(
      await rows().nth(1).locator(".queued-text").textContent(),
      unconfirmed,
    );
    console.log(
      "PASS: real fixture-sidecar disconnect, cold reopen and explicit receipt check preserve unrecorded item without replay",
    );
  } else {
    console.log(
      "SKIP: native fixture-sidecar loss uses the Mac-only exact child process lookup",
    );
  }
  // Controlled stale-UI case: save the exact pre-receipt state, allow a
  // real Rust record, then restore only that disposable local snapshot after
  // closing the window; this is not a claim to reproduce the crash timing.
  const written = await newTurn(writtenTurn);
  for (const text of [same, writtenSteer, tail]) await enqueue(text);
  const writtenKey = await queueKey(written.thread);
  const beforeWritten = await until(
    shell,
    ({ queuedIds, lastView }) =>
      queuedIds?.[writtenKey]?.length === 3 &&
      lastView?.threadId === written.thread,
    "keep pending-source identity",
  );
  const writtenIds = beforeWritten.queuedIds[writtenKey];
  await pending(written, 1);
  const staleUi = await readFile(statePath, "utf8");
  assert.equal(
    JSON.parse(staleUi).ui.queuedSteers[writtenKey].id,
    writtenIds[1],
  );
  openWritten();
  await waitRows([same, tail]);
  await sameIds(writtenKey, [writtenIds[0], writtenIds[2]]);
  await until(
    () => providerCalls,
    (calls) => calls.at(-1)?.latest === writtenSteer,
    "real inserted text reached model before cold restart",
  );
  const beforeCold = providerCalls.length;
  await shut();
  await writeFile(statePath, staleUi);
  await start();
  await waitRows([same, writtenSteer, tail]);
  await by("queue-reconcile").waitFor();
  assert.equal(
    providerCalls.length,
    beforeCold,
    "cold restart must not resend recorded input",
  );
  await by("queue-reconcile").click();
  await by("queue-reconcile").waitFor({ state: "hidden" });
  await sameIds(writtenKey, [writtenIds[0], writtenIds[2]]);
  await waitRows([same, tail]);
  assert.equal(providerCalls.length, beforeCold);
  assert.deepEqual(
    (await trail(written.thread))
      .filter(isInput)
      .slice(1)
      .map((record) => [record.input_id, record.turn_id, record.session_id]),
    [[writtenIds[1], written.turn, written.session]],
  );
  await shot("05-cold-recorded-removes-only-original-id");
  console.log(
    "PASS: simulated stale UI with a genuine durable record resolves only that original ID, never replays it",
  );
  assert.deepEqual(f.errors, []);
  assert.deepEqual(faults, []);
} catch (error) {
  await shot("failure").catch(() => {});
  if (page && !page.isClosed())
    console.error((await page.locator("body").innerText()).slice(-4000));
  throw error;
} finally {
  try {
    if (app) await shut();
  } finally {
    for (const { open } of gates.values()) open();
    await f.clean();
  }
}
