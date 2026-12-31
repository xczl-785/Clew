import assert from "node:assert/strict";
import { test } from "node:test";
import { DesktopTaskSource } from "../src/main/desktop-task-source.ts";
import { BrowserControl } from "../src/main/browser-control.ts";
import {
  agentReadingAddress,
  allowedPreviewRequest,
  ordinaryPublicLink,
} from "../src/main/browser-preview-url.ts";

const tick = () => new Promise(setImmediate);
function scenario(run, visual) {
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
        const args = JSON.parse(
          code.slice(
            code.lastIndexOf("})(") + 3,
            code.lastIndexOf(",function secretField"),
          ),
        );
        commands.push(args);
        if (args.kind === "overlay") return { status: "ready" };
        if (args.kind === "present" || args.kind === "press")
          return visual?.(args) ?? { status: "ready" };
        return run?.(args) ?? { status: "observed", controls: [], visible: [] };
      },
    },
    current: () => live,
    visible: () => visible,
    captureCurrent: () => null,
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
          task_input_id: "manual-" + connection,
          ...fields,
        },
      },
      async (id, outcome, image) =>
        replies.push({ id, outcome, ...(image ? { image } : {}) }),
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
    const task = new DesktopTaskSource(
      "a",
      "p",
      "view A",
      "manual-a",
      "thread-a",
    );
    assert.equal(control.beginTurn(task, targets), true);
    send("turn_started");
    return task;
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
      "browser_route_unmatched",
      "browser_route_unmatched",
      "browser_route_unmatched",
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
  assert.deepEqual(
    f.status.map(({ connection, scope, tab }) => ({ connection, scope, tab })),
    [
      { connection: "a", scope: "view A", tab: "tab-a" },
      { connection: "a", scope: "view A", tab: "tab-a" },
    ],
  );
  assert.equal(
    f.control.beginTurn(
      new DesktopTaskSource("b", "p", "view B", "manual-b", "thread-b"),
      [],
    ),
    true,
  );
  f.send("turn_started", { thread: "thread-b" }, "b");
  f.request(8, { action: "observe" });
  f.request(9, { action: "observe" }, { thread: "thread-b" }, "b");
  await tick();
  assert.equal(f.replies.find((r) => r.id === 8).outcome.status, "observed");
  assert.equal(f.replies.find((r) => r.id === 9).outcome.status, "busy");
  f.send("turn_result");
  f.request(10, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "browser_route_unmatched");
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
    if (end === "stop") f.control.stop(f.status.findLast(Boolean)?.stopToken);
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
      end === "stop" ? "browser_stopped" : "revoked_before_dispatch",
      end,
    );
    f.control.stop(f.status.findLast(Boolean)?.stopToken);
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
  f.control.stop(f.status.findLast(Boolean)?.stopToken);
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

test("ordinary dev URLs stay loopback and cannot be taken up by a public guest", () => {
  for (const raw of [
    "http://localhost:5163/preview",
    "http://127.0.0.1:5163/preview",
    "https://[::1]:5163/preview",
  ]) {
    assert.equal(agentReadingAddress(raw)?.zone, "local");
    assert.equal(allowedPreviewRequest(raw, "public"), null);
  }
  for (const raw of [
    "http://192.168.1.6:5163/preview",
    "https://192.168.1.6:5163/preview",
    "https://service.internal/preview",
    "http://localhost:5163/login",
    "http://localhost:5163/preview?token=fixture",
    "http://fixture@localhost:5163/preview",
  ])
    assert.equal(agentReadingAddress(raw), null, raw);
});

