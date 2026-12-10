import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { setImmediate as tick } from "node:timers/promises";
import test from "node:test";
import { BackgroundNotifications } from "../src/main/background-notifications.ts";
import { DesktopStore } from "../src/main/store.ts";

const projectId = "a".repeat(32);
const anotherProjectId = "b".repeat(32);
const thread = "local-thread-1";
const session = "host-session-1";
const owner = {};
const otherWindow = {};
const facts = (turn = 1, overrides = {}) => ({
  thread,
  session,
  turn,
  ...overrides,
});
const event = (seq, type, body = {}) => ({
  kind: "event",
  seq,
  event: { type, ...body },
});
const approval = (request_id = 0, n = 1, scope = {}) => ({
  kind: "approval",
  request: {
    request_id,
    thread_id: thread,
    session_id: session,
    turn: n,
    step: 0,
    call: 7,
    tool: "private tool",
    arguments: { secret: "private args" },
    ...scope,
  },
});
const result = (seq, outcome = "completed", extra = {}) =>
  event(seq, "turn_result", { outcome, content: "private answer", ...extra });

function harness() {
  const shown = [],
    created = [],
    opened = [];
  const state = { valid: true, background: true, mode: "normal", wait: null };
  const policy = new BackgroundNotifications({
    background: (candidate) => state.background && candidate === owner,
    create: (copy, events) => {
      if (state.mode === "unsupported") return;
      if (state.mode === "throw-create") throw Error("private platform reason");
      const notice = {
        copy,
        events,
        closed: false,
        close() {
          this.closed = true;
          if (state.mode === "throw-close") throw Error("cannot close");
          events.close();
        },
        show() {
          if (state.mode === "throw-show") throw Error("cannot show");
          if (state.mode === "failed-event") events.failed();
          else shown.push(notice);
        },
      };
      created.push(notice);
      return notice;
    },
    open: async (window, route, guard) => {
      if (state.wait) await state.wait;
      if (guard()) opened.push({ window, route });
    },
  });
  const valid = () => state.valid;
  const p = {};
  policy.bind(p, projectId, owner, undefined, valid);
  const send = (...frames) => frames.forEach((f) => policy.observe(p, f));
  const turn = (seq, n) =>
    send(
      event(seq, "turn_started", facts(n)),
      event(seq + 1, "turn_completed", facts(n)),
      result(seq + 2),
    );
  return { policy, p, send, turn, shown, created, opened, state, valid };
}

test("off by default; foreground suppressed for all project bindings; enabling does not replay", () => {
  const h = harness();
  h.turn(1, 1);
  h.policy.setEnabled(true);
  h.send(result(4)); // old completion is never replayed
  h.state.background = false;
  h.turn(5, 2);
  h.send(event(8, "turn_started", facts(3)), approval(1, 3));
  h.state.background = true;
  h.send(
    approval(1, 3),
    event(9, "turn_cancelled", facts(3)),
    result(10, "cancelled"),
  );
  assert.deepEqual(h.shown, []);
  h.turn(11, 4);
  assert.equal(h.shown.length, 1);
});

test("successful completion requires ordered thread/session/turn trace and an outcome on the same peer", () => {
  const h = harness();
  const independent = {};
  h.policy.bind(
    independent,
    anotherProjectId,
    owner,
    "another-thread",
    h.valid,
  );
  h.policy.setEnabled(true);
  h.send(
    result(1),
    event(2, "turn_completed", facts()),
    result(3),
    event(4, "turn_started", facts()),
    event(0, "turn_completed", facts()),
    event(3, "turn_completed", facts()),
    event(5, "turn_completed", facts(1, { session: "other-session" })),
    event(6, "turn_completed", facts(2)),
    event(7, "turn_completed", facts(1, { thread: "other-thread" })),
    event(8, "turn_completed", facts()),
  );
  h.policy.observe(independent, result(1));
  h.send(result(9, "completed", { thread: "wrong-thread" }));
  assert.deepEqual(h.shown, []);
  h.send(result(10), result(11), event(12, "turn_started", facts()));
  assert.equal(h.shown.length, 1);
  assert.deepEqual(h.shown[0].copy, {
    title: "Clew Desktop",
    body: "本轮已完成",
    silent: true,
  });
});

test("failure and cancellation cannot become success even after a prior completion trace", () => {
  for (const outcome of ["failed", "cancelled", undefined]) {
    const h = harness();
    h.policy.setEnabled(true);
    h.send(
      event(1, "turn_started", facts()),
      event(2, "turn_completed", facts()),
      event(3, "turn_result", { outcome }),
      result(4),
    );
    assert.equal(h.shown.length, 0);
  }
  for (const type of ["turn_failed", "turn_cancelled"]) {
    const h = harness();
    h.policy.setEnabled(true);
    h.send(
      event(1, "turn_started", facts()),
      event(2, type, facts()),
      result(3),
    );
    assert.equal(h.shown.length, 0);
  }
});

