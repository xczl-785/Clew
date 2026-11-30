import { strict as assert } from "node:assert";
import test from "node:test";
import { mkdtemp, rm, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { Decoder, FRAME_LIMIT, Peer } from "../src/main/transport.ts";
import { checkedWebLink } from "../src/main/web-link.ts";
import { sameProject } from "../src/main/identity.ts";
import { DesktopStore, checkedUI } from "../src/main/store.ts";
import type { PublicFrame } from "../src/shared.ts";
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
else if(c.method==='gap'){emit({kind:'event',seq:7,event:{type:'turn_started'}})}
else if(c.method==='start'){emit({kind:'event',seq:1,event:{type:'turn_started'}});emit({kind:'event',seq:0,event:{type:'preview'}});emit({kind:'approval',request:{request_id:9}});emit({kind:'response',id,result:{Ok:{accepted:true}}})}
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
      ["event", "event", "approval"],
    );
    await p.close();
    assert.equal(p.child.exitCode, 0);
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
    // CBA thread headers and the desktop file picker may spell one root differently.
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