test("a manual task can open an unnamed loopback preview and Stop before dispatch revokes it", async () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  const publicPage = new URL("https://example.com/docs");
  const local = new URL("http://127.0.0.1:9999/preview");
  assert.equal(
    f.control.reserveOpen("a", "manual-a", turn, publicPage).problem,
    "browser_route_unmatched",
  );
  assert(
    f.control.beginTurn(
      new DesktopTaskSource("a", "p", "view A", "manual-a", "thread-a"),
      [],
      "Verify the project page interaction.",
    ),
  );
  f.send("turn_started");
  assert.equal(
    f.control.reserveOpen("b", "manual-b", turn, publicPage).problem,
    "browser_route_unmatched",
  );
  const grant = f.control.reserveOpen("a", "manual-a", turn, local);
  assert(!("problem" in grant));
  assert.equal(grant.current(), true);
  grant.present("exact-tab");
  assert.deepEqual(
    { ...f.status.at(-1), stopToken: "<opaque>" },
    {
      connection: "a",
      scope: "view A",
      tab: "exact-tab",
      stopToken: "<opaque>",
      origin: local.origin,
      phase: "opening",
    },
  );
  f.control.stop(f.status.findLast(Boolean)?.stopToken);
  assert.equal(grant.signal.aborted, true);
  assert.equal(grant.dispatch(), false);
  assert.equal(
    f.control.reserveOpen("a", "manual-a", turn, publicPage).problem,
    "browser_stopped",
  );
});

test("origin pins belong to an active binding, not an open operation or reused task ID", () => {
  for (const ending of [
    "turn_finishing",
    "turn_result",
    "stop",
    "disconnect",
  ]) {
    const f = scenario();
    f.start();
    const grant = f.control.reserveOpen(
      "a",
      "manual-a",
      { thread: "thread-a", session: "writer-a", turn: 1 },
      new URL("https://example.com/docs"),
    );
    assert(!("problem" in grant));
    grant.present("new-tab");
    assert.equal(grant.dispatch(), true);
    assert.equal(grant.originPin.current(), true);
    const stopToken = f.status.findLast(Boolean).stopToken;
    grant.release();
    assert.equal(grant.current(), false);
    assert.equal(
      grant.originPin.current(),
      true,
      "load completion is not task completion",
    );
    if (ending === "stop") f.control.stop(stopToken);
    else if (ending === "disconnect") f.control.cancelConnection("a");
    else f.send(ending, { outcome: "completed" });
    assert.equal(grant.originPin.current(), false, ending);
    f.control.reset();
    f.start();
    assert.equal(
      grant.originPin.current(),
      false,
      "same IDs do not revive old binding",
    );
  }
});

test("direct open arbitration admits exact reuse even after four real navigations", () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  const reserve = (path) =>
    f.control.reserveOpen(
      "a",
      "manual-a",
      turn,
      new URL("https://example.com" + path),
    );
  f.start();
  for (let n = 1; n <= 4; n++) {
    const grant = reserve("/new-" + n);
    assert(!("problem" in grant));
    assert.equal(grant.dispatch(), true);
    grant.release();
  }
  const reuse = reserve("/new-1");
  assert(!("problem" in reuse), JSON.stringify(reuse));
  assert.equal(reuse.current(), true);
  reuse.release(); // BrowserPreviews doesn't dispatch for a reused native tab.
});

test("the exact dispatched loading tab may be read back without acquiring its navigation lease", () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  const reserve = (path) =>
    f.control.reserveOpen(
      "a",
      "manual-a",
      turn,
      new URL("https://example.com" + path),
    );
  f.start();
  const first = reserve("/own");
  first.present("native-tab");
  assert.deepEqual(reserve("/own"), { problem: "client_unavailable" });
  assert.equal(first.dispatch(), true);
  const repeated = reserve("/own");
  assert.equal(repeated.loadingTab, "native-tab");
  assert.equal(repeated.current(), true);
  assert(!("dispatch" in repeated));
  assert(!("release" in repeated));
  assert.deepEqual(reserve("/other"), { problem: "client_unavailable" });
  f.control.stop(f.status.findLast(Boolean).stopToken);
  assert.equal(repeated.current(), false);
  assert.equal(repeated.signal.aborted, true);
});

