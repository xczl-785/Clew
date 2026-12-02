import test from "node:test";
import assert from "node:assert/strict";
import { createChatgptLoginHandlers } from "../src/main/chatgpt-login.ts";
const version = "a".repeat(64);
const snapshot = {
  version,
  status: "configured",
  profiles: [],
  services: [{ id: "account", backend: "siwc", authKind: "account" }],
  providers: [],
};
const deferred = () => {
  let resolve, reject;
  const promise = new Promise((r, j) => {
    resolve = r;
    reject = j;
  });
  return { promise, resolve, reject };
};
function fixture(options = {}) {
  const result = deferred(),
    closed = deferred(),
    stats = { starts: [], cancels: 0, confirms: 0 };
  const handlers = createChatgptLoginHandlers({
    platform: "win32",
    repo: () => "/fixture",
    valid: () => true,
    query: async () => snapshot,
    confirm: async () => {
      stats.confirms++;
      return true;
    },
    start: (request) => {
      stats.starts.push(request);
      return {
        result: result.promise,
        closed: closed.promise,
        cancel: () => {
          stats.cancels++;
          closed.resolve();
        },
      };
    },
    ...options,
  });
  return { handlers, result, closed, stats };
}
const tick = () => new Promise((r) => setImmediate(r));
test("only explicit supported owner-confirmed login starts; no external URL or credentials are UI arguments", async () => {
  const f = fixture();
  const pending = f.handlers.routes.chatgptLogin(
    undefined,
    version,
    undefined,
    "attempt",
  );
  await tick();
  assert.equal(f.stats.confirms, 1);
  assert.deepEqual(f.stats.starts, [{ repo: "/fixture", version }]);
  f.result.resolve({
    ...snapshot,
    authorizationUrl: "private",
    token: "private",
    accountNotice: "Finished",
  });
  f.closed.resolve();
  const reply = await pending;
  assert.equal(reply.accountNotice, "Finished");
  assert.equal(JSON.stringify(reply).includes("private"), false);
  const unsupported = fixture({ platform: "darwin" });
  await assert.rejects(
    unsupported.handlers.routes.chatgptLogin(
      undefined,
      version,
      undefined,
      "a",
    ),
    /platform_unsupported/,
  );
  assert.equal(unsupported.stats.starts.length, 0);
});
test("cancel during confirmation prevents all login work; wrong attempt cannot cancel a later one", async () => {
  const confirmation = deferred();
  const f = fixture({ confirm: () => confirmation.promise });
  const pending = f.handlers.routes.chatgptLogin(
    undefined,
    version,
    "account",
    "one",
  );
  await tick();
  await f.handlers.routes.cancelChatgptLogin("wrong");
  assert.equal(f.stats.cancels, 0);
  await f.handlers.routes.cancelChatgptLogin("one");
  confirmation.resolve(true);
  await assert.rejects(pending, /account_cancelled/);
  assert.equal(f.stats.starts.length, 0);
});
test("cancel after launch invalidates late success and waits for owned flight close", async () => {
  const f = fixture();
  const pending = f.handlers.routes.chatgptLogin(
    undefined,
    version,
    "account",
    "one",
  );
  await tick();
  await f.handlers.routes.cancelChatgptLogin("one");
  f.result.resolve(snapshot);
  await assert.rejects(pending, /account_cancelled/);
  assert.ok(f.stats.cancels >= 1);
});
test("changed settings or unavailable account prevents authorization; only one flight is allowed", async () => {
  const f = fixture({
    query: async () => ({ ...snapshot, version: "b".repeat(64) }),
  });
  await assert.rejects(
    f.handlers.routes.chatgptLogin(undefined, version, undefined, "one"),
    /version_conflict/,
  );
  assert.equal(f.stats.starts.length, 0);
  const live = fixture();
  const pending = live.handlers.routes.chatgptLogin(
    undefined,
    version,
    undefined,
    "one",
  );
  await tick();
  await assert.rejects(
    live.handlers.routes.chatgptLogin(undefined, version, undefined, "two"),
    /account_busy/,
  );
  live.result.resolve(snapshot);
  live.closed.resolve();
  await pending;
  const other = fixture();
  await assert.rejects(
    other.handlers.routes.chatgptLogin(
      undefined,
      version,
      "not-account",
      "three",
    ),
    /invalid_account_request/,
  );
  assert.equal(other.stats.starts.length, 0);
});

test("managed sidecar keeps private input open and EOF cancels only that owned process", async () => {
  const { mkdtemp, writeFile, rm, chmod } = await import("node:fs/promises");
  const { join } = await import("node:path");
  const { tmpdir } = await import("node:os");
  const { startChatgptLogin } = await import("../src/main/chatgpt-login.ts");
  const dir = await mkdtemp(join(tmpdir(), "cba-account-flight-"));
  try {
    const file = join(dir, "stub");
    await writeFile(
      file,
      `#!${process.execPath}\nlet received='';process.stdin.on('data',b=>received+=b);process.stdin.on('end',()=>{ const r=JSON.parse(received);process.stdout.write(JSON.stringify({error:{code:'account_cancelled'},args:process.argv.slice(2),version:r.version}));process.exitCode=1; });\n`,
    );
    await chmod(file, 0o700);
    const flight = startChatgptLogin(file, { version: "missing" });
    let done = false;
    flight.closed.then(() => (done = true));
    await new Promise((r) => setTimeout(r, 40));
    assert.equal(
      done,
      false,
      "stdin must stay open for the authorization lifetime",
    );
    const rejected = assert.rejects(flight.result, /account_cancelled/);
    flight.cancel();
    await rejected;
    await flight.closed;
    assert.equal(done, true);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
