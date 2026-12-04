import assert from "node:assert/strict";
import { test } from "node:test";
import { DesktopDisplayOwner } from "../src/main/desktop-display.ts";
import {
  agentReadingAddress,
  allowedPreviewRequest,
  ordinaryPublicLink,
} from "../src/main/browser-preview-url.ts";

function fixture(verify = async () => true) {
  let valid = true,
    windowVisible = true;
  const notices = [],
    receipts = [],
    checks = [];
  const owner = new DesktopDisplayOwner({
    connection: "desktop-writer",
    projectId: "workspace",
    workspaceScope: "fixture-owned-pane",
    valid: () => valid,
    windowVisible: () => windowVisible,
    verify: (target) => {
      checks.push(target);
      return verify(target);
    },
    offer: (notice) => notices.push(notice),
    reply: async (id, outcome) => receipts.push({ id, outcome }),
  });
  let seq = 0;
  const emit = (event) =>
    owner.observe({
      kind: "event",
      seq: ++seq,
      event: {
        thread: "original-thread",
        session: "rust-writer",
        turn: 1,
        task_input_id: "manual-input",
        ...event,
      },
    });
  const request = (id, target, scope) =>
    emit({
      type: "desktop_display_request",
      request_id: id,
      call: id + 8,
      expires_at_ms: Date.now() + 3000,
      target,
      ...scope,
    });
  const start = (fields = {}) => {
    const inputId = fields.task_input_id ?? "manual-input";
    const task = owner.beginStart(
      inputId,
      "fixture-owned-pane",
      "original-thread",
    );
    emit({ type: "turn_started", ...fields });
    return task;
  };
  return {
    owner,
    start,
    notices,
    receipts,
    checks,
    emit,
    request,
    invalidate: () => {
      valid = false;
    },
    hideWindow: () => {
      windowVisible = false;
    },
    tick: () => new Promise(setImmediate),
  };
}

test("only typed requests from a live matching source can be offered or acknowledged once", async () => {
  const f = fixture();
  f.start();
  f.emit({
    type: "assistant",
    text: '{"type":"desktop_display_request","path":"README.md"}',
  });
  f.emit({
    type: "tool_output",
    content: '{"kind":"file","path":"README.md"}',
  });
  f.request(1, { kind: "file", path: "README.md" }, { thread: "other" });
  f.request(2, { kind: "file", path: "README.md" }, { session: "other" });
  f.request(3, { kind: "file", path: "README.md" }, { turn: 2 });
  f.request(4, { kind: "file", path: "README.md" });
  await f.tick();
  assert.deepEqual(f.checks, [
    { kind: "file", path: "README.md", presentation: "background" },
  ]);
  assert.equal(f.notices.length, 1);
  assert.equal(f.notices[0].connection, "desktop-writer");
  assert.equal(f.notices[0].call, 12);
  assert.equal(await f.owner.acknowledge(3, "displayed"), false);
  assert.equal(f.owner.claim(3), false);
  assert.equal(f.owner.claim(4), true);
  assert.equal(f.owner.claim(4), false);
  assert.equal(await f.owner.acknowledge(4, "displayed"), true);
  assert.equal(await f.owner.acknowledge(4, "displayed"), false);
  f.request(4, { kind: "file", path: "README.md" });
  await f.tick();
  assert.equal(f.notices.length, 1);
  assert.deepEqual(
    f.receipts.map((x) => x.outcome),
    [
      "client_unavailable",
      "client_unavailable",
      "client_unavailable",
      "displayed",
    ],
  );
});

test("released/cancelled/replaced writers cannot surface late requests", async () => {
  let resume;
  const f = fixture(
    () =>
      new Promise((r) => {
        resume = r;
      }),
  );
  f.start();
  f.request(1, { kind: "changes" });
  await f.tick();
  f.owner.cancel(2); // Stale cancellation cannot stop turn one.
  f.owner.cancel(1);
  resume(true);
  await f.tick();
  assert.deepEqual(f.notices, []);
  assert.equal(await f.owner.acknowledge(1, "displayed"), false);
  f.start({ turn: 2 });
  f.invalidate();
  f.request(2, { kind: "changes" }, { turn: 2 });
  await f.tick();
  assert.deepEqual(f.notices, []);
});