test("new-network allowance is spent exactly once at live dispatch", () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  const reserve = () =>
    f.control.reserveOpen(
      "a",
      "manual-a",
      turn,
      new URL("https://example.com/new"),
    );
  f.start();

  for (let n = 0; n < 6; n++) {
    const unstarted = reserve();
    assert.equal(unstarted.newNavigationProblem(), undefined);
    assert.deepEqual(reserve(), { problem: "client_unavailable" });
    unstarted.release();
    assert.equal(unstarted.dispatch(), false);
  }
  for (let n = 0; n < 4; n++) {
    const dispatching = reserve();
    assert.equal(dispatching.newNavigationProblem(), undefined);
    assert.equal(dispatching.dispatch(), true);
    assert.equal(dispatching.dispatch(), false);
    assert.deepEqual(reserve(), { problem: "client_unavailable" });
    dispatching.release();
  }

  const capped = reserve();
  assert.equal(capped.current(), true, "same-tab lookup is still admitted");
  assert.equal(capped.newNavigationProblem(), "browser_open_limit");
  assert.equal(capped.dispatch(), false);
  capped.release();
  f.send("turn_finishing");
  f.start();
  const subsequent = reserve();
  assert.equal(subsequent.newNavigationProblem(), undefined);
  subsequent.release();
});

test("normal completion lets already-dispatched read navigation finish, unlike browser Stop", () => {
  const f = scenario();
  const turn = { thread: "thread-a", session: "writer-a", turn: 1 };
  f.start();
  const grant = f.control.reserveOpen(
    "a",
    "manual-a",
    turn,
    new URL("https://example.com/"),
  );
  assert.equal(grant.dispatch(), true);
  f.send("turn_finishing");
  assert.equal(grant.signal.aborted, false);
  assert.equal(grant.current(), false);
  assert.equal(
    f.control.reserveOpen(
      "a",
      "manual-a",
      turn,
      new URL("https://example.com/"),
    ).problem,
    "browser_route_unmatched",
  );
});

test("stale, unscoped, and repeated terminal facts do not detach a later Desktop input", async () => {
  const f = scenario();
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  const oldToken = f.status.findLast(Boolean).stopToken;
  f.send("turn_finishing");
  assert(
    f.control.beginTurn(
      new DesktopTaskSource("a", "p", "view A", "fresh-input", "thread-a"),
      [f.target],
    ),
  );
  f.send("turn_result");
  f.send("turn_cancelled");
  f.send("turn_result", {
    task_input_id: undefined,
    thread: undefined,
    session: undefined,
  });
  // A real typed request may arrive just before the separate turn_started fact.
  f.request(2, { action: "list" }, { task_input_id: "fresh-input", turn: 2 });
  f.send("turn_started", { task_input_id: "fresh-input", turn: 2 });
  f.send("turn_started", { task_input_id: "fresh-input", turn: 2 });
  f.send("turn_finishing", { task_input_id: "fresh-input", turn: 1 });
  f.send("turn_cancelled", { task_input_id: "fresh-input", turn: undefined });
  f.control.stop(oldToken);
  f.request(
    3,
    { action: "observe" },
    { task_input_id: "fresh-input", turn: 2 },
  );
  await tick();
  assert.equal(f.replies.find((r) => r.id === 2).outcome.status, "listed");
  assert.equal(f.replies.find((r) => r.id === 3).outcome.status, "observed");
  f.control.stop(f.status.findLast(Boolean).stopToken);
  f.request(4, { action: "list" }, { task_input_id: "fresh-input", turn: 2 });
  f.send("turn_result", {
    task_input_id: "fresh-input",
    thread: undefined,
    session: undefined,
  });
  f.request(5, { action: "list" }, { task_input_id: "fresh-input", turn: 2 });
  await tick();
  assert.equal(
    f.replies.find((r) => r.id === 4).outcome.status,
    "browser_stopped",
  );
  assert.equal(
    f.replies.find((r) => r.id === 5).outcome.status,
    "browser_route_unmatched",
  );
});

