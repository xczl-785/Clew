import assert from "node:assert/strict";
import { test } from "node:test";
import { DesktopDisplayOwner } from "../src/main/desktop-display.ts";

test("workspace requests use original manual scope and return typed tab receipts", async () => {
  const notices = [],
    replies = [];
  const owner = new DesktopDisplayOwner({
    connection: "c",
    projectId: "p",
    valid: () => true,
    windowVisible: () => true,
    workspaceScope: "scope-a",
    verify: async () => true,
    offer: (n) => notices.push(n),
    reply: async (id, outcome) => replies.push(outcome),
  });
  let seq = 0;
  const emit = (event) =>
    owner.observe({
      kind: "event",
      seq: ++seq,
      event: {
        thread: "t",
        session: "s",
        turn: 1,
        task_input_id: "manual",
        ...event,
      },
    });
  assert(owner.beginStart("manual", "scope-a", "t"));
  emit({ type: "turn_started" });
  emit({
    type: "desktop_display_request",
    request_id: 1,
    call: 1,
    expires_at_ms: Date.now() + 3000,
    target: { kind: "workspace", action: { action: "query" } },
  });
  await new Promise(setImmediate);
  assert.equal(notices.length, 1);
  assert.equal(notices[0].workspaceScope, "scope-a");
  assert(owner.claim(1));
  assert.equal(
    await owner.acknowledge(1, {
      workspace: {
        status: "queried",
        tabs: [null],
        selected_tab_id: null,
        panel_visible: false,
      },
    }),
    false,
  );
  assert(
    await owner.acknowledge(1, {
      workspace: {
        status: "queried",
        tabs: [],
        selected_tab_id: null,
        panel_visible: false,
      },
    }),
  );
  assert.equal(replies[0].workspace.status, "queried");
  assert.equal(
    await owner.acknowledge(1, { workspace: { status: "queried", tabs: [] } }),
    false,
  );
});