test("obvious invalid file, scope or network destinations never become suggestions", async () => {
  const f = fixture();
  f.start();
  f.request(1, { kind: "file", path: "../../outside" });
  f.request(2, { kind: "web", url: "http://example.org/" });
  f.request(3, { kind: "web", url: "https://u:p@example.org/" });
  f.request(4, { kind: "web", url: "https://example.org/" });
  f.hideWindow();
  await f.tick();
  assert.deepEqual(
    f.receipts.map((x) => x.outcome),
    ["target_unavailable", "browser_target_blocked", "browser_target_blocked"],
  );
  assert.equal(f.notices.length, 1);
  assert.equal(f.notices[0].windowVisible, false);
  assert.equal(f.owner.claim(4), true);
  assert.equal(await f.owner.acknowledge(4, "displayed"), false);
  assert.equal(
    await f.owner.acknowledge(4, "browser_navigation_started"),
    false,
  );
  const task = f.owner.takeWeb(4);
  assert.equal(task.url, "https://example.org/");
  assert.equal(task.current(), true);
  assert.equal(f.owner.takeWeb(4), null);
  f.owner.cancel(1);
  assert.equal(task.current(), false);
});

test("expired offers are not delivered and concurrent validated requests each get one lease", async () => {
  const f = fixture();
  f.start();
  f.request(2, { kind: "changes" });
  f.request(1, { kind: "file", path: "README.md" });
  f.request(3, { kind: "changes" }, { expires_at_ms: Date.now() - 1 });
  await f.tick();
  assert.deepEqual(
    f.notices.map((n) => n.id),
    [2, 1],
  );
  assert.equal(f.owner.claim(2), true);
  assert.equal(f.owner.claim(1), true);
  assert.equal(f.owner.claim(3), false);
  assert.equal(await f.owner.acknowledge(1, "opened_in_workspace"), true);
  assert.equal(await f.owner.acknowledge(2, "opened_in_workspace"), true);
  assert.deepEqual(
    f.receipts.map((r) => r.id),
    [3, 1, 2],
  );
});

test("stale display terminal facts cannot invalidate a claimed later manual web intent", async () => {
  const f = fixture();
  f.start({ task_input_id: "new-input", turn: 2 });
  f.request(
    1,
    { kind: "web", url: "https://example.com/docs" },
    {
      task_input_id: "new-input",
      turn: 2,
    },
  );
  await f.tick();
  assert(f.owner.claim(1));
  const web = f.owner.takeWeb(1);
  assert.equal(web.inputId, "new-input");
  f.emit({ type: "turn_finishing", task_input_id: "old-input", turn: 1 });
  f.emit({
    type: "turn_result",
    thread: undefined,
    session: undefined,
    turn: undefined,
  });
  f.emit({ type: "turn_started", task_input_id: "new-input", turn: 2 });
  assert(web.current());
  f.emit({ type: "turn_finishing", task_input_id: "new-input", turn: 2 });
  assert.equal(web.current(), false);
});

test("a window hidden after presenting cannot acknowledge visible activation", async () => {
  const f = fixture();
  f.start();
  f.request(1, {
    kind: "workspace",
    action: { action: "activate", tab_id: "selected-file" },
  });
  f.request(2, {
    kind: "file",
    path: "README.md",
    line: 1,
    presentation: "show",
  });
  f.request(3, { kind: "changes" });
  await f.tick();
  const visible = {
    tab_id: "selected-file",
    selected_tab_id: "selected-file",
    panel_visible: true,
    tabs: [],
  };
  for (const id of [1, 2, 3]) assert(f.owner.claim(id));
  f.hideWindow(); // Renderer saw the panel before the native transition.
  for (const [id, status] of [
    [1, "activated"],
    [2, "opened"],
    [3, "opened"],
  ])
    assert(
      await f.owner.acknowledge(id, {
        workspace: {
          ...visible,
          status,
          ...(id === 2 ? { line_status: "presented" } : {}),
        },
      }),
    );
  assert.deepEqual(
    f.receipts.map(({ outcome }) => outcome.workspace),
    [
      {
        ...visible,
        status: "not_presented",
        panel_visible: false,
        presentation_reason: "window_not_visible",
      },
      {
        ...visible,
        status: "opened",
        panel_visible: false,
        presentation_reason: "window_not_visible",
        line_status: "not_presented",
      },
      { ...visible, status: "opened", panel_visible: false },
    ],
  );
});

