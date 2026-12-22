import "./composer-delivery.test";
import { strict as assert } from "node:assert";
import test from "node:test";
import {
  mkdtemp,
  rm,
  readFile,
  mkdir,
  writeFile,
  realpath,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  Decoder,
  FRAME_LIMIT,
  Peer,
  query,
  startupFailure,
} from "../src/main/transport.ts";
import {
  allowedPreviewRequest,
  previewAddress,
  publicPreviewIP,
} from "../src/main/browser-preview-url.ts";
import { workspaceHomeAddress } from "../src/renderer/workspace-home-address.ts";
import { checkedWebLink } from "../src/main/web-link.ts";
import { sameProject } from "../src/main/identity.ts";
import { DesktopStore, checkedUI } from "../src/main/store.ts";
import { ProjectSessionGate } from "../src/main/project-session-gate.ts";
import { sessionProfile, sessionArgs } from "../src/main/session-profile.ts";
import { readCatalogRevision } from "../src/main/catalog-revision.ts";
import {
  archiveFailureAfterResume,
  observeArchiveState,
} from "../src/main/thread-archive-failure.ts";
import { submitsComposer } from "../src/desktop-preferences.ts";
import {
  draftEdit,
  editDraftSkills,
  clearDraftSkills,
} from "../src/draft-skills.ts";
import type { PublicFrame } from "../src/shared.ts";
test("desktop state keeps skill choices on their matching draft and queue text", () => {
  const skill = { id: "a".repeat(64), name: "review", start: 3, end: 10 };
  const state = {
    drafts: { origin: "复查 $review" },
    draftSkills: { origin: [skill] },
    queuedDrafts: { origin: ["普通消息", "复查 $review"] },
    queuedSkills: { origin: [[], [skill]] },
  };
  const ui = checkedUI(state);
  assert.deepEqual(ui.draftSkills?.origin, [skill]);
  assert.deepEqual(ui.queuedSkills?.origin, [[], [skill]]);
  assert.throws(() => checkedUI({ ...state, drafts: { origin: "$other" } }));
});
test("desktop state roundtrips the exact queued steer claim with its original row", () => {
  const key = "project:thread";
  const claim = {
    id: "second",
    connection: "connection",
    thread: "thread",
    session: "runtime",
    turn: 2,
    uncertain: true,
  };
  const state = {
    drafts: {},
    queuedDrafts: { [key]: ["same", "same"] },
    queuedIds: { [key]: ["first", "second"] },
    queuedSteers: { [key]: claim },
  };
  assert.deepEqual(
    checkedUI(JSON.parse(JSON.stringify(state))).queuedSteers?.[key],
    claim,
  );
  assert.throws(
    () => checkedUI({ ...state, queuedIds: { [key]: ["first", "first"] } }),
    /invalid_queue_ids/,
  );
  assert.throws(
    () => checkedUI({ ...state, queuedIds: { [key]: ["first", "unrelated"] } }),
    /invalid_queue_steer/,
  );
  assert.throws(
    () => checkedUI({ ...state, queuedKinds: { [key]: ["text", "compact"] } }),
    /invalid_queue_steer/,
  );
  assert.throws(
    () =>
      checkedUI({
        ...state,
        queuedSteers: { [key]: { ...claim, thread: "other" } },
      }),
    /invalid_queue_steer/,
  );
});
test("editing equal skill names keeps the identity of the untouched occurrence", () => {
  const first = { id: "a".repeat(64), name: "review", start: 0, end: 7 };
  const second = { ...first, id: "b".repeat(64), start: 8, end: 15 };
  const original = "$review $review";
  const next = "$review";
  assert.deepEqual(
    editDraftSkills(
      [first, second],
      next,
      draftEdit(original, next, undefined, 0),
      -8,
    ),
    [{ ...first, id: second.id }],
  );
  const replaced = draftEdit(original, original, first, 7);
  assert.deepEqual(editDraftSkills([first, second], original, replaced, 0), [
    second,
  ]);
  const appended = "$reviewer $review";
  assert.deepEqual(
    editDraftSkills([first, second], appended, { start: 7, end: 7 }, 2),
    [{ ...second, start: 10, end: 17 }],
  );
});
test("repository identity supports canonical Windows drive/UNC forms, rejects foreign repo and devices", () => {
  const p = String.raw;
  assert(sameProject(p`C:\People\Agent`, p`\\?\C:\People\Agent`, "win32"));
  assert(
    sameProject(p`\\SERVER\Share\Repo`, p`\\?\UNC\server\share\Repo`, "win32"),
  );
  assert(!sameProject(p`C:\Repo`, p`C:\Repo-x`, "win32"));
  assert(!sameProject(p`C:\Repo`, p`\\.\C:\Repo`, "win32"));
  assert(!sameProject("repo", "repo", "win32"));
  assert(!sameProject(p`C:\Repo`, p`C:\repo`, "win32"));
  assert(!sameProject("/A", "/a", "darwin"));
});
test("workspace homepage recognizes complete web addresses, not ordinary filenames", () => {
  assert.equal(
    workspaceHomeAddress("  http://localhost:3000/my page  "),
    "http://localhost:3000/my%20page",
  );
  assert.equal(
    workspaceHomeAddress("https://www.baidu.com/s?q=test#item"),
    "https://www.baidu.com/s?q=test#item",
  );
  assert.equal(workspaceHomeAddress("www.Baidu.com"), "https://www.baidu.com/");
  for (const query of [
    "README.md",
    "package.json",
    "www.chunk.js",
    "src/www.baidu.com",
    "./www.baidu.com",
    "notes.ts",
    "foo.example web",
    "file:///local",
    "https://user:x@site.com",
    "localhost:5173",
    "www.baidu.com/search",
    "javascript:alert(1)",
  ])
    assert.equal(workspaceHomeAddress(query), undefined, query);
});
test("browser preview classifies local and public secure URLs without private destinations or plaintext public requests", () => {
  for (const [candidate, zone] of [
    ["http://localhost:5173/items?q=one#more", "local"],
    ["https://[::1]:4443/", "local"],
    ["http://127.1.2.3:8888/test", "local"],
    ["https://example.org/path?q=1#two", "public"],
    ["https://www.iana.org/", "public"],
  ]) {
    const result = previewAddress(candidate);
    assert("url" in result, candidate);
    assert.equal(result.url.href, candidate);
    assert.equal(result.zone, zone);
  }
  for (const candidate of [
    "https://localhost:99999/",
    "http://localhost\\name",
    "localhost:8080",
    "http://user:password@127.0.0.1",
    "http://localhost@external.invalid/",
    "file:///tmp/",
    "javascript:void(0)",
    "ws://localhost:8888/",
    "mailto:sample@example.invalid",
  ])
    assert.deepEqual(
      previewAddress(candidate),
      { problem: "address" },
      candidate,
    );
  assert.deepEqual(previewAddress("http://example.org/"), {
    problem: "insecure",
  });
  for (const destination of [
    "192.168.0.1",
    "0.0.0.0",
    "home.lan",
    "machine.local",
    "login.internal",
    "test.localhost",
    "localhost.",
    "[::ffff:127.0.0.1]",
    "[fe80::1]",
    "[fd00::1]",
    "0xA000001",
  ])
    assert.deepEqual(
      previewAddress("https://" + destination + "/"),
      { problem: "private" },
      destination,
    );
  for (const ip of [
    "127.1.2.3",
    "10.0.0.2",
    "100.64.0.5",
    "169.254.169.254",
    "192.0.2.1",
    "198.18.3.2",
    "240.0.0.5",
    "::1",
    "fc00::1",
    "::ffff:10.0.0.3",
    "2001:db8::101",
  ])
    assert.equal(publicPreviewIP(ip), false, ip);
  assert(publicPreviewIP("172.66.157.237"));
  assert(publicPreviewIP("2606:4700:10::a29f:987"));
  assert(allowedPreviewRequest("ws://localhost:5173/hmr", "local"));
  assert(allowedPreviewRequest("wss://[::1]:4443/socket", "local"));
  assert(allowedPreviewRequest("https://cdn.example.org/style.css", "public"));
  assert(allowedPreviewRequest("wss://ws.example.org/socket", "public"));
  assert(!allowedPreviewRequest("http://cdn.example.org/style.css", "public"));
  assert(!allowedPreviewRequest("ws://ws.example.org/socket", "public"));
  assert(!allowedPreviewRequest("https://example.org/", "local"));
  assert(!allowedPreviewRequest("https://127.0.0.1/", "public"));
  assert(!allowedPreviewRequest("file:///private/fixture", "public"));
});
test("external link only allows explicit web URLs without credentials, hidden controls or device schemes", () => {
  assert.equal(
    checkedWebLink("https://example.com/docs?q=space%20test#a").href,
    "https://example.com/docs?q=space%20test#a",
  );
  for (const raw of [
    "file:///etc/passwd",
    "javascript:alert(1)",
    "https://name:pass@example.com",
    "http://@example.com",
    "https://example.com/%0A",
    "https://example.com\\@other/",
    "https://exa\u202emple.com",
    "https://example.com\n/",
    "//example.com",
  ])
    assert.throws(() => checkedWebLink(raw));
});
test("raw bytes split at every boundary, no loss or replacement in Unicode", () => {
  const d = new Decoder(),
    v: unknown[] = [];
  for (const b of Buffer.from('{"a":"测🙂"}\n{"b":1}\n'))
    d.write(Buffer.from([b]), (x) => v.push(x));
  d.eof();
  assert.deepEqual(v, [{ a: "测🙂" }, { b: 1 }]);
});
test("explicit startup selection uses one visible and credential-eligible profile; default does not query", async () => {
  const options = [
    { id: "local model; one argv", credentialStatus: "not_required" },
    { id: "with-env", credentialStatus: "unverified" },
    { id: "empty-env", credentialStatus: "env_missing" },
    { id: "existing-keychain", credentialStatus: "unknown" },
    { id: "supported-vault", credentialStatus: "protected_configured" },
    { id: "chatgpt-ready", credentialStatus: "siwc_ready" },
    { id: "chatgpt-signed-out", credentialStatus: "siwc_signed_out" },
    { id: "chatgpt-identity-only", credentialStatus: "siwc_identity_only" },
    { id: "chatgpt-needs-login", credentialStatus: "siwc_needs_login" },
    {
      id: "chatgpt-refresh-uncertain",
      credentialStatus: "siwc_refresh_uncertain",
    },
    { id: "chatgpt-unavailable", credentialStatus: "siwc_unavailable" },
    { id: "chatgpt-unsupported", credentialStatus: "siwc_unsupported" },
    { id: "absent-projection" },
  ];
  let reads = 0;
  const settings = async () => {
    reads++;
    return { profiles: options };
  };
  assert.equal(await sessionProfile(undefined, settings), undefined);
  for (const raw of [
    null,
    "",
    " ",
    {},
    true,
    "--resume",
    "profile\n",
    "a".repeat(513),
  ])
    await assert.rejects(
      sessionProfile(raw, settings),
      /invalid_model_profile/,
    );
  assert.equal(reads, 0);
  assert.equal(await sessionProfile(options[0].id, settings), options[0].id);
  assert.equal(await sessionProfile("with-env", settings), "with-env");
  assert.equal(
    await sessionProfile("supported-vault", settings),
    "supported-vault",
  );
  assert.equal(
    await sessionProfile("chatgpt-ready", settings),
    "chatgpt-ready",
  );
  await assert.rejects(
    sessionProfile("not-visible", settings),
    /model_profile_unavailable/,
  );
  await assert.rejects(
    sessionProfile("with-env", async () => ({
      profiles: [options[1], options[1]],
    })),
    /model_profile_unavailable/,
  );
  await assert.rejects(
    sessionProfile("with-env", async () => null),
    /model_profile_unavailable/,
  );
  for (const id of [
    "empty-env",
    "existing-keychain",
    "chatgpt-signed-out",
    "chatgpt-identity-only",
    "chatgpt-needs-login",
    "chatgpt-refresh-uncertain",
    "chatgpt-unavailable",
    "chatgpt-unsupported",
    "absent-projection",
  ])
    await assert.rejects(
      sessionProfile(id, settings),
      /model_credentials_unavailable/,
    );
  await assert.rejects(
    sessionProfile("with-env", async () => {
      throw Error("settings_unavailable");
    }),
    /settings_unavailable/,
  );
});