test("priority Ask may bind its exact first turn before started, but only on armed live peer", () => {
  const h = harness();
  h.policy.setEnabled(true);
  h.send(approval());
  assert.equal(h.shown.length, 0);
  h.policy.expectStart(h.p);
  h.send(
    approval(900, 1, { thread_id: "../unsafe" }),
    approval(901, 1, { step: -1 }),
    approval(),
    approval(),
    approval(5, 1, { session_id: "other-session" }),
    approval(6, 2),
    event(1, "turn_started", facts()),
    approval(),
  );
  assert.equal(h.shown.length, 1);
  assert.deepEqual(h.shown[0].copy, {
    title: "Clew Desktop",
    body: "有操作等待审批",
    silent: true,
  });
  h.send(event(2, "turn_completed", facts()), approval(1), result(3));
  assert.equal(h.shown[0].closed, true);
  assert.equal(h.shown[1].copy.body, "本轮已完成");
});

test("resume cannot change the durable thread or replay a saved Ask; fresh request IDs are peer-local", () => {
  const h = harness();
  const a = {},
    b = {},
    unsupportedLegacy = {};
  const bindings = [
    [a, projectId, owner, "other-history-thread"],
    [b, anotherProjectId, owner, thread],
    [unsupportedLegacy, anotherProjectId, owner, "unsupported:legacy"],
  ];
  bindings.forEach(([p, proj, w, tid]) =>
    h.policy.bind(p, proj, w, tid, h.valid),
  );
  h.policy.setEnabled(true);
  [a, b, unsupportedLegacy].forEach((p) => {
    h.policy.expectStart(p);
    h.policy.observe(p, approval(0));
  });
  assert.equal(h.shown.length, 1);
  h.policy.expectStart(h.p);
  h.send(approval(0));
  assert.equal(h.shown.length, 2);
  h.policy.unbind(b);
  assert.equal(h.shown[0].closed, true);
  assert.equal(h.shown[1].closed, false);
});

test("failed, invalidated, answered, terminal and disconnected approval tickets reject stale activations", async () => {
  const h = harness();
  h.policy.setEnabled(true);
  h.send(
    event(1, "turn_started", facts()),
    { kind: "approval_failed", request_id: 3 },
    approval(3),
    approval(4),
    approval(5),
    approval(6),
    approval(7),
  );
  assert.equal(h.shown.length, 4);
  h.send({ kind: "approval_failed", request_id: 4 });
  h.send({ kind: "approval_invalidated", request_id: 6 });
  assert.equal(h.shown[2].closed, true);
  h.policy.approvalDeciding(h.p, 5);
  h.send(event(2, "turn_finishing", facts()), approval(8));
  assert(h.shown.every((n) => n.closed));
  h.shown.forEach((n) => n.events.click());
  h.send(
    event(3, "turn_completed", facts()),
    { kind: "disconnected" },
    result(4),
  );
  assert.equal(h.shown.length, 4);
  await tick();
  assert.deepEqual(h.opened, []);
});

test("valid click is exact window and durable route, once; OS close after click still permits the active guard", async () => {
  const h = harness();
  h.policy.setEnabled(true);
  let complete;
  h.state.wait = new Promise((resolve) => {
    complete = resolve;
  });
  h.turn(1, 1);
  const n = h.shown[0];
  n.events.click();
  n.events.click();
  n.events.close();
  complete();
  await tick();
  assert.deepEqual(h.opened, [
    { window: owner, route: { projectId, threadId: thread } },
  ]);
  assert(n.closed);
});

test("disable, removal, invalid binding and peer release revoke queued clicks and old notices", async () => {
  const cases = [
    (h) => {
      h.policy.setEnabled(false);
      h.policy.setEnabled(true);
    },
    (h) => h.policy.removeProject(projectId),
    (h) => {
      h.state.valid = false;
    },
    (h) => h.policy.unbind(h.p),
  ];
  for (const change of cases) {
    const h = harness();
    h.policy.setEnabled(true);
    let release;
    h.state.wait = new Promise((resolve) => {
      release = resolve;
    });
    h.turn(1, 1);
    h.shown[0].events.click();
    change(h);
    release();
    await tick();
    assert.deepEqual(h.opened, []);
    assert(h.shown[0].closed);
  }
});