test("an external snapshot needs the live manual input and cannot be claimed after Stop", async () => {
  const file = {
    kind: "external_file",
    snapshot_id: "a".repeat(64),
    snapshot: {
      name: "报告 记录.log",
      preview: { kind: "text", text: "synthetic log", size: 13 },
    },
  };
  const f = fixture();
  f.start({ task_input_id: "real-current-input" });
  f.request(1, file, { task_input_id: "some-other-input" });
  await f.tick();
  assert.deepEqual(f.notices, []);
  assert.equal(f.receipts.at(-1).outcome, "client_unavailable");
  f.request(2, file, { task_input_id: "real-current-input" });
  await f.tick();
  assert.equal(f.notices.length, 1);
  assert.equal(f.notices[0].target.snapshot.name, file.snapshot.name);
  f.owner.cancel(1);
  assert.equal(f.owner.claim(2), false);
  assert.equal(f.receipts.at(-1).outcome, "client_unavailable");
});

test("workspace dispatch does not depend on registering browser control", async () => {
  const f = fixture();
  const input = { task_input_id: "real-current-input" };
  const source = f.start(input);
  const workspace = { kind: "workspace", action: { action: "query" } };
  const file = { kind: "file", path: "README.md" };
  const changes = { kind: "changes" };
  f.request(1, workspace, input);
  f.request(2, file, input);
  f.request(3, changes, input);
  f.request(4, workspace, { ...input, task_input_id: undefined });
  f.request(5, file, { ...input, session: "other-writer" });
  await f.tick();
  assert.deepEqual(
    f.notices.map((entry) => entry.target.kind),
    ["workspace", "file", "changes"],
  );
  assert(
    f.notices.every((entry) => entry.workspaceScope === source.workspaceScope),
  );
  assert.deepEqual(
    f.receipts.map((entry) => entry.id),
    [4, 5],
  );
  f.owner.cancel(1);
  assert.equal(source.active, false);
  assert.equal(f.owner.claim(1), false);
});

test("a detached or queued frame cannot create a workbench task", async () => {
  const f = fixture();
  f.emit({ type: "turn_started", task_input_id: "manual-looking-value" });
  f.request(
    1,
    { kind: "file", path: "README.md" },
    { task_input_id: "manual-looking-value" },
  );
  f.request(2, { kind: "changes" }, { task_input_id: undefined });
  await f.tick();
  assert.equal(f.notices.length, 0);
  assert.deepEqual(
    f.receipts,
    [1, 2].map((id) => ({ id, outcome: "client_unavailable" })),
  );
});

test("a send cannot replace the source view already bound to its writer", async () => {
  const f = fixture();
  assert.equal(
    f.owner.beginStart("manual-a", "another-view", "original-thread"),
    undefined,
  );
  f.emit({ type: "turn_started", task_input_id: "manual-a" });
  f.request(
    1,
    { kind: "workspace", action: { action: "query" } },
    { task_input_id: "manual-a" },
  );
  await f.tick();
  assert.equal(f.notices.length, 0);
  assert.equal(f.receipts[0].outcome, "client_unavailable");
  f.start({ task_input_id: "manual-b" });
  f.request(
    2,
    { kind: "workspace", action: { action: "query" } },
    { task_input_id: "manual-b" },
  );
  await f.tick();
  assert.equal(f.notices[0].workspaceScope, "fixture-owned-pane");
});