test("startup args preserve the normal default and the exact managed resume prefix", () => {
  const repo = process.cwd(),
    id = "saved-thread",
    profile = "one profile; $HOME";
  assert.deepEqual(sessionArgs(repo), [
    "app-server",
    "--stdio",
    "--repo",
    repo,
  ]);
  assert.deepEqual(sessionArgs(repo, id), [
    "app-server",
    "--stdio",
    "--resume",
    id,
  ]);
  assert.deepEqual(sessionArgs(repo, undefined, profile), [
    "app-server",
    "--stdio",
    "--repo",
    repo,
    "--profile",
    profile,
  ]);
  const resume = sessionArgs(repo, id, profile);
  assert.deepEqual(sessionArgs(repo, undefined, profile, "auto"), [
    "app-server",
    "--stdio",
    "--repo",
    repo,
    "--profile",
    profile,
    "--permission-mode",
    "auto",
  ]);
  assert.deepEqual(sessionArgs(repo, id, profile, "auto"), resume);
  assert.deepEqual(resume, [
    "app-server",
    "--stdio",
    "--resume",
    id,
    "--profile",
    profile,
  ]);
});

test("catalog revision is a read-only opaque hint for an optionally registered project", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "cba-revision-host-"));
  try {
    const store = new DesktopStore(path.join(dir, "desktop"));
    const project = await store.register(dir);
    await store.saveUI({ drafts: { [project.id]: "untouched" } });
    const before = await readFile(store.file);
    const catalog = "0".repeat(64),
      revision = "a".repeat(64);
    let calls = 0;
    const call = (key?: unknown) =>
      readCatalogRevision(
        key,
        (id) => store.get(id),
        async (request) => {
          calls++;
          assert.deepEqual(
            request,
            key === undefined
              ? { op: "catalogRevision" }
              : { op: "catalogRevision", repo: project.path },
          );
          return {
            catalog,
            project: key === undefined ? null : revision,
            repo: project.path,
            extra: { thread: "do not project this" },
          };
        },
      );
    assert.deepEqual(await call(), { catalog, project: null });
    assert.deepEqual(await call(project.id), { catalog, project: revision });
    for (const key of ["", " ", null, {}, false, project.path, "0".repeat(33)])
      await assert.rejects(call(key), /invalid_project_id/);
    await assert.rejects(call("f".repeat(32)), /unknown_project/);
    assert.equal(
      calls,
      2,
      "invalid/unregistered selectors never spawn the data query",
    );

    const failure = new Error("revision_limit");
    await assert.rejects(
      readCatalogRevision(
        project.id,
        (id) => store.get(id),
        async () => {
          throw failure;
        },
      ),
      (error: unknown) => error === failure,
    );
    assert.deepEqual(
      await readCatalogRevision(
        project.id,
        (id) => store.get(id),
        async () => ({ catalog, project: null }),
      ),
      { catalog, project: null },
    );
    assert.deepEqual(store.projects(), [project]);
    assert.equal(store.ui().drafts[project.id], "untouched");
    assert.deepEqual(await readFile(store.file), before);
    await store.remove(project.id);
    await assert.rejects(call(project.id), /unknown_project/);
    assert.equal(calls, 2);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("missing, path-like and out-of-scope revision replies are rejected", async () => {
  const catalog = "0".repeat(64),
    revision = "a".repeat(64),
    good = { catalog, project: revision };
  const lookup = () => ({ path: process.cwd() });
  for (const raw of [
    null,
    [],
    {},
    { catalog },
    { catalog: "/Users/project", project: null },
    { catalog: catalog.toUpperCase().replace("0", "A"), project: null },
    { catalog: "1".repeat(65), project: null },
    { catalog, project: "/Volumes/private-project" },
    { catalog, project: true },
    { catalog, project: revision + "\n" },
  ]) {
    await assert.rejects(
      readCatalogRevision("f".repeat(32), lookup, async () => raw),
      /invalid_catalog_revision/,
    );
  }
  await assert.rejects(
    readCatalogRevision(undefined, lookup, async () => good),
    /invalid_catalog_revision/,
  );
});

test("lightweight archive projection does not mistake unknown state for active", async () => {
  assert.equal(
    await observeArchiveState(async () => ({ exists: true })),
    "active",
  );
  assert.equal(
    await observeArchiveState(async () => {
      throw Error("thread_archived");
    }),
    "archived",
  );
  assert.equal(
    await observeArchiveState(async () => {
      throw Error("invalid_archive_state");
    }),
    "unavailable",
  );
  await assert.rejects(
    observeArchiveState(async () => ({ exists: false })),
    /missing_thread/,
  );
  await assert.rejects(
    observeArchiveState(async () => {
      throw Error("opaque_failure");
    }),
    /opaque_failure/,
  );
});
test("ambiguous resume failure may be classified as a late archive, and nothing else", async () => {
  const original = Error("sidecar_input_closed");
  for (const code of ["thread_archived", "invalid_archive_state"]) {
    const catalog = Error(code);
    assert.equal(
      await archiveFailureAfterResume(original, async () => {
        throw catalog;
      }),
      catalog,
    );
  }
  for (const code of [
    "thread_active",
    "missing_thread",
    "opaque transport error",
  ]) {
    assert.equal(
      await archiveFailureAfterResume(original, async () => {
        throw Error(code);
      }),
      original,
    );
  }
  assert.equal(
    await archiveFailureAfterResume(original, async () => ({ exists: false })),
    original,
  );
  assert.equal(await archiveFailureAfterResume(original), original);
  const mismatch = Error("session_binding_mismatch");
  let checked = false;
  assert.equal(
    await archiveFailureAfterResume(mismatch, async () => {
      checked = true;
    }),
    mismatch,
  );
  assert.equal(checked, false);
});
test("incomplete, malformed UTF8, excessive line rejected", () => {
  const d = new Decoder();
  d.write(Buffer.from("{}"), () => {});
  assert.throws(() => d.eof(), /truncated/);
  assert.throws(
    () => new Decoder().write(Buffer.alloc(FRAME_LIMIT + 1), () => {}),
    /too_large/,
  );
  assert.throws(() =>
    new Decoder().write(Buffer.from([34, 255, 34, 10]), () => {}),
  );
});
const script = `const rl=require('node:readline').createInterface({input:process.stdin});const emit=x=>console.log(JSON.stringify(x));
rl.on('line',x=>{const {id,command:c}=JSON.parse(x);if(c.method==='hello_identity'){emit({kind:'response',id,result:{Ok:{version:1,restored:null,repo:process.cwd(),thread:null}}})}else if(c.method==='close'){emit({kind:'response',id,result:{Ok:{closed:true}}});process.stdout.write('',()=>process.exit(0))}
else if(c.method==='ping'){const i=c.i;setTimeout(()=>emit({kind:'response',id,result:{Ok:{i}}}),3-i)}
else if(c.method==='gap'){emit({kind:'event',seq:7,event:{type:'turn_started',thread:'thread-fixture',session:'session-fixture',turn:1}})}
else if(c.method==='start'){emit({kind:'event',seq:1,event:{type:'turn_started',thread:'thread-fixture',session:'session-fixture',turn:1}});emit({kind:'event',seq:0,event:{type:'preview',turn:1,text:'work'}});emit({kind:'approval',request:{request_id:0,thread_id:'thread-fixture',session_id:'session-fixture',turn:1,step:1,call:1,tool:'apply_patch',arguments:{}}});emit({kind:'approval_invalidated',request_id:0});emit({kind:'event',seq:2,event:{type:'turn_result',outcome:'completed'}});emit({kind:'response',id,result:{Ok:{accepted:true}}})}
else if(c.method==='fixture_frames'){c.frames.forEach(emit);emit({kind:'response',id,result:{Ok:true}})}
else emit({kind:'response',id,result:{Err:'invalid_idle_command'}})});`;
test("correlated concurrent replies; interleaved preview, Ask and required facts; real child exits", async () => {
  const frames: PublicFrame[] = [];
  const p = new Peer(process.execPath, ["-e", script], process.cwd(), (v) =>
    frames.push(v),
  );
  try {
    assert.deepEqual(await p.hello(), {
      repo: process.cwd(),
      thread: null,
      restored: null,
    });
    const r = await Promise.all(
      [1, 2, 3].map((i) => p.ask({ method: "ping", i })),
    );
    assert.deepEqual(r, [{ i: 1 }, { i: 2 }, { i: 3 }]);
    await assert.rejects(p.ask({ method: "unknown" }), /invalid_idle_command/);
    await p.ask({ method: "start" });
    assert.deepEqual(
      frames.map((v) => v.kind),
      ["event", "event", "approval", "approval_invalidated", "event"],
    );
    assert.deepEqual(frames[3], {
      kind: "approval_invalidated",
      request_id: 0,
    });
    await p.close();
    assert.equal(p.child.exitCode, 0);
  } finally {
    await p.dispose();
  }
});
function live(seq: number, event: Record<string, unknown>) {
  return { kind: "event", seq, event };
}
const scope = { thread: "thread-fixture", session: "session-fixture", turn: 1 };

test("critical notices cannot fabricate a result, receipt, approval, or desktop route", async () => {
  const malformed = [
    live(1, { type: "turn_started", thread: scope.thread }),
    live(1, { type: "turn_result" }),
    live(1, { type: "turn_result", outcome: "future_outcome" }),
    live(1, { type: "turn_result", outcome: "completed", turn: 1 }),
    live(1, { type: "turn_result", outcome: "completed", task_input_id: {} }),
    live(0, { type: "turn_result", outcome: "completed" }),
    live(1, {
      type: "turn_result",
      outcome: "completed",
      task_kind: "compact",
    }),
    live(1, { type: "turn_finishing", turn: 1, task_input_id: "request" }),
    live(1, { type: "input_recorded", ...scope, content: "missing input ID" }),
    live(0, {
      type: "input_recorded",
      ...scope,
      content: "unreliable",
      input_id: "id",
    }),
    live(1, { type: "assistant_committed", ...scope, step: 1, content: {} }),
    { kind: "approval", request: { request_id: 0 } },
    { kind: "approval_failed", request_id: 0 },
    live(1, {
      type: "desktop_display_request",
      ...scope,
      call: 1,
      target: { kind: "changes" },
    }),
    live(1, {
      type: "desktop_browser_request",
      turn: 1,
      call: 1,
      request_id: 1,
      expires_at_ms: 20,
      action: { action: "list" },
    }),
  ];
  for (const frame of malformed) {
    const received: PublicFrame[] = [];
    const p = new Peer(process.execPath, ["-e", script], process.cwd(), (v) =>
      received.push(v),
    );
    try {
      await p.hello();
      await assert.rejects(
        p.ask({ method: "fixture_frames", frames: [frame] }),
        /invalid_sidecar_frame/,
        JSON.stringify(frame),
      );
      await p.done;
      assert.deepEqual(received, [
        { kind: "disconnected", reason: "invalid_sidecar_frame" },
      ]);
    } finally {
      await p.dispose();
    }
  }
});

test("scope-less terminal variants, zero-sequence previews and future event data remain v1 compatible", async () => {
  const frames = [
    live(1, { type: "future_fact", detail: ["unchanged"] }),
    live(0, { type: "future_preview", added: 1 }),
    live(0, { type: "preview", turn: 1, text: "temporary" }),
    live(2, {
      type: "turn_result",
      outcome: "failed",
      task_input_id: "failed-before-start",
      failure_kind: "model_auth",
    }),
    live(3, {
      type: "turn_result",
      outcome: "completed",
      task_kind: "compact",
      compacted: false,
    }),
    live(4, { type: "turn_result", outcome: "cancelled" }),
    live(5, {
      type: "turn_result",
      outcome: "completed",
      ...scope,
      extension: "preserved",
    }),
    {
      kind: "approval_failed",
      request_id: 0,
      reason: "approval_transport_overloaded",
    },
  ];
  const received: PublicFrame[] = [];
  const p = new Peer(process.execPath, ["-e", script], process.cwd(), (v) =>
    received.push(v),
  );
  try {
    await p.hello();
    assert.equal(await p.ask({ method: "fixture_frames", frames }), true);
    assert.deepEqual(received, frames);
    await p.close();
  } finally {
    await p.dispose();
  }
});

test("an exact pre-stdout resume status is the only lock classification", () => {
  assert.equal(startupFailure(45, false, true), "thread_already_active");
  assert.equal(startupFailure(1, false, true), "sidecar_disconnected");
  assert.equal(startupFailure(45, true, true), "sidecar_disconnected");
  assert.equal(startupFailure(45, false, false), "sidecar_disconnected");
  assert.equal(startupFailure(null, false, true), "sidecar_disconnected");
});
test("child stderr prose is not a Desktop startup classification", async () => {
  const p = new Peer(
    process.execPath,
    [
      "-e",
      "process.stderr.write('configuration named api-key failed\\n');process.exitCode=1",
    ],
    process.cwd(),
    () => {},
  );
  try {
    await assert.rejects(p.hello(), /^Error: sidecar_disconnected$/);
    await p.done;
    assert.equal(p.child.exitCode, 1);
  } finally {
    await p.dispose();
  }
});
test("missing reliable sequence terminates rather than fabricating recovery", async () => {
  const frames: PublicFrame[] = [];
  const p = new Peer(process.execPath, ["-e", script], process.cwd(), (f) =>
    frames.push(f),
  );
  try {
    await p.hello();
    await assert.rejects(p.ask({ method: "gap" }), /invalid_sidecar_frame/);
    await p.done;
    assert.equal(frames.at(-1)?.kind, "disconnected");
  } finally {
    await p.dispose();
  }
});
test("GUI metadata is bounded, local, and restored as inert draft data", () => {
  const state = checkedUI({
    drafts: {},
    favoriteThreads: ["p:t", "p:t"],
    archivedThreads: ["p:old"],
    threadLabels: { "p:t": "Name" },
    projectLabels: { p: "Repo" },
    queuedDrafts: { "p:t": ["first", "second"] },
  });
  assert.deepEqual(state.favoriteThreads, ["p:t"]);
  assert.deepEqual(state.queuedDrafts?.["p:t"], ["first", "second"]);
  assert.equal(state.threadLabels?.["p:t"], "Name");
  assert.throws(
    () =>
      checkedUI({ drafts: {}, queuedDrafts: { t: Array(33).fill("prompt") } }),
    /invalid_queue/,
  );
  assert.throws(
    () => checkedUI({ drafts: {}, archivedThreads: ["constructor"] }),
    /invalid_thread_list/,
  );
  assert.throws(
    () =>
      checkedUI({
        drafts: {},
        threadLabels: JSON.parse('{"__proto__":"err"}'),
      }),
    /invalid_label/,
  );
});
test("last view is a bounded, optional UI navigation pointer and invalid data cannot hide other state", () => {
  const projectId = "c".repeat(32);
  const drafts = { original: "retain this user data" };
  const raw = checkedUI({ drafts, theme: "dark" });
  assert.equal(raw.lastView, undefined);
  assert.deepEqual(
    checkedUI({
      drafts,
      lastView: {
        projectId,
        threadId: "thread_1",
        sid: "untrusted",
        permission: "full_access",
      },
    }).lastView,
    { projectId, threadId: "thread_1" },
  );
  assert.deepEqual(
    checkedUI({
      drafts,
      lastView: {
        projectId,
        draftKey: "new:" + projectId + ":a64371f9-52c7-4934-ab86-d88ff20ddc26",
      },
    }).lastView,
    {
      projectId,
      draftKey: "new:" + projectId + ":a64371f9-52c7-4934-ab86-d88ff20ddc26",
    },
  );
  for (const lastView of [
    { projectId: "/some/root", threadId: "thread_1" },
    { projectId, threadId: "../other" },
    { projectId, threadId: "a".repeat(241) },
    { projectId, threadId: "thread_1", draftKey: "new:" + projectId },
  ]) {
    const ui = checkedUI({ drafts, lastView, theme: "dark" });
    assert.equal(ui.lastView, undefined);
    assert.equal(ui.drafts.original, drafts.original);
    assert.equal(ui.theme, "dark");
  }
  assert.deepEqual(
    checkedUI({
      drafts,
      lastView: { projectId, draftKey: "new:" + "a".repeat(32) },
    }).lastView,
    { projectId },
  );
});

test("UI drafts and selected roots persist independently of agent data, rejected writes preserve previous file", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "cba-store-test-"));
  try {
    const store = new DesktopStore(dir);
    await store.load();
    const project = await store.register(dir);
    await Promise.all([
      store.saveUI({ drafts: { a: "first" } }),
      store.saveUI({ drafts: { b: "final" }, theme: "dark" }),
    ]);
    const before = await readFile(store.file);
    assert.throws(() =>
      checkedUI({ drafts: JSON.parse('{"__proto__":"oops"}') }),
    );
    assert.throws(() => checkedUI({ drafts: {}, sidebarWidth: -1 }));
    assert.deepEqual(await readFile(store.file), before);
    const next = new DesktopStore(dir);
    await next.load();
    // Clew thread headers and the desktop file picker may spell one root differently.
    next.discover(
      process.platform === "win32"
        ? path.toNamespacedPath(project.path)
        : project.path,
    );
    assert.deepEqual(next.projects(), [project]);
    assert.equal(next.ui().drafts.b, "final");
    assert.equal(next.ui().theme, "dark");
    assert.throws(() => next.get("unknown"), /unknown_project/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("removing a registered project survives end-of-turn UI saves and stale discovery", async () => {
  const tmp = await mkdtemp(path.join(tmpdir(), "cba-remove-project-"));
  try {
    const dir = path.join(tmp, "desk"),
      repo = path.join(tmp, "repo"),
      another = path.join(tmp, "another");
    await mkdir(repo);
    await mkdir(another);
    const marker = path.join(repo, "original.txt");
    await writeFile(marker, "user working tree");
    const store = new DesktopStore(dir);
    const removed = await store.register(repo);
    const kept = await store.register(another);
    const key = removed.id + ":thread-stays";
    const ui = {
      drafts: { [key]: "unsent" },
      favoriteThreads: [key],
      queuedDrafts: { [key]: ["next"] },
    };
    await store.saveUI(ui);
    const response = store.remove(removed.id);
    // A later renderer snapshot cannot write top-level registration metadata.
    const flush = store.saveUI({
      ...ui,
      removedProjects: [],
      projects: [removed],
    } as unknown as typeof ui);
    assert.deepEqual(await response, [kept]);
    await flush;
    store.discover(removed.path);
    assert.throws(() => store.get(removed.id), /unknown_project/);
    assert.deepEqual(store.projects(), [kept]);

    const raw = JSON.parse(await readFile(store.file, "utf8"));
    assert.deepEqual(raw.removedProjects, [removed.id]);
    assert.deepEqual(
      raw.projects.map((p: { id: string }) => p.id),
      [kept.id],
    );
    assert.equal(raw.ui.removedProjects, undefined);
    assert.equal(raw.ui.drafts[key], "unsent");
    assert.deepEqual(raw.ui.favoriteThreads, [key]);
    assert.deepEqual(raw.ui.queuedDrafts[key], ["next"]);
    assert.equal(await readFile(marker, "utf8"), "user working tree");

    const cold = new DesktopStore(dir);
    await cold.load();
    cold.discover(removed.path);
    assert.deepEqual(cold.projects(), [kept]);
    const reopened = await cold.register(repo);
    assert.equal(reopened.id, removed.id);
    assert.equal(cold.ui().drafts[key], "unsent");
    assert.deepEqual(
      JSON.parse(await readFile(cold.file, "utf8")).removedProjects,
      [],
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("catalog-only projects may be durably removed; failed persistence leaves registration unchanged", async () => {
  const tmp = await mkdtemp(path.join(tmpdir(), "cba-remove-observed-"));
  try {
    const dir = path.join(tmp, "desk");
    const repo = await realpath(tmp);
    const first = new DesktopStore(dir);
    first.discover(repo);
    const [seen] = first.projects();
    assert.ok(seen);
    // Occupy the app data directory path to simulate a storage failure.
    await writeFile(dir, "not a directory");
    await assert.rejects(first.remove(seen.id));
    assert.deepEqual(first.projects(), [seen]);
    await rm(dir);
    assert.deepEqual(await first.remove(seen.id), []);
    const cold = new DesktopStore(dir);
    await cold.load();
    cold.discover(repo);
    assert.deepEqual(cold.projects(), []);
    assert.equal((await cold.register(repo)).id, seen.id);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("project removal and a pending session start are mutually exclusive; projects stay independent", () => {
  const scope = new ProjectSessionGate();
  const preflight = scope.beginSession("a"),
    anotherOpen = scope.beginSession("a");
  assert.throws(() => scope.beginRemoval("a"), /project_has_open_sessions/);
  // An unrelated project can be removed while a catalog probe is pending.
  const otherRemoval = scope.beginRemoval("b");
  assert.throws(() => scope.beginSession("b"), /project_removal_in_progress/);
  assert.throws(() => scope.beginRemoval("b"), /project_removal_in_progress/);
  preflight();
  preflight(); // failure/close paths may both try; do not release another peer
  assert.throws(() => scope.beginRemoval("a"), /project_has_open_sessions/);
  anotherOpen();
  scope.beginRemoval("a")();
  otherRemoval();
  scope.beginSession("b")();
});

test("a real local peer reserves its project until child exit, not until the disconnect request", async () => {
  const scope = new ProjectSessionGate();
  const release = scope.beginSession("a");
  const peer = new Peer(
    process.execPath,
    ["-e", script],
    process.cwd(),
    () => {},
  );
  void peer.done.then(release);
  try {
    await peer.hello();
    const closing = peer.close();
    assert.throws(() => scope.beginRemoval("a"), /project_has_open_sessions/);
    await closing;
    scope.beginRemoval("a")();
  } finally {
    await peer.dispose();
  }
});

test(
  "sensitive model data is carried only by a fixed local stdin pipe",
  { skip: process.platform === "win32" },
  async () => {
    // The fixture is executable, but exercises no actual OS credential or network.
    const dir = await mkdtemp(path.join(tmpdir(), "cba-model-broker-pipe-"));
    try {
      const file = path.join(dir, "synthetic-sidecar");
      await writeFile(
        file,
        [
          "#!/usr/bin/env node",
          'const raw = require("node:fs").readFileSync(0, "utf8");',
          "const request = JSON.parse(raw);",
          "const key = request.draft.auth.secret;",
          'process.stderr.write("ignored synthetic diagnostic:" + key);',
          'console.log(JSON.stringify({fixed: process.argv.slice(2).join() === "desktop-data", inPipe: key === "SYNTHETIC-PRIVATE-KEY", inEnv: JSON.stringify(process.env).includes(key)}));',
          "",
        ].join("\n"),
        { mode: 0o700 },
      );
      const reply = await query(
        file,
        {
          op: "saveModelSetup",
          draft: {
            auth: { kind: "protected", secret: "SYNTHETIC-PRIVATE-KEY" },
          },
        },
        { immediate: true },
      );
      assert.deepEqual(reply, { fixed: true, inPipe: true, inEnv: false });
      assert.ok(!JSON.stringify(reply).includes("SYNTHETIC-PRIVATE-KEY"));
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  },
);

test(
  "desktop-data forwards only bounded plugin limit facts from a failing sidecar",
  { skip: process.platform === "win32" },
  async () => {
    const dir = await mkdtemp(path.join(tmpdir(), "clew-plugin-limit-"));
    try {
      const file = path.join(dir, "synthetic-sidecar");
      await writeFile(
        file,
        [
          "#!/usr/bin/env node",
          'const request = JSON.parse(require("node:fs").readFileSync(0, "utf8"));',
          'console.log(JSON.stringify({error:{code:"plugin_package_too_large",message:"private raw diagnostic",limitExceeded:{kind:request.kind,actual:"16777217",limit:"16777216"}}}));',
          "process.exitCode = 1;",
          "",
        ].join("\n"),
        { mode: 0o700 },
      );
      await assert.rejects(query(file, { kind: "file_bytes" }), {
        message: "plugin_package_too_large:file_bytes:16777217:16777216",
      });
      await assert.rejects(query(file, { kind: "private raw diagnostic" }), {
        message: "plugin_package_too_large",
      });
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  },
);

test("desktop keyboard preferences preserve composition, newline, and native modifiers", () => {
  const key = (patch: Partial<KeyboardEvent> = {}) => ({
    key: "Enter",
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ctrlKey: false,
    isComposing: false,
    keyCode: 13,
    repeat: false,
    ...patch,
  });
  for (const mac of [false, true]) {
    const primary = mac ? { metaKey: true } : { ctrlKey: true };
    const foreign = mac ? { ctrlKey: true } : { metaKey: true };
    assert(submitsComposer(key(), "enter", mac, "first\nsecond"));
    assert(submitsComposer(key(), "multiline_modifier", mac, "single"));
    assert(!submitsComposer(key(), "multiline_modifier", mac, "first\nsecond"));
    assert(!submitsComposer(key(), "modifier", mac, "single"));
    for (const mode of ["enter", "multiline_modifier", "modifier"] as const) {
      assert(submitsComposer(key(primary), mode, mac, "first\nsecond"));
      assert(!submitsComposer(key(foreign), mode, mac, "single"));
      assert(
        !submitsComposer(
          key({ ...primary, shiftKey: true }),
          mode,
          mac,
          "single",
        ),
      );
      assert(
        !submitsComposer(
          key({ ...primary, altKey: true }),
          mode,
          mac,
          "single",
        ),
      );
      assert(
        !submitsComposer(
          key({ ...primary, isComposing: true }),
          mode,
          mac,
          "中文",
        ),
      );
      assert(
        !submitsComposer(key({ ...primary, keyCode: 229 }), mode, mac, "中文"),
      );
      assert(
        !submitsComposer(
          key({ ...primary, repeat: true }),
          mode,
          mac,
          "single",
        ),
      );
    }
  }
});

test("desktop preferences accept only local typed fields and bounded integer font sizes", () => {
  const draftState = {
    drafts: {},
    queuedDrafts: { a: ["queued before preference change"] },
  };
  const local = {
    ...draftState,
    sendKey: "multiline_modifier",
    followUp: "queue",
    uiFontSize: 22,
    codeFontSize: 10,
    showContext: false,
  };
  const accepted = checkedUI({
    ...local,
    permission: "full_access",
    config: "external",
  });
  assert.deepEqual(JSON.parse(JSON.stringify(accepted)), local);
  const legacy = checkedUI(draftState);
  assert.equal(legacy.sendKey, undefined);
  assert.equal(legacy.followUp, undefined);
  assert.equal(legacy.showContext, undefined);
  assert.throws(
    () => checkedUI({ ...local, sendKey: "untrusted" }),
    /invalid_send_key/,
  );
  assert.throws(
    () => checkedUI({ ...local, followUp: "run" }),
    /invalid_follow_up/,
  );
  assert.throws(
    () => checkedUI({ ...local, uiFontSize: 23 }),
    /invalid_font_size/,
  );
  assert.throws(
    () => checkedUI({ ...local, codeFontSize: 12.5 }),
    /invalid_font_size/,
  );
  assert.throws(
    () => checkedUI({ ...local, codeFontSize: "12" }),
    /invalid_font_size/,
  );
  assert.throws(
    () => checkedUI({ ...local, showContext: "false" }),
    /invalid_context_preference/,
  );
});

test("clear skill references removes only explicitly selected matching tokens, preserving plain text and queues", () => {
  const text = "$review and $review then $plain";
  const refs = [
    { id: "a".repeat(64), name: "review", start: 0, end: 7 },
    { id: "b".repeat(64), name: "review", start: 12, end: 19 },
  ];
  assert.equal(clearDraftSkills(text, refs), " and  then $plain");
  assert.equal(clearDraftSkills("$changed", refs.slice(0, 1)), "$changed");
  assert.deepEqual(
    refs.map((s) => s.start),
    [0, 12],
  );
});
