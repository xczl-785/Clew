import assert from "node:assert/strict";
import { test } from "node:test";
import { BrowserControl } from "../src/main/browser-control.ts";

const tick = () => new Promise(setImmediate);
function scenario(run) {
  const control = new BrowserControl();
  const origin = "http://127.0.0.1:3901";
  const commands = [],
    replies = [],
    status = [];
  let url = origin + "/app";
  let live = true;
  let visible = true;
  control.setStatusListener((s) => status.push(s));
  const target = {
    origin,
    scope: "view A",
    project: "p",
    tab: "tab-a",
    contents: {
      getURL: () => url,
      isDestroyed: () => !live,
      async executeJavaScriptInIsolatedWorld(world, [{ code }], gesture) {
        assert.equal(world, 847);
        assert.equal(gesture, false);
        const args = JSON.parse(code.slice(code.lastIndexOf("})(") + 3, -1));
        commands.push(args);
        return run?.(args) ?? { status: "observed", controls: [], visible: [] };
      },
    },
    current: () => live,
    visible: () => visible,
  };
  function send(type, fields = {}, connection = "a") {
    control.observe(
      connection,
      {
        kind: "event",
        seq: 1,
        event: {
          type,
          thread: "thread-a",
          session: "writer-a",
          turn: 1,
          ...fields,
        },
      },
      async (id, outcome) => replies.push({ id, outcome }),
    );
  }
  function request(id, action, fields = {}, connection = "a") {
    send(
      "desktop_browser_request",
      {
        action,
        call: id,
        request_id: id,
        expires_at_ms: Date.now() + 4000,
        ...fields,
      },
      connection,
    );
  }
  const arm = () => {
    control.arm(target);
    assert.equal(control.claim("p", "view A", "a", "thread-a"), true);
    send("turn_started");
  };
  return {
    arm,
    control,
    target,
    send,
    request,
    commands,
    replies,
    status,
    hide: () => {
      visible = false;
      control.hidden("tab-a");
    },
    move: (s) => {
      url = s;
    },
    destroy: () => {
      live = false;
      control.closeTab("tab-a");
    },
  };
}

test("only armed project/scope/peer/turn sees bounded observations; a hidden tab stays the target", async () => {
  const f = scenario();
  f.request(1, { action: "observe" });
  await tick();
  assert.deepEqual(
    f.replies.map((e) => e.outcome.status),
    ["not_authorized"],
  );
  assert.deepEqual(f.commands, []);
  f.control.arm(f.target);
  assert.equal(f.control.claim("not-p", "view A", "a"), false);
  assert.equal(f.control.claim("p", "view B", "a"), false);
  assert.equal(f.control.claim("p", "view A", "a", "thread-a"), true);
  f.send("turn_started");
  f.hide();
  f.request(2, { action: "observe" }, {}, "b");
  f.request(3, { action: "observe" }, { turn: 2 });
  f.request(4, { action: "observe", selector: "p" });
  f.request(5, { action: "observe" });
  await tick();
  assert.deepEqual(
    f.commands.map((c) => [c.kind, c.visible]),
    [
      ["marker", undefined],
      ["perform", false],
    ],
  );
  assert.deepEqual(
    f.replies.map((r) => r.outcome.status),
    [
      "not_authorized",
      "not_authorized",
      "not_authorized",
      "invalid_action",
      "observed",
    ],
  );
  f.send("turn_result");
  f.request(6, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "not_authorized");
  assert.equal(f.status.at(-1), null);
});

test("stop or a queued page change before act never dispatches the action", async () => {
  for (const end of ["stop", "same-document", "cross-origin", "close"]) {
    let ready;
    const f = scenario((request) => {
      if (request.kind === "check")
        return new Promise((resolve) => {
          ready = resolve;
        });
      return { status: "cleared" };
    });
    f.arm();
    f.request(1, { action: "click", reference: 1 });
    f.request(2, { action: "click", reference: 1 });
    await tick();
    assert.equal(f.replies.at(-1).outcome.status, "busy");
    if (end === "stop") f.control.stop();
    if (end === "same-document") f.control.sameDocumentChange("tab-a");
    if (end === "cross-origin") {
      assert(
        f.control.beforePageNavigation("tab-a", "http://127.0.0.1:3901/ok"),
      );
      assert(
        !f.control.beforePageNavigation("tab-a", "http://127.0.0.1:3902/no"),
      );
    }
    if (end === "close") f.destroy();
    ready({ status: "ready" });
    await tick();
    assert.equal(f.commands.filter((c) => c.kind === "perform").length, 0, end);
    assert.equal(
      f.replies.find((r) => r.id === 1).outcome.status,
      "revoked_before_dispatch",
      end,
    );
    f.control.stop();
  }
});

test("one dispatched action is not repeated after a revoked unknown outcome", async () => {
  let finish;
  const f = scenario((c) =>
    c.kind === "check"
      ? { status: "ready" }
      : c.kind === "perform"
        ? new Promise((resolve) => {
            finish = resolve;
          })
        : { status: "cleared" },
  );
  f.arm();
  f.request(1, { action: "click", reference: 1 });
  await tick();
  f.control.stop();
  finish({ status: "action_issued" });
  await tick();
  assert.equal(f.commands.filter((c) => c.kind === "perform").length, 1);
  assert.equal(f.replies.at(-1).outcome.status, "action_outcome_unknown");
});