test("local page bytes stay in the matching main-process offer until claimed once", async () => {
  const f = fixture();
  f.start();
  const id = 7;
  const snapshotId = "a".repeat(64);
  const html = "<p>MODEL_MUST_NOT_GET_THIS_PAGE_BODY</p>";
  f.request(id, {
    kind: "local_page",
    snapshot_id: snapshotId,
    snapshot: {
      name: "本机报告.html",
      html,
      assets: [],
      omissions: { unavailable: 0, unsupported: 0, too_large: 0 },
    },
    presentation: "show",
  });
  await f.tick();
  assert.equal(f.notices.length, 1);
  assert.deepEqual(f.notices[0].target, {
    kind: "local_page",
    presentation: "show",
  });
  assert(!JSON.stringify(f.checks).includes("MODEL_MUST_NOT"));
  assert.equal(f.owner.takeLocalPage(id), null);
  assert.equal(f.owner.claim(id), true);
  assert.equal(f.owner.takeLocalPage(id).snapshot.html, html);
  assert.equal(f.owner.takeLocalPage(id), null);
  f.emit({ type: "turn_finishing" });
  await f.tick();
  assert.deepEqual(f.receipts, [{ id, outcome: "client_unavailable" }]);
  assert.equal(f.owner.takeLocalPage(id), null);
  assert(!JSON.stringify(f.receipts).includes("MODEL_MUST_NOT"));
});

test("ordinary presentation selectors and documentation settings are admitted without credential routes", async () => {
  const f = fixture();
  f.start();
  const valid = [
    "http://localhost:5163/preview?theme=dark",
    "http://127.0.0.1:5163/components?layout=grid&locale=zh-CN&page=2",
    "https://example.org/docs/settings",
    "https://example.org/reference/editor/settings?lang=en",
  ];
  const denied = [
    "http://localhost:5163/preview?token=fixture",
    "http://localhost:5163/preview?next=https%3A%2F%2Fexample.org",
    "http://localhost:5163/preview?theme=https%3A%2F%2Fexample.org",
    "http://localhost:5163/preview?theme=light&theme=dark",
    "http://localhost:5163/preview?theme=dark;token=fixture",
    "https://example.org/account/settings",
    "https://example.org/docs/settings/tokens",
    "https://example.org/settings",
    "https://192.168.1.6/docs/settings",
  ];
  [...valid, ...denied].forEach((url, i) =>
    f.request(i + 1, { kind: "web", url }),
  );
  await f.tick();
  assert.deepEqual(
    f.checks.map(({ url }) => url),
    valid,
  );
  for (const url of valid) {
    assert.equal(
      agentReadingAddress(url),
      null,
      "refresh and capture remain strict",
    );
    assert.equal(ordinaryPublicLink(url, "https://example.org"), null);
  }
  assert.equal(allowedPreviewRequest(valid[0], "public"), null);
  assert.equal(f.receipts.length, denied.length);
  assert(
    f.receipts.every(({ outcome }) => outcome === "browser_target_blocked"),
  );
});

test("opening does not narrow addresses that already pass the original strict rule", async () => {
  const f = fixture();
  f.start();
  const formerlyEligible = [
    "https://example.org/docs/permissions",
    "https://example.org/docs/relative%2520paths",
  ];
  const stillDenied = "https://example.org/docs/permissions?lang=en";
  for (const url of formerlyEligible) assert(agentReadingAddress(url));
  [...formerlyEligible, stillDenied].forEach((url, i) =>
    f.request(i + 1, { kind: "web", url }),
  );
  await f.tick();
  assert.deepEqual(
    f.checks.map(({ url }) => url),
    formerlyEligible,
  );
  assert.deepEqual(f.receipts, [{ id: 3, outcome: "browser_target_blocked" }]);
});

test("restoration intent is not an actual presentation or a query side effect", async () => {
  const f = fixture();
  f.start();
  f.hideWindow();
  const pending = {
    status: "not_presented",
    presentation_reason: "window_not_visible",
    presentation_pending: true,
    panel_visible: false,
    tab_id: "original-tab",
    selected_tab_id: null,
    tabs: [],
  };
  f.request(1, { kind: "workspace", action: { action: "query" } });
  f.request(2, {
    kind: "workspace",
    action: { action: "activate", tab_id: pending.tab_id },
  });
  await f.tick();
  assert(f.owner.claim(1));
  assert(f.owner.claim(2));
  assert.equal(await f.owner.acknowledge(1, { workspace: pending }), false);
  assert.equal(
    await f.owner.acknowledge(2, {
      workspace: { ...pending, panel_visible: true },
    }),
    false,
  );
  assert(await f.owner.acknowledge(2, { workspace: pending }));
  assert.deepEqual(f.receipts.at(-1), {
    id: 2,
    outcome: { workspace: pending },
  });
});
