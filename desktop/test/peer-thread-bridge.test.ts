import { strict as assert } from "node:assert";
import test from "node:test";
import {
  mkdtemp,
  mkdir,
  rm,
  symlink,
  realpath,
  readFile,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  PeerThreadBridge,
  registeredPeerTarget,
} from "../src/main/peer-thread-bridge.ts";
import { withinProject } from "../src/main/identity.ts";
import { canClaimPeerThread } from "../src/renderer/peer-thread-admission.ts";

test("only canonical explicit roots admit nested execution roots", async () => {
  const dir = await realpath(
    await mkdtemp(path.join(tmpdir(), "clew-peer-route-")),
  );
  try {
    await mkdir(path.join(dir, "registered", "child"), { recursive: true });
    await mkdir(path.join(dir, "other"));
    await symlink(
      path.join(dir, "other"),
      path.join(dir, "registered", "escape"),
    );
    const roots = [{ project_id: "p", repo: path.join(dir, "registered") }];
    assert.equal(
      (await registeredPeerTarget(roots, path.join(dir, "registered", "child")))
        .project_id,
      "p",
    );
    await assert.rejects(
      registeredPeerTarget(roots, path.join(dir, "registered", "escape")),
      /authority_revoked/,
    );
    await assert.rejects(
      registeredPeerTarget([], path.join(dir, "registered")),
      /authority_revoked/,
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
test("bounded registered root matching also recognizes Windows drive and UNC aliases", () => {
  const p = String.raw;
  assert(withinProject(p`D:\Fixture\tools`, p`\\?\D:\Fixture\tools`, "win32"));
  assert(
    withinProject(p`\\?\D:\Fixture\tools`, p`D:\Fixture\tools\docs`, "win32"),
  );
  assert(
    withinProject(
      p`\\Server\Share\Root`,
      p`\\?\UNC\server\share\Root\sub`,
      "win32",
    ),
  );
  assert(
    !withinProject(p`D:\Fixture\tools`, p`D:\Fixture\tools-neighbor`, "win32"),
  );
  assert(!withinProject(p`D:\Fixture\tools`, p`D:\Fixture\Tools`, "win32"));
  assert(!withinProject(p`D:\Fixture\tools`, p`\\.\D:\Fixture\tools`, "win32"));
  assert(withinProject("/", "/foo/bar", "darwin"));
});
test("wake is transport only: one cold resume, offers, no claim or view activation", async () => {
  let opens = 0;
  const calls: unknown[] = [];
  const peer = {
    id: "target-connection",
    projectId: "p",
    registeredProjectId: "p",
    threadId: "t",
    repo: "/registered",
    ask: async (c: unknown) => {
      calls.push(c);
      return { accepted: true };
    },
  };
  const bridge = new PeerThreadBridge({
    enabled: () => true,
    target: async () => ({ project_id: "p", repo: "/registered" }),
    find: () => undefined,
    open: async () => {
      opens++;
      await new Promise((r) => setTimeout(r, 5));
      return peer;
    },
    valid: () => true,
  });
  const source = {
    ask: async (c: unknown) => {
      calls.push(c);
      return {};
    },
  };
  await Promise.all([
    bridge.wake(source, {
      dispatch_id: "d1",
      target_thread_id: "t",
      target_repo: "/registered",
    }),
    bridge.wake(source, {
      dispatch_id: "d2",
      target_thread_id: "t",
      target_repo: "/registered",
    }),
  ]);
  assert.equal(opens, 1);
  assert.equal(
    calls.filter((c: any) => c.method === "peer_thread_offer").length,
    2,
  );
  assert.equal(
    calls.filter((c: any) => c.method === "peer_thread_claim").length,
    0,
  );
  assert.equal(
    calls.filter(
      (c: any) =>
        c.method === "peer_thread_route_result" && c.status === "offered",
    ).length,
    2,
  );
});
test("foreign writer, capacity and revoked scope stay truthful without fallback create", async () => {
  for (const [error, status] of [
    ["thread_already_active", "in_use_elsewhere"],
    ["session_limit", "capacity"],
    ["authority_revoked", "authority_revoked"],
  ]) {
    const outcomes: any[] = [];
    const bridge = new PeerThreadBridge({
      enabled: () => true,
      target: async () => ({ project_id: "p", repo: "/r" }),
      find: () => undefined,
      open: async () => {
        throw Error(error);
      },
      valid: () => true,
    });
    await bridge.wake(
      {
        ask: async (c) => {
          outcomes.push(c);
          return {};
        },
      },
      { dispatch_id: "d", target_thread_id: "t", target_repo: "/r" },
    );
    assert.equal(outcomes[0].status, status);
  }
});
test("claim requires main-owned exact offer and current binding; replay authority stays Rust-owned", async () => {
  let calls = 0;
  const peer = {
    id: "sid",
    projectId: "p",
    registeredProjectId: "p",
    threadId: "t",
    repo: "/r",
    ask: async () => {
      calls++;
      return { accepted: true, status: "started" };
    },
  };
  const bridge = new PeerThreadBridge({
    enabled: () => true,
    target: async () => ({ project_id: "p", repo: "/r" }),
    find: () => peer,
    open: async () => peer,
    valid: () => true,
  });
  await assert.rejects(
    bridge.claim(peer, "forged"),
    /peer_thread_offer_required/,
  );
  bridge.offer(peer, "d");
  assert.deepEqual(await bridge.claim(peer, "d"), {
    accepted: true,
    status: "started",
  });
  await assert.rejects(bridge.claim(peer, "d"), /peer_thread_offer_required/);
  assert.equal(calls, 1);
});
test("human FIFO, uncertain inputs, edit, Stop and other automatic claims beat peer wake", () => {
  const clean = {
    idle: true,
    stopping: false,
    claiming: false,
    queued: false,
    unknownInput: false,
    editing: false,
    cancelRequested: false,
    approval: false,
  };
  assert.equal(canClaimPeerThread(clean), true);
  for (const key of [
    "stopping",
    "claiming",
    "queued",
    "unknownInput",
    "editing",
    "cancelRequested",
    "approval",
  ]) {
    assert.equal(canClaimPeerThread({ ...clean, [key]: true }), false, key);
  }
  assert.equal(canClaimPeerThread({ ...clean, idle: false }), false);
});

import { DesktopStore } from "../src/main/store.ts";
import {
  fromWire,
  initial,
  historyItem,
  mergePeerTranscript,
  type Item,
  stopAccepted,
} from "../src/renderer/session.ts";
import { liveNotice } from "../src/main/live-notice.ts";
test("legacy false is ignored; discovered projects remain unregistered", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "clew-peer-store-"));
  try {
    const store = new DesktopStore(dir);
    await writeFile(
      store.file,
      JSON.stringify({
        projects: [],
        removedProjects: [],
        ui: { drafts: {}, peerThreads: false, backgroundNotifications: true },
      }),
    );
    await store.load();
    assert.equal(Object.hasOwn(store.ui(), "peerThreads"), false);
    assert.equal(store.ui().backgroundNotifications, true);
    store.discover(path.join(dir, "only-seen-in-history"));
    assert.deepEqual(store.registeredProjects(), []);

    const registered = path.join(dir, "registered");
    await mkdir(registered);
    await store.register(registered);
    const restored = new DesktopStore(dir);
    await restored.load();
    assert.equal(restored.registeredProjects().length, 1);
    assert.equal(restored.ui().backgroundNotifications, true);
    assert.equal(
      Object.hasOwn(
        JSON.parse(await readFile(store.file, "utf8")).ui,
        "peerThreads",
      ),
      false,
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
test("reliable offer carries nonvisual owner, clears on null and disconnect; collaboration stays distinct", () => {
  let s = initial();
  const evt = (seq: number, event: any) => ({ kind: "event", seq, event });
  s = fromWire(
    s,
    evt(1, {
      type: "peer_thread_offer",
      dispatch_id: "d",
      thread: "t",
      project_id: "p",
    }),
  );
  assert.deepEqual(s.peerThreadOwner, { projectId: "p", threadId: "t" });
  assert.equal(s.peerThreadOffer, "d");
  assert.equal(s.messages.length, 0);
  s = fromWire(
    s,
    evt(2, {
      type: "peer_thread_offer",
      dispatch_id: null,
      thread: "t",
      project_id: "p",
    }),
  );
  assert.equal(s.peerThreadOffer, undefined);
  const body = {
    type: "peer_thread_message",
    id: "d",
    text: "ordinary work",
    source_thread_id: "source",
    source_title: "<script>not markup</script>",
    source_workspace: "/source",
    is_result: false,
  };
  s = fromWire(s, evt(3, body));
  s = fromWire(s, evt(4, body));
  assert.equal(s.messages.length, 1);
  assert.equal(s.messages[0].kind, "peer_thread");
  assert.equal(s.messages[0].editInput, undefined);
  assert.equal(
    historyItem({ ...s.messages[0], kind: "peer_thread" })?.kind,
    "peer_thread",
  );
  s = fromWire(
    s,
    evt(5, { type: "peer_workspace_approval", request_id: "q", repo: "/new" }),
  );
  assert.equal(s.peerWorkspaceApprovals?.length, 1);
  s = fromWire(s, { kind: "disconnected", reason: "closed" });
  assert.equal(s.peerThreadOffer, undefined);
  assert.deepEqual(s.peerWorkspaceApprovals, []);
  assert.equal(
    liveNotice({
      kind: "event",
      seq: 1,
      event: { type: "peer_thread_wake", dispatch_id: "d" },
    }),
    null,
  );
});
test("dispatch navigation survives receipt-before-tool order with exact call identity", () => {
  const event = (seq: number, value: any) => ({
    kind: "event",
    seq,
    event: value,
  });
  let s = initial();
  s = fromWire(
    s,
    event(1, {
      type: "peer_thread_dispatched",
      session: "runtime",
      turn: 1,
      step: 1,
      call_id: "2",
      target_thread_id: "target",
      target_repo: "/target",
      dispatch_id: "d",
    }),
  );
  s = fromWire(
    s,
    event(2, {
      type: "tool_invocation",
      session: "runtime",
      turn: 1,
      step: 1,
      call: 2,
      tool: "create_thread",
    }),
  );
  s = fromWire(
    s,
    event(3, {
      type: "tool_invocation",
      session: "runtime",
      turn: 1,
      step: 1,
      call: 3,
      tool: "read_file",
    }),
  );
  assert.deepEqual(s.messages[0].peerTarget, {
    threadId: "target",
    repo: "/target",
    dispatchId: "d",
  });
  assert.equal(s.messages[1].peerTarget, undefined);
});
test("registration cancellation is checked inside the store transaction", async () => {
  const dir = await realpath(
    await mkdtemp(path.join(tmpdir(), "clew-peer-registration-")),
  );
  try {
    const s = new DesktopStore(path.join(dir, "state"));
    await s.load();
    await assert.rejects(
      s.register(dir, () => {
        throw Error("approval_expired");
      }),
      /approval_expired/,
    );
    assert.deepEqual(s.registeredProjects(), []);
    const reopened = new DesktopStore(path.join(dir, "state"));
    await reopened.load();
    assert.deepEqual(reopened.registeredProjects(), []);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
test("revocation while canonical lookup awaits cannot open a writer or submit claim", async () => {
  let enabled = true,
    opened = 0,
    claimed = 0;
  const outcomes: any[] = [];
  const peer = {
    id: "sid",
    projectId: "p",
    registeredProjectId: "p",
    threadId: "t",
    repo: "/r",
    ask: async () => {
      claimed++;
      return { accepted: true, status: "started" };
    },
  };
  const bridge = new PeerThreadBridge({
    enabled: () => enabled,
    target: async () => {
      enabled = false;
      return { project_id: "p", repo: "/r" };
    },
    find: () => undefined,
    open: async () => {
      opened++;
      return peer;
    },
    valid: () => true,
  });
  await bridge.wake(
    {
      ask: async (c) => {
        outcomes.push(c);
        return {};
      },
    },
    { dispatch_id: "d", target_thread_id: "t", target_repo: "/r" },
  );
  assert.equal(opened, 0);
  assert.equal(outcomes[0].status, "authority_revoked");
  enabled = true;
  bridge.offer(peer, "d");
  await assert.rejects(bridge.claim(peer, "d"), /authority_revoked/);
  assert.equal(claimed, 0);
});

test("terminal and accepted Stop remove only the live workspace approval", () => {
  const event = (seq: number, value: unknown) => ({
    kind: "event",
    seq,
    event: value,
  });
  const running = fromWire(
    initial(),
    event(1, {
      type: "turn_started",
      thread: "source",
      session: "session",
      turn: 1,
    }),
  );
  const pending = fromWire(
    running,
    event(2, {
      type: "peer_workspace_approval",
      request_id: "d",
      repo: "/outside",
    }),
  );
  assert.equal(pending.peerWorkspaceApprovals?.length, 1);
  assert.deepEqual(
    stopAccepted(pending, 2).peerWorkspaceApprovals,
    pending.peerWorkspaceApprovals,
  );
  assert.deepEqual(stopAccepted(pending, 1).peerWorkspaceApprovals, []);
  assert.deepEqual(
    fromWire(pending, event(3, { type: "turn_result", outcome: "cancelled" }))
      .peerWorkspaceApprovals,
    [],
  );
});

test("attached peer snapshot keeps one delivered input and final, not same-text independent work", () => {
  const task: Item = {
    id: "peer:one",
    kind: "peer_thread",
    text: "same task",
    turnKey: "turn-one",
  };
  const reply: Item = {
    id: "history-final",
    kind: "assistant",
    text: "same reply",
    turnKey: "turn-one",
    forkCutoff: 8,
  };
  const liveReply: Item = {
    ...reply,
    id: "live-final",
    forkCutoff: undefined,
    text: "same reply but the live view may be longer",
    answerIdentity: { sessionId: "s", turnId: 1, stepId: 2 },
  };
  const anotherTask: Item = { ...task, id: "peer:two", turnKey: "turn-two" };
  const anotherReply: Item = {
    ...liveReply,
    id: "live-two",
    turnKey: "turn-two",
  };
  const tool: Item = {
    id: "tool-1",
    kind: "tool",
    text: "read_file",
    turnKey: "turn-one",
  };
  const process: Item = {
    id: "process-1",
    kind: "process",
    text: "Working",
    turnKey: "turn-one",
  };
  assert.deepEqual(
    mergePeerTranscript(
      [task, tool, process, reply],
      [task, tool, process, liveReply, anotherTask, anotherReply],
    ).live,
    [anotherTask, anotherReply],
  );
  // A running turn's as-yet-unpersisted answer and tool details still display.
  assert.deepEqual(mergePeerTranscript([task], [task, liveReply]).live, [
    liveReply,
  ]);
});

test("opening a running peer uses exact Call identity and live state in one chronological tool slot", () => {
  const first: Item = {
    id: "peer:exact",
    kind: "peer_thread",
    text: "yes",
    turnKey: '["s",1]',
  };
  const saved: Item = {
    id: "saved",
    kind: "tool",
    text: "read_file",
    turnKey: first.turnKey,
    toolCallKey: '["s",1,1,"8"]',
  };
  const inFlight: Item = {
    ...saved,
    id: "in-flight",
    detail: "actual read result",
  };
  const second: Item = {
    ...inFlight,
    id: "second",
    toolCallKey: '["s",1,1,"9"]',
  };
  const result = mergePeerTranscript([first, saved], [first, inFlight, second]);
  assert.equal(result.history[1].id, "saved");
  assert.equal(result.history[1].detail, "actual read result");
  assert.deepEqual(result.live, [second]);
});

test("a real invocation frame derives the exact history Call key from its own writer", () => {
  const event = (seq: number, body: Record<string, unknown>) => ({
    kind: "event",
    seq,
    event: body,
  });
  const scope = { thread: "thread", session: "writer", turn: 1 };
  let state = fromWire(initial(), event(1, { type: "turn_started", ...scope }));
  state = fromWire(
    state,
    event(2, {
      type: "peer_thread_message",
      ...scope,
      id: "delivery",
      source_thread_id: "other",
      source_workspace: "/fixture",
      text: "Task",
    }),
  );
  state = fromWire(
    state,
    event(3, {
      type: "tool_invocation",
      turn: 1,
      step: 1,
      call: 8,
      tool: "read_file",
    }),
  );
  state = fromWire(
    state,
    event(4, {
      type: "tool_output",
      turn: 1,
      step: 1,
      call: 8,
      content: "Actual tool result",
    }),
  );
  const [input, tool] = state.messages;
  assert.equal(tool.toolCallKey, '["writer",1,1,"8"]');
  const saved = { ...tool, id: "persisted-tool", detail: undefined };
  const merged = mergePeerTranscript([input, saved], state.messages);
  assert.equal(merged.history.length, 2);
  assert.equal(merged.history[1].detail, "Actual tool result");
  assert.deepEqual(merged.live, []);
});
