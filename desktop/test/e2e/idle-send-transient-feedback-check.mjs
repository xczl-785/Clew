// Actual isolated Mac/Windows Electron + matching Rust, with a loopback model.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const out = process.env.CLEW_QA_TMPDIR;
assert(path.isAbsolute(out ?? ""));
const provider = [];
let release;
const f = await newFixture({
  async scriptTurn({ user, emit }) {
    if (!user.startsWith("IdleSend QA:")) return false;
    provider.push({ user, requestAt: Date.now() });
    if (!user.endsWith(" fast")) await new Promise((r) => (release = r));
    emit({ role: "assistant", content: "Answer to " + user }, "stop");
    return true;
  },
});
let app, page;
const errors = [];
const by = (id) => page.getByTestId(id);
const results = {};
async function launch() {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      fileURLToPath(new URL("../..", import.meta.url)),
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(12000);
  await by("project-open").waitFor();
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1180, 800);
      win.showInactive();
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        canceled: false,
      });
      // Test-only presentation boundary: hold the exact real input receipt
      // and all following frames from that writer in order. Start admission
      // and earlier Rust facts travel normally; never fabricate a receipt.
      const send = win.webContents.send.bind(win.webContents);
      globalThis.idleSendRelay = { text: undefined, id: undefined, held: [] };
      win.webContents.send = (channel, ...args) => {
        const relay = globalThis.idleSendRelay;
        const notice = args[0];
        if (channel === "cba:frame" && relay.text) {
          if (
            notice.frame.event?.type === "input_recorded" &&
            notice.frame.event.content === relay.text
          )
            relay.id = notice.id;
          if (relay.id === notice.id) {
            relay.held.push([channel, ...args]);
            return;
          }
        }
        send(channel, ...args);
      };
    },
    { repo: f.repo, userData: f.userData },
  );
}
const frames = () => page.evaluate(() => window.idleQA.rows);
const settleFrame = () =>
  page.evaluate(
    () =>
      new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
  );
const resetTrace = () =>
  page.evaluate(() => {
    window.idleQA.rows.length = 0;
    window.idleQA.last.clear();
  });
const persisted = async () =>
  JSON.parse(
    await readFile(path.join(f.userData, "desktop-state-v1.json"), "utf8"),
  ).ui;
const pendingFor = async (inputId) =>
  Object.values((await persisted()).pendingInputs ?? {})
    .flat()
    .some((item) => item.id === inputId);
async function until(predicate, why) {
  for (let n = 0; n < 200; n++) {
    if (await predicate()) return;
    await new Promise((r) => setTimeout(r, 25));
  }
  throw Error(why);
}
async function sendText(text) {
  await by("composer-input").fill(text);
  await resetTrace();
  await by("send").click();
}
async function holdAcceptedReceipt(text) {
  await app.evaluate((_e, text) => {
    globalThis.idleSendRelay.text = text;
  }, text);
  await sendText(text);
  await page.waitForFunction(() =>
    window.idleQA.rows.some((r) => r.event?.type === "turn_started"),
  );
  let receipt;
  await until(async () => {
    receipt = await app.evaluate(() => globalThis.idleSendRelay.held[0]?.[1]);
    return !!receipt;
  }, "real sidecar input_recorded did not reach the renderer delivery seam");
  const start = (await frames()).find((r) => r.event?.type === "turn_started");
  assert.equal(receipt.id, start.id);
  assert.equal(receipt.frame.event.input_id, start.event.task_input_id);
  assert.equal(receipt.frame.event.turn, start.event.turn);
  assert.equal(await pendingFor(receipt.frame.event.input_id), true);
  assert(!(await frames()).some((r) => r.event?.type === "input_recorded"));
  await settleFrame();
  assert.equal(await page.locator(".compose-receipt").count(), 0);
  return receipt.frame.event.input_id;
}
async function deliverHeldReceipt() {
  await app.evaluate(({ BrowserWindow }) => {
    const relay = globalThis.idleSendRelay;
    const held = relay.held.splice(0);
    relay.text = undefined;
    relay.id = undefined;
    const wc = BrowserWindow.getAllWindows()[0].webContents;
    for (const [channel, ...args] of held) wc.send(channel, ...args);
  });
}