test("long thinking does not expire the task; closing a tab only invalidates that target", async (suite) => {
  const f = scenario();
  f.start([f.target, { ...f.target, tab: "tab-b" }]);
  const start = Date.now();
  suite.mock.method(Date, "now", () => start + 8 * 60 * 1000);
  f.request(1, { action: "list" });
  f.request(2, { action: "observe", tab: "tab-a" });
  await tick();
  assert.equal(f.replies.find((r) => r.id === 1).outcome.tabs.length, 2);
  assert.equal(f.replies.find((r) => r.id === 2).outcome.status, "observed");
  f.control.closeTab("tab-a");
  f.request(3, { action: "observe" });
  f.request(4, { action: "list" }, { expires_at_ms: Date.now() - 1 });
  f.request(5, { action: "observe", tab: "tab-b" });
  await tick();
  assert.deepEqual(
    f.replies.find((r) => r.id === 3).outcome.tabs.map((t) => t.tab),
    ["tab-b"],
  );
  assert.equal(
    f.replies.find((r) => r.id === 3).outcome.status,
    "target_changed",
  );
  assert.equal(f.replies.find((r) => r.id === 4).outcome.status, "expired");
  assert.equal(f.replies.find((r) => r.id === 5).outcome.status, "observed");
  f.control.reset();
});

test("an uncertain action expires its lease, not the existing tab identity", async () => {
  let act;
  const f = scenario((args) => {
    if (args.kind === "check") return { status: "ready" };
    if (args.kind === "perform" && args.action.action === "click")
      return new Promise((resolve) => {
        act = resolve;
      });
    return { status: "observed", controls: [], visible: [] };
  });
  f.start();
  f.request(1, { action: "observe", tab: "tab-a" });
  await tick();
  f.request(
    2,
    { action: "click", reference: 1 },
    { expires_at_ms: Date.now() + 30 },
  );
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(
    f.replies.find((r) => r.id === 2)?.outcome.status,
    "action_outcome_unknown",
  );
  f.request(3, { action: "list" });
  await tick();
  assert.deepEqual(
    f.replies.at(-1).outcome.tabs.map((t) => t.tab),
    ["tab-a"],
  );
  f.request(4, { action: "click", reference: 1 });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
  act?.({ status: "action_issued" });
  await tick();
  assert.equal(f.replies.filter((r) => r.id === 2).length, 1);
});

test("replacing a document retains only the same admitted tab and origin", async () => {
  const f = scenario();
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.control.documentChanged("tab-a");
  f.control.replaceDocument({ ...f.target, origin: "http://127.0.0.1:9999" });
  assert.equal(
    f.control.canOperate(
      "a",
      "manual-a",
      { thread: "thread-a", session: "writer-a", turn: 1 },
      "tab-a",
    ),
    true,
  );
  f.control.replaceDocument({ ...f.target, current: () => false });
  f.request(2, { action: "list" });
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome.tabs, []);
  f.control.replaceDocument(f.target);
  f.request(3, { action: "list" });
  await tick();
  assert.deepEqual(
    f.replies.at(-1).outcome.tabs.map((t) => t.tab),
    ["tab-a"],
  );
});

test("refresh uses the observed tab and reports dispatch separately from readback", async () => {
  const f = scenario((args) =>
    args.kind === "check" ? { status: "ready" } : undefined,
  );
  let issued = 0;
  f.target.loadReadingDocument = async (current, started) => {
    assert(current());
    started();
    issued++;
    f.control.documentChanged("tab-a");
    return { status: "refresh_ready" };
  };
  f.start();
  f.request(1, { action: "refresh" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
  f.request(2, { action: "observe", tab: "tab-a" });
  await tick();
  f.request(3, { action: "refresh" });
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "refresh_ready",
    tab: "tab-a",
    started: true,
    observation_required: true,
  });
  assert.equal(issued, 1);
  f.request(4, { action: "click", reference: 1 });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
});

