import assert from "node:assert/strict";
import { test } from "node:test";
import { BrowserControl } from "../src/main/browser-control.ts";
import { ordinaryPublicLink } from "../src/main/browser-preview-url.ts";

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
    zone: "local",
    label: origin,
    manualLocalOrigin: true,
    navigatePublic: async () => false,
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
  const start = (targets = [target]) => {
    assert.equal(
      control.beginTurn("p", "view A", "a", targets, "thread-a"),
      true,
    );
    send("turn_started");
  };
  return {
    start,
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

test("only the root originating turn can select a live in-scope tab, hidden or visible", async () => {
  const f = scenario();
  f.request(1, { action: "observe" });
  f.start([
    f.target,
    { ...f.target, tab: "tab-other-conversation", scope: "view B" },
    { ...f.target, tab: "tab-also-in-view-A", origin: f.target.origin },
  ]);
  assert.equal(
    f.status.length,
    0,
    "starting a chat does not start page control",
  );
  f.hide();
  f.request(2, { action: "observe" }, {}, "b");
  f.request(3, { action: "observe" }, { turn: 2 });
  f.request(4, { action: "observe", selector: "p" });
  f.request(5, { action: "observe" });
  f.request(6, { action: "observe", tab: "tab-other-conversation" });
  f.request(7, { action: "observe", tab: "tab-a" });
  await tick();
  assert.deepEqual(
    f.commands.map((c) => [c.kind, c.visible]),
    [["perform", false]],
  );
  assert.deepEqual(
    f.replies.map((r) => r.outcome.status),
    [
      "not_authorized",
      "not_authorized",
      "not_authorized",
      "invalid_action",
      "choose_tab",
      "unknown_tab",
      "observed",
    ],
  );
  assert.deepEqual(
    f.replies[4].outcome.tabs.map((entry) => entry.tab),
    ["tab-a", "tab-also-in-view-A"],
  );
  assert.equal(f.control.beginTurn("p", "view B", "b", [], "thread-b"), true);
  f.send("turn_started", { thread: "thread-b" }, "b");
  f.request(8, { action: "observe" });
  f.request(9, { action: "observe" }, { thread: "thread-b" }, "b");
  await tick();
  assert.equal(f.replies.find((r) => r.id === 8).outcome.status, "observed");
  assert.equal(f.replies.find((r) => r.id === 9).outcome.status, "busy");
  f.send("turn_result");
  f.request(10, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "not_authorized");
  assert.equal(f.status.at(-1), null);
  f.control.reset();
});

test("a new task gets its own default binding; no page can be picked up after send", async () => {
  const f = scenario();
  f.start([]);
  f.request(1, { action: "observe", tab: "tab-a" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "no_eligible_tab");
  f.send("turn_result");
  f.start();
  f.request(2, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observed");
  f.control.reset();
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
    f.start();
    f.request(100, { action: "observe" });
    await tick();
    f.request(101, { action: "click", reference: 1 });
    f.request(102, { action: "click", reference: 1 });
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
    assert.equal(
      f.commands.filter(
        (c) => c.kind === "perform" && c.action.action === "click",
      ).length,
      0,
      end,
    );
    assert.equal(
      f.replies.find((r) => r.id === 101).outcome.status,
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
      : c.kind === "perform" && c.action.action === "click"
        ? new Promise((resolve) => {
            finish = resolve;
          })
        : { status: "cleared" },
  );
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.request(2, { action: "click", reference: 1 });
  await tick();
  f.control.stop();
  finish({ status: "action_issued" });
  await tick();
  assert.equal(
    f.commands.filter(
      (c) => c.kind === "perform" && c.action.action === "click",
    ).length,
    1,
  );
  assert.equal(f.replies.at(-1).outcome.status, "action_outcome_unknown");
});

test("public links are confined to ordinary same-origin HTTPS navigation", () => {
  const origin = "https://example.com";
  assert.equal(
    ordinaryPublicLink(origin + "/docs", origin)?.href,
    origin + "/docs",
  );
  for (const url of [
    "http://example.com/docs",
    "https://example.org/docs",
    "https://127.0.0.1/docs",
    origin + "/docs?next=example.org",
    origin + "/%61dmin",
    "https://user@example.com/docs",
    "file:///some-file.txt",
  ])
    assert.equal(ordinaryPublicLink(url, origin), null, url);
});

test("direct web opening is per manual task and Stop before dispatch also revokes this path", async () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  const publicPage = new URL("https://example.com/docs");
  const local = new URL("http://127.0.0.1:9999/preview");
  assert.equal(
    f.control.reserveOpen("a", turn, publicPage, "public").problem,
    "browser_stopped",
  );
  assert(
    f.control.beginTurn(
      "p",
      "view A",
      "a",
      [],
      "thread-a",
      "Use my preview at " + local.origin + " for the work.",
    ),
  );
  f.send("turn_started");
  assert.equal(
    f.control.reserveOpen("b", turn, publicPage, "public").problem,
    "browser_stopped",
  );
  assert.equal(
    f.control.reserveOpen(
      "a",
      turn,
      new URL("http://127.0.0.1:9998/preview"),
      "local",
    ).problem,
    "target_unavailable",
  );
  const grant = f.control.reserveOpen("a", turn, local, "local");
  assert.equal(grant.current(), true);
  grant.present("exact-tab");
  assert.equal(f.status.at(-1).phase, "opening");
  f.control.stop();
  assert.equal(grant.signal.aborted, true);
  assert.equal(grant.dispatch(), false);
  assert.equal(
    f.control.reserveOpen("a", turn, publicPage, "public").problem,
    "browser_stopped",
  );
});

test("normal completion lets already-dispatched read navigation finish, unlike browser Stop", () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  f.start();
  const grant = f.control.reserveOpen(
    "a",
    turn,
    new URL("https://example.com/"),
    "public",
  );
  assert.equal(grant.dispatch(), true);
  f.send("turn_finishing");
  assert.equal(grant.signal.aborted, false);
  assert.equal(grant.current(), false);
  assert.equal(
    f.control.reserveOpen("a", turn, new URL("https://example.com/"), "public")
      .problem,
    "browser_stopped",
  );
});
