// Preflight and oracle for the installed desktop-path tests. Never a substitute for clicking the GUI.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import path from "node:path";
import {
  newFixture,
  question,
  nextQuestion,
  beforeText,
  afterText,
  receipt,
} from "./fixture.mjs";

export function peer(bin, args, f) {
  const child = spawn(bin, args, {
    cwd: f.repo,
    env: f.env,
    stdio: ["pipe", "pipe", "pipe"],
  });
  let stderr = "",
    seq = 0,
    dead = false;
  const history = [],
    pending = new Map(),
    watchers = new Set();
  const exit = new Promise((resolve) =>
    child.once("close", (code, signal) => {
      dead = true;
      const cause = new Error(
        "Clew child closed " + JSON.stringify({ code, signal, stderr }),
      );
      for (const { reject } of pending.values()) reject(cause);
      for (const watcher of watchers) watcher.reject(cause);
      resolve({ code, signal, stderr });
    }),
  );
  child.stderr.on("data", (b) => {
    stderr = (stderr + b).slice(-2000);
  });
  createInterface({ input: child.stdout }).on("line", (line) => {
    const frame = JSON.parse(line);
    history.push(frame);
    if (frame.kind === "response") {
      const waiter = pending.get(frame.id);
      pending.delete(frame.id);
      if (waiter) {
        const { result } = frame;
        if (Object.hasOwn(result, "Ok")) waiter.resolve(result.Ok);
        else waiter.reject(new Error(result.Err));
      }
    }
    for (const watcher of watchers) {
      if (watcher.p(frame)) {
        watchers.delete(watcher);
        watcher.resolve(frame);
      }
    }
  });
  return {
    child,
    exit,
    history,
    request: (method, params = {}) =>
      new Promise((resolve, reject) => {
        if (dead) {
          reject(new Error("sidecar already exited: " + stderr));
          return;
        }
        const id = ++seq;
        pending.set(id, { resolve, reject });
        child.stdin.write(
          JSON.stringify({ id, command: { method, ...params } }) + "\n",
        );
      }),
    wait: (p) => {
      const frame = history.find(p);
      if (frame) return Promise.resolve(frame);
      return new Promise((resolve, reject) => {
        if (dead) reject(new Error("already closed: " + stderr));
        else watchers.add({ p, resolve, reject });
      });
    },
    dispose: () => {
      if (!dead) child.kill();
      return exit;
    },
  };
}

export function deadline(promise, ms = 20000, where = "operation") {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error("Timed out: " + where)), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}
export async function preflight(bin) {
  const f = await newFixture(),
    children = [];
  const open = (args) => {
    const s = peer(bin, args, f);
    children.push(s);
    return s;
  };
  try {
    const s = open(["app-server", "--stdio", "--repo", f.repo]);
    assert.equal(
      (await deadline(s.request("hello", { version: 1 }))).version,
      1,
    );
    await deadline(
      s.request("start", { input_id: "qa-correlation", text: question }),
    );
    const approval = (
      await deadline(
        s.wait((e) => e.kind === "approval"),
        20000,
        "real file edit should request permission",
      )
    ).request;
    assert.equal(
      await readFile(path.join(f.repo, "review.txt"), "utf8"),
      beforeText,
    );
    assert.equal(approval.tool, "apply_patch");
    await deadline(
      s.request("approval", {
        request_id: approval.request_id,
        decision: "once",
      }),
    );
    const committed = (
      await deadline(
        s.wait(
          (e) => e.kind === "event" && e.event.type === "assistant_committed",
        ),
        20000,
        "committed reply",
      )
    ).event;
    await deadline(
      s.wait((e) => e.kind === "event" && e.event.type === "turn_result"),
    );
    assert.equal(committed.content, receipt);
    assert.equal(
      await readFile(path.join(f.repo, "review.txt"), "utf8"),
      afterText,
    );
    assert.match(f.git("diff", "--", "review.txt"), /After independent review/);
    const id = committed.thread;
    assert(id);
    const locked = open(["app-server", "--stdio", "--resume", id]);
    const lockedState = await deadline(
      locked.request("hello", { version: 1 }).then(
        (v) => ({ accepted: v }),
        (e) => ({ failure: e.message }),
      ),
    );
    assert(
      !lockedState.accepted,
      "same thread writable twice: " + JSON.stringify(lockedState),
    );
    await deadline(s.request("close"));
    await deadline(s.exit);
    const resumed = open(["app-server", "--stdio", "--resume", id]);
    const hello = await deadline(resumed.request("hello", { version: 1 }));
    assert(
      hello.restored.conversation.some((e) => e.text === receipt),
      "missing history after release",
    );
    await deadline(
      resumed.request("start", { input_id: "second", text: nextQuestion }),
    );
    await deadline(
      resumed.wait((e) => e.kind === "event" && e.event.type === "turn_result"),
    );
    await deadline(resumed.request("close"));
    await deadline(resumed.exit);
    assert.deepEqual(f.errors, []);
    assert.equal(f.seen.filter((v) => v.user === question).length, 2);
    return {
      validated: "sidecar and synthetic provider (not desktop UI)",
      approvedPatch: true,
      lockedWriter: true,
      restoredAfterRelease: true,
    };
  } finally {
    await Promise.allSettled(children.map((v) => v.dispose()));
    await f.clean();
  }
}
if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const bin = process.argv[2];
  assert(bin && path.isAbsolute(bin), "pass absolute Clew executable");
  console.log(await preflight(bin));
}