test("trusted annotation holds browser actions and preserves explicit return-control ownership", async () => {
  const f = scenario();
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  const token = f.status.at(-1).stopToken;
  assert(f.control.beginAnnotation("view A"));
  assert.equal(f.status.at(-1).phase, "paused");
  f.request(2, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "browser_paused");
  f.control.setPaused(token, false);
  assert.equal(f.status.at(-1).phase, "paused");
  f.control.endAnnotation("view A");
  assert.equal(f.status.at(-1).phase, "paused");
  f.control.setPaused(token, false);
  assert.equal(f.status.at(-1).phase, "running");
  f.request(3, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observed");
});

test("explicit navigation only uses the current observed tab and rejects late success after a close", async () => {
  const f = scenario((args) =>
    args.kind === "check" ? { status: "ready" } : undefined,
  );
  let finish;
  const url = "http://127.0.0.1:3901/other";
  f.target.loadReadingDocument = (current, started, destination) => {
    assert(current());
    assert.equal(destination, url);
    started();
    return new Promise((resolve) => {
      finish = () => {
        assert(!current());
        resolve({ status: "navigation_ready" });
      };
    });
  };
  f.start();
  f.request(1, { action: "navigate", tab: "tab-a", url, reference: 1 });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "invalid_action");
  f.request(2, { action: "observe", tab: "tab-a" });
  await tick();
  f.request(3, { action: "navigate", tab: "another", url });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
  assert.equal(finish, undefined);
  f.request(4, { action: "navigate", tab: "tab-a", url });
  await tick();
  assert(finish);
  f.control.closeTab("tab-a");
  finish();
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "action_outcome_unknown",
    tab: "tab-a",
    started: true,
  });
});

test("local screenshot uses the same active host task and keeps PNG off result metadata", async () => {
  for (const freshGuest of [false, true]) {
    const f = scenario((args) =>
      ["check", "perform"].includes(args.kind) &&
      args.action.action === "screenshot"
        ? { status: "ready" }
        : undefined,
    );
    f.target.captureViewport = async () => ({
      status: "captured",
      capturePng: "fixture-png",
    });
    f.target.captureCurrent = () => null;
    const task = f.start();
    f.target.captureSource = (source) => freshGuest && source === task;
    f.request(1, { action: "observe", tab: "tab-a" });
    await tick();
    f.request(2, { action: "screenshot" });
    await tick();
    assert.equal(
      f.replies.at(-1).outcome.status,
      freshGuest ? "captured" : "capture_source_ineligible",
    );
    assert.equal(
      f.replies.at(-1).image,
      freshGuest ? "fixture-png" : undefined,
    );
    assert(!JSON.stringify(f.replies.at(-1).outcome).includes("fixture-png"));
  }
});

