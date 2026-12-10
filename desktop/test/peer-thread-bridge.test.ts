import { strict as assert } from "node:assert";
import test from "node:test";
import { mkdtemp, mkdir, rm, symlink, realpath } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  PeerThreadBridge,
  registeredPeerTarget,
  peerThreadStageAEnabled,
} from "../src/main/peer-thread-bridge.ts";
import { canClaimPeerThread } from "../src/renderer/peer-thread-admission.ts";

test("stage A is unavailable in normal and packaged Desktop", () => {
  assert.equal(peerThreadStageAEnabled(false, {}), false);
  assert.equal(
    peerThreadStageAEnabled(true, { CLEW_PEER_THREAD_STAGE_A: "1" }),
    false,
  );
  assert.equal(
    peerThreadStageAEnabled(false, { CLEW_PEER_THREAD_STAGE_A: "1" }),
    true,
  );
});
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
  stopAccepted,
  clearPeerWorkspaceApprovalCards,
  put,
  live,
  forget,
} from "../src/renderer/session.ts";
import { liveNotice } from "../src/main/live-notice.ts";
test("discovery never grants peer authority and stale renderer saves cannot toggle it", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "clew-peer-store-"));
  try {
    const s = new DesktopStore(dir);
    await s.load();
    s.discover("/only-seen-in-history");
    assert.deepEqual(s.registeredProjects(), []);
    assert.equal(s.ui().peerThreads, undefined);
    await s.saveUI({ drafts: {}, peerThreads: true });
    assert.equal(s.ui().peerThreads, undefined);
    await s.setPeerThreads(true);
    await s.saveUI({ drafts: {}, peerThreads: false });
    assert.equal(s.ui().peerThreads, true);
    const restored = new DesktopStore(dir);
    await restored.load();
    assert.equal(restored.ui().peerThreads, true);
    await restored.setPeerThreads(false);
    assert.equal(restored.ui().peerThreads, false);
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

test("confirmed disable clears peer workspace projections, not ordinary approval state", async () => {
  const saved = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = (callback) => {
    queueMicrotask(() => callback(0));
    return 1;
  };
  try {
    const approval = {
      request_id: 1,
      tool: "run_command",
      reason: "normal Ask",
    };
    put("disable-isolated-a", {
      ...initial(),
      asks: [approval],
      peerWorkspaceApprovals: [{ requestId: "d", repo: "/outside" }],
    });
    put("disable-isolated-b", {
      ...initial(),
      peerWorkspaceApprovals: [{ requestId: "e", repo: "/elsewhere" }],
    });
    clearPeerWorkspaceApprovalCards();
    assert.deepEqual(live("disable-isolated-a").peerWorkspaceApprovals, []);
    assert.deepEqual(live("disable-isolated-b").peerWorkspaceApprovals, []);
    assert.deepEqual(live("disable-isolated-a").asks, [approval]);
  } finally {
    forget("disable-isolated-a");
    forget("disable-isolated-b");
    await Promise.resolve();
    globalThis.requestAnimationFrame = saved;
  }
});