test("native support, creation, show, close, and failure events are best-effort and bounded", () => {
  const h = harness();
  h.policy.setEnabled(true);
  const modes = ["unsupported", "throw-create", "throw-show", "failed-event"];
  for (let i = 0; i < modes.length; i++) {
    h.state.mode = modes[i];
    assert.doesNotThrow(() => h.turn(i * 3 + 1, i + 1));
  }
  assert.equal(h.shown.length, 0);
  h.state.mode = "normal";
  for (let i = 0; i < 20; i++) {
    const p = {};
    h.policy.bind(p, projectId, owner, undefined, h.valid);
    h.policy.expectStart(p);
    h.policy.observe(p, approval());
  }
  assert.equal(h.shown.length, 20);
  assert.equal(h.shown.filter((notice) => !notice.closed).length, 16);
  h.state.mode = "throw-close";
  assert.doesNotThrow(() => h.policy.setEnabled(false));
  assert(h.shown.every((n) => n.closed));
  h.policy.bind({}, projectId, otherWindow, undefined, h.valid);
});

test("notification opt-in is main owned across concurrent stale drafts, final flush and restart", async () => {
  const dir = await mkdtemp(
    path.join(tmpdir(), "cba-background-notification-unit-"),
  );
  try {
    const store = new DesktopStore(dir);
    await store.load();
    assert.equal(store.ui().backgroundNotifications, undefined);
    await store.saveUI({
      drafts: { first: "kept" },
      backgroundNotifications: true,
    });
    assert.equal(store.ui().backgroundNotifications, undefined);
    await Promise.all([
      store.setBackgroundNotifications(true),
      store.saveUI({
        drafts: { newer: "saved" },
        backgroundNotifications: false,
      }),
    ]);
    assert.equal(store.ui().backgroundNotifications, true);
    assert.equal(store.ui().drafts.newer, "saved");
    await Promise.all([
      store.setBackgroundNotifications(false),
      store.saveUI({
        drafts: { final: "last draft" },
        backgroundNotifications: true,
      }),
    ]);
    const reloaded = new DesktopStore(dir);
    await reloaded.load();
    assert.equal(reloaded.ui().backgroundNotifications, false);
    assert.equal(reloaded.ui().drafts.final, "last draft");
    assert.throws(
      () => reloaded.setBackgroundNotifications("true"),
      /invalid_boolean/,
    );
    const legacy = JSON.parse(await readFile(store.file, "utf8"));
    legacy.ui.backgroundNotifications = "true";
    await writeFile(store.file, JSON.stringify(legacy));
    await reloaded.load();
    assert.equal(reloaded.ui().backgroundNotifications, undefined);
    assert.equal(reloaded.ui().drafts.final, "last draft");
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("automatic command continuation has no completion popup; ordinary user turns still do", () => {
  const h = harness();
  h.policy.setEnabled(true);
  h.send(
    event(1, "turn_started", facts(1, { trigger: "command_completion" })),
    event(2, "turn_completed", facts(1)),
    result(3, "completed", { trigger: "command_completion" }),
  );
  assert.equal(h.shown.length, 0);
  h.turn(4, 2);
  assert.equal(h.shown.length, 1);
});

test("cold peer wake routes an early normal Ask only to the actual target; click is navigation only", async () => {
  const h = harness();
  const target = {},
    targetThread = "peer-target",
    targetSession = "target-runtime";
  h.policy.setEnabled(true);
  h.policy.bind(target, anotherProjectId, owner, targetThread, h.valid);
  const reject = h.policy.expectStart(target);
  reject();
  const ask = approval(7, 1, {
    thread_id: targetThread,
    session_id: targetSession,
    tool: "run_command",
    step: 1,
  });
  h.policy.observe(target, ask);
  assert.equal(h.shown.length, 0, "rejected claims cannot arm an Ask ticket");
  h.policy.expectStart(target);
  h.policy.observe(target, approval(8));
  assert.equal(
    h.shown.length,
    0,
    "a source Ask must never get the target route",
  );
  h.policy.observe(target, ask);
  h.policy.observe(
    target,
    event(1, "turn_started", {
      thread: targetThread,
      session: targetSession,
      turn: 1,
      trigger: "peer_thread",
    }),
  );
  assert.deepEqual(
    h.shown.map((n) => n.copy),
    [{ title: "Clew Desktop", body: "有操作等待审批", silent: true }],
  );
  assert.deepEqual(
    h.opened,
    [],
    "notification delivery itself cannot navigate",
  );
  h.shown[0].events.click();
  await tick();
  assert.deepEqual(h.opened, [
    {
      window: owner,
      route: { projectId: anotherProjectId, threadId: targetThread },
    },
  ]);
});