test("stop while capture is in flight discards native pixels", async () => {
  let release;
  const f = scenario((args) =>
    ["check", "perform"].includes(args.kind) &&
    args.action.action === "screenshot"
      ? { status: "ready" }
      : undefined,
  );
  f.target.captureViewport = () =>
    new Promise((resolve) => {
      release = resolve;
    });
  f.target.captureCurrent = () => null;
  const task = f.start();
  f.target.captureSource = (source) => source === task;
  f.request(1, { action: "observe", tab: "tab-a" });
  await tick();
  f.request(2, { action: "screenshot" });
  await tick();
  assert(release);
  f.control.stop(f.status.at(-1).stopToken);
  release({ status: "captured", capturePng: "discard-me" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "browser_stopped");
  assert.equal(f.replies.at(-1).image, undefined);
});

test("candidate 13 is reachable and truncation offers another bounded list page", async () => {
  const f = scenario();
  const targets = Array.from({ length: 40 }, (_, i) => ({
    ...f.target,
    tab: "tab-" + (i + 1),
  }));
  f.start([...targets, { ...f.target, tab: "foreign", scope: "view B" }]);
  f.request(1, { action: "list" });
  assert.deepEqual(f.replies.at(-1).outcome.tabs[12], {
    tab: "tab-13",
    label: f.target.label,
    candidate_number: 13,
  });
  assert.equal(f.replies.at(-1).outcome.tabs.length, 32);
  assert.equal(f.replies.at(-1).outcome.truncated, true);
  assert.equal(f.replies.at(-1).outcome.next_offset, 32);
  const longestOrigin =
    "https://" +
    ["a".repeat(63), "b".repeat(63), "c".repeat(63), "d".repeat(61)].join(".") +
    ".:65535";
  const worstCase = {
    ...f.replies.at(-1).outcome,
    next_offset: 0xffffffff,
    tabs: f.replies.at(-1).outcome.tabs.map((t) => ({
      ...t,
      tab: "00000000-0000-4000-8000-000000000000",
      label: longestOrigin,
      candidate_number: 0xffffffff,
    })),
  };
  assert(Buffer.byteLength(JSON.stringify(worstCase)) < 12 * 1024);
  f.request(2, { action: "list", offset: 32 });
  const second = f.replies.at(-1).outcome;
  assert.equal(second.status, "listed");
  assert.equal(second.tabs.length, 8);
  assert.equal(second.tabs[0].candidate_number, 33);
  assert.equal(second.tabs.at(-1).tab, "tab-40");
  assert.equal(second.truncated, undefined);
  f.request(6, { action: "list", offset: 40 });
  assert.deepEqual(f.replies.at(-1).outcome, { status: "listed", tabs: [] });
  f.request(7, { action: "observe", offset: 32 });
  assert.equal(f.replies.at(-1).outcome.status, "invalid_action");
  f.request(8, { action: "observe" });
  assert.equal(f.replies.at(-1).outcome.status, "choose_tab");
  assert.equal(f.replies.at(-1).outcome.next_offset, 32);
  f.request(9, { action: "observe", tab: "tab-13" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observed");
  assert.equal(f.status.at(-1).tab, "tab-13");
});

test("takeover cancels a not-yet-dispatched action, replies promptly, and requires observation after return", async () => {
  const f = scenario(
    (args) =>
      args.kind === "check"
        ? { status: "ready" }
        : args.kind === "perform" && args.action.action === "click"
          ? { status: "action_issued" }
          : undefined,
    () => ({ status: "ready", point: { x: 20, y: 40 } }),
  );
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  const token = f.status.at(-1).stopToken;
  f.request(2, { action: "click", reference: 1 });
  await tick();
  assert(f.commands.some((c) => c.kind === "present"));
  f.control.setPaused("wrong-token", true);
  assert.equal(f.status.at(-1).phase, "acting");
  f.control.setPaused(token, true);
  await tick();
  assert.equal(f.status.at(-1).phase, "paused");
  assert.equal(f.replies.at(-1).outcome.status, "browser_paused");
  f.request(3, { action: "observe" });
  assert.equal(f.replies.at(-1).outcome.status, "browser_paused");
  f.control.setPaused(token, false);
  f.request(4, { action: "scroll", direction: "down" });
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
  f.request(5, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observed");
  assert.equal(
    f.commands.filter(
      (c) => c.kind === "perform" && c.action.action === "click",
    ).length,
    0,
  );
  assert.equal(f.replies.filter((r) => r.id === 2).length, 1);
  f.control.stop(token);
  f.request(6, { action: "observe" });
  assert.equal(f.replies.at(-1).outcome.status, "browser_stopped");
});

test("same-origin replacement remounts a lease without accepting stale refs", async () => {
  const f = scenario();
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.control.documentChanged("tab-a", true);
  f.request(2, { action: "observe" });
  assert.equal(f.replies.at(-1).outcome.status, "page_loading");
  f.control.replaceDocument({ ...f.target });
  assert.equal(f.commands.at(-1).kind, "overlay");
  f.request(3, { action: "click", reference: 1 });
  assert.equal(f.replies.at(-1).outcome.status, "observe_first");
  f.request(4, { action: "observe" });
  await tick();
  assert.equal(f.replies.at(-1).outcome.status, "observed");
  f.control.hidden("tab-a");
  assert.equal(f.commands.at(-1).kind, "marker");
  f.control.reset();
  assert.equal(f.commands.at(-1).kind, "clear");
});

test("expiry during the visual beat does not dispatch any page input", async () => {
  const f = scenario(
    (c) => (c.kind === "check" ? { status: "ready" } : undefined),
    () => ({ status: "ready", point: { x: 10, y: 10 } }),
  );
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.request(
    2,
    { action: "click", reference: 1 },
    { expires_at_ms: Date.now() + 35 },
  );
  await new Promise((resolve) => setTimeout(resolve, 75));
  assert.equal(f.replies.at(-1).outcome.status, "expired");
  assert(f.commands.some((c) => c.kind === "present"));
  assert(
    !f.commands.some(
      (c) => c.kind === "perform" && c.action.action === "click",
    ),
  );
});

test("takeover after dispatch reports uncertain outcome once even if the guest later replies", async () => {
  let finish;
  const f = scenario((c) => {
    if (c.kind === "check") return { status: "ready" };
    if (c.kind === "perform" && c.action.action === "click")
      return new Promise((resolve) => {
        finish = resolve;
      });
  });
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.request(2, { action: "click", reference: 1 });
  await tick();
  assert(finish);
  f.control.setPaused(f.status.at(-1).stopToken, true);
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "action_outcome_unknown",
    started: true,
  });
  finish({ status: "action_issued" });
  await tick();
  assert.equal(f.replies.filter((r) => r.id === 2).length, 1);
});

test("observe forwards bounded viewport and an explicit reason for an empty result", async () => {
  const f = scenario((c) =>
    c.kind === "perform"
      ? {
          status: "observed",
          controls: [],
          visible: [],
          limited: true,
          viewport: {
            scroll_y: 12000,
            viewport_height: 720,
            scroll_height: 44000,
            hash: "#widgetResizable-prop",
            url: "never echo raw address",
          },
          empty_reason: "scan_budget_exhausted",
        }
      : undefined,
  );
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "observed",
    controls: [],
    visible: [],
    limited: true,
    viewport: {
      scroll_y: 12000,
      viewport_height: 720,
      scroll_height: 44000,
      hash: "#widgetResizable-prop",
    },
    empty_reason: "scan_budget_exhausted",
  });
});

test("observe remaps truncation markers to retained text without changing limited", async () => {
  const f = scenario((c) =>
    c.kind === "perform"
      ? {
          status: "observed",
          controls: [],
          visible: [null, "normal", "cut", "A".repeat(200)],
          truncated_text_indices: [0, 2, 2, -1, "1", 90],
          limited: false,
        }
      : undefined,
  );
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "observed",
    controls: [],
    visible: ["normal", "cut", "A".repeat(150)],
    truncated_text_indices: [1, 2],
    limited: false,
  });
});

test("screenshot preserves fixed refusal reasons and never asks the guest after preflight fails", async () => {
  const f = scenario();
  f.target.zone = "public";
  f.target.captureCurrent = () => "private_traffic";
  f.start();
  f.request(1, { action: "observe" });
  await tick();
  f.request(2, { action: "screenshot" });
  await tick();
  assert.deepEqual(f.replies.at(-1).outcome, {
    status: "capture_ineligible",
    tab: "tab-a",
    reason: "private_traffic",
  });
  assert(!f.commands.some((x) => x.action?.action === "screenshot"));
});