try {
  await launch();
  await page.evaluate(() => {
    const selector =
      ".compose-receipt, .compose-phase, .runtime-phase, .turn-status, .inline-error, .message, .queued";
    const state = { rows: [], last: new Map(), frame: 0 };
    window.idleQA = state;
    const now = () => performance.timeOrigin + performance.now();
    const row = (e) => {
      const b = e.getBoundingClientRect();
      const composer = document
        .querySelector("textarea")
        ?.getBoundingClientRect();
      return {
        name: e.className,
        text: e.textContent?.trim().slice(0, 240),
        visible:
          !!b.width &&
          b.bottom > 0 &&
          b.top < innerHeight &&
          getComputedStyle(e).visibility !== "hidden",
        inConversation: !!e.closest(".timeline"),
        actor: e.closest(".composer-toolbar")
          ? "toolbar"
          : e.closest(".composer-context")
            ? "composer-context"
            : "timeline",
        bounds: {
          top: Math.round(b.top),
          bottom: Math.round(b.bottom),
          inputTop: composer ? Math.round(composer.top) : null,
        },
      };
    };
    const log = (type, details = {}) =>
      state.rows.push({ type, at: now(), frame: state.frame, ...details });
    const sample = (type) => {
      const nodes = [...document.querySelectorAll(selector)]
        .slice(-16)
        .map(row);
      const key = JSON.stringify(nodes);
      if (state.last.get(type) !== key) {
        state.last.set(type, key);
        log(type, { nodes });
      }
    };
    new MutationObserver(() => sample("dom")).observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["class", "data-state", "data-phase"],
    });
    const frame = () => {
      state.frame++;
      sample("raf");
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    window.clew.onFrame(({ id, frame }) => {
      const { event, kind, seq } = frame;
      if (
        event &&
        [
          "turn_started",
          "input_recorded",
          "model_requested",
          "turn_completed",
          "turn_failed",
          "turn_cancelled",
          "turn_result",
          "model_returned_final_answer",
          "preview",
        ].includes(event.type)
      )
        log("wire", { id, kind, seq, event });
    });
    document.addEventListener(
      "click",
      (ev) => {
        if (ev.target.closest('[data-testid="send"]')) log("click");
      },
      true,
    );
  });
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await by("new-thread").first().click();
  async function send(caseName, slow = false) {
    const user = "IdleSend QA: " + caseName + (slow ? " slow" : " fast");
    const send = by("send");
    await send.waitFor();
    await by("composer-input").fill(user);
    await page.evaluate(() => {
      window.idleQA.rows.length = 0;
      window.idleQA.last.clear();
    });
    await send.click();
    if (slow) {
      await by("runtime-status")
        .getByText("正在思考", { exact: true })
        .waitFor();
      for (let i = 0; !release && i < 250; i++)
        await new Promise((r) => setTimeout(r, 20));
      assert(release, "real provider did not enter its response gate");
      release();
      release = undefined;
    }
    await page.getByText("Answer to " + user, { exact: true }).waitFor();
    await page.waitForFunction(() =>
      window.idleQA.rows.some((r) => r.event?.type === "turn_result"),
    );
    await page.evaluate(
      () =>
        new Promise((r) =>
          requestAnimationFrame(() => requestAnimationFrame(r)),
        ),
    );
    const rows = await frames();
    const started = rows.find((row) => row.event?.type === "turn_started");
    const recorded = rows.filter((row) => row.event?.type === "input_recorded");
    assert.equal(recorded.length, 1);
    assert.equal(recorded[0].event.content, user);
    assert.equal(recorded[0].event.input_id, started.event.task_input_id);
    assert.equal(recorded[0].id, started.id);
    assert(recorded[0].seq > started.seq);
    results[caseName] = {
      user,
      rows,
      provider: provider.find((r) => r.user === user),
    };
    const statuses = [
      ...new Set(
        rows
          .filter((r) => r.type === "raf")
          .flatMap((r) => r.nodes)
          .filter(
            (n) =>
              n.name !== "message user" &&
              n.name !== "message assistant" &&
              n.visible,
          )
          .map((n) => n.name + ":" + n.text),
      ),
    ];
    console.log(caseName, JSON.stringify(statuses));
  }
  await send("first", true);
  for (let i = 1; i <= 5; i++) await send("warm-" + i, i === 1);
  const active = Object.entries(results);
  for (const [name, { rows, provider }] of active) {
    assert(provider, "a real loopback model request was expected");
    const shown = rows.filter((r) => r.type === "raf").flatMap((r) => r.nodes);
    assert(
      !shown.some((node) => node.name === "compose-receipt"),
      name + ": a normal pending Start is not a recovery/Steer notice",
    );
    assert.equal(
      shown.some((node) => node.name === "compose-phase"),
      name === "first",
      name + ": preparation belongs only to a newly acquired writer",
    );
  }
  const accepted = "IdleSend QA: accepted fast";
  const acceptedId = await holdAcceptedReceipt(accepted);
  const later = "Independent draft while awaiting the first input receipt";
  await by("composer-input").fill(later);
  assert.equal(await by("composer-input").inputValue(), later);
  await deliverHeldReceipt();
  await page.getByText("Answer to " + accepted, { exact: true }).waitFor();
  await until(
    async () => !(await pendingFor(acceptedId)),
    "matching durable receipt did not clear its recovery copy",
  );
  assert.equal(await by("composer-input").inputValue(), later);
  assert.equal(
    provider.filter((request) => request.user === accepted).length,
    1,
  );
  results.accepted = { user: accepted, rows: await frames() };
  console.log(
    "PASS real accepted Start with delayed renderer receipt; independent later draft preserved",
  );

  // Fits the renderer's character limit but exceeds Rust's real UTF-8 input
  // limit. No replacement Rust event or mocked rejection is needed.
  const rejected = "拒".repeat(44_000);
  const requestsBeforeRejection = provider.length;
  await sendText(rejected);
  await page.getByText(/input_too_large/).waitFor();
  assert.equal(await by("composer-input").inputValue(), rejected);
  assert.equal(provider.length, requestsBeforeRejection);
  assert(!(await frames()).some((r) => r.event?.type === "turn_started"));
  results.rejected = { rows: await frames() };
  console.log("PASS real Rust refusal preserved the entire input as draft");

  // A real accepted Start loses its renderer acknowledgement on close.
  // The sidecar event is never sent to the closing window. Reopening the
  // isolated profile must recover the unknown copy without automatic sending.
  const lost = "IdleSend QA: cold recovery fast";
  await holdAcceptedReceipt(lost);
  results.notAcknowledged = { user: lost, rows: await frames() };
  await app.close();
  app = undefined;
  await launch();
  await until(
    async () => (await by("composer-input").inputValue()) === lost,
    "cold startup must restore original unacknowledged input as draft",
  );
  await page.getByText(/上次未收到记录回执/).waitFor();
  assert.equal(provider.filter((request) => request.user === lost).length, 1);
  assert.deepEqual(errors, []);
  console.log(
    "PASS closing before receipt + cold reopen restores the exact copy and does not send again",
  );
} finally {
  await writeFile(
    path.join(out, "idle-send-trace.json"),
    JSON.stringify({ results, errors }, null, 2),
  );
  release?.();
  await app?.close();
  await f.clean();
}
