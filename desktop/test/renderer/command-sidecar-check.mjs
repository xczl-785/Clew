// Real renderer + actual STDIO writer + loopback synthetic model; no Electron/native window.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { createServer } from "node:http";
import { mkdir, writeFile, rm } from "node:fs/promises";
import path from "node:path";
const root = process.env.PROOF_DIR,
  bin = process.env.CLEW_BIN,
  mode = process.env.COMPLETION_MODE || "resume";
assert(path.isAbsolute(root));
assert(path.isAbsolute(bin));
const home = path.join(root, "home"),
  repo = path.join(root, "project");
await mkdir(home, { recursive: true });
await mkdir(repo, { recursive: true });
const requests = [],
  peers = [],
  errors = [],
  claims = [];
const http = createServer(async (req, res) => {
  try {
    let text = "";
    for await (const part of req) text += part;
    const body = JSON.parse(text);
    assert.equal(req.headers.authorization, undefined);
    if (!body.tools) {
      res.end(
        JSON.stringify({
          choices: [{ message: { content: '{"title":"Command fixture"}' } }],
        }),
      );
      return;
    }
    requests.push(body);
    const user = body.messages.find((m) => m.role === "user")?.content;
    const tool = body.messages.some((m) => m.role === "tool");
    const resumed = body.messages.some((m) =>
      String(m.content).includes("<host-command-completions>"),
    );
    let delta,
      finish = "stop";
    if (String(user).includes("OTHER"))
      delta = { role: "assistant", content: "OTHER_CONVERSATION_DONE" };
    else if (!tool) {
      delta = {
        role: "assistant",
        tool_calls: [
          {
            index: 0,
            id: "run-fixture",
            type: "function",
            function: {
              name: "run_command",
              arguments: JSON.stringify({
                command:
                  "while [ ! -f .command-release ]; do /bin/sleep 0.02; done; printf 'FINAL_STDERR_DATA_ONLY\\n' >&2; exit 7",
                timeout: 40,
                yield_time_ms: 25,
                completion: mode,
              }),
            },
          },
        ],
      };
      finish = "tool_calls";
    } else
      delta = {
        role: "assistant",
        content: resumed
          ? "COMMAND_FOLLOWUP_FINISHED"
          : "ORIGINAL_TURN_FINISHED",
      };
    const data =
      "data: " +
      JSON.stringify({
        id: "fixture",
        object: "chat.completion.chunk",
        created: 1,
        model: "fixture-model",
        choices: [{ index: 0, delta, finish_reason: finish }],
      }) +
      "\n\ndata: [DONE]\n\n";
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.end(data);
  } catch (e) {
    errors.push(String(e));
    res.writeHead(500);
    res.end();
  }
});
await new Promise((r) => http.listen(0, "127.0.0.1", r));
const config = path.join(root, "config.json");
await writeFile(
  config,
  JSON.stringify({
    permissions: { mode: "full_access", include_temp: false },
    models: {
      default_profile: "fixture",
      services: {
        fixture: {
          base_url: `http://127.0.0.1:${http.address().port}/v1`,
          auth: { type: "none" },
        },
      },
      profiles: {
        fixture: {
          service: "fixture",
          model: "fixture-model",
          protocol: "chat_completions",
          context_window_tokens: 65536,
          max_output_tokens: 1024,
          output_reserve_tokens: 1024,
          compact_threshold_tokens: 40960,
          connect_timeout_seconds: 2,
          wait_notice_seconds: 1,
          read_timeout_seconds: 12,
          request_deadline_seconds: 20,
        },
      },
    },
  }),
);
const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
const page = await browser.newPage({ viewport: { width: 1180, height: 800 } });
page.setDefaultTimeout(15000);
page.on("pageerror", (e) => {
  console.error("PAGEERROR", e.message);
  errors.push(e.message);
});
const env = {
  PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
  HOME: home,
  USERPROFILE: home,
  LOCALAPPDATA: home,
  XDG_DATA_HOME: home,
  CLEW_LANG: "en",
  NO_PROXY: "127.0.0.1",
};
async function open() {
  const sid = "peer-" + peers.length;
  const child = spawn(
    bin,
    ["app-server", "--stdio", "--repo", repo, "--config", config],
    { cwd: repo, env, stdio: ["pipe", "pipe", "pipe"] },
  );
  const pending = new Map(),
    frames = [];
  let seq = 0,
    stderr = "";
  const peer = {
    sid,
    child,
    frames,
    request: (method, params = {}) =>
      new Promise((resolve, reject) => {
        const id = ++seq;
        pending.set(id, { resolve, reject });
        child.stdin.write(
          JSON.stringify({ id, command: { method, ...params } }) + "\n",
        );
      }),
  };
  peers.push(peer);
  child.stderr.on("data", (b) => (stderr += b));
  peer.exit = new Promise((resolve) =>
    child.once("close", (code, signal) => {
      for (const p of pending.values()) p.reject(Error(stderr));
      resolve({ code, signal, stderr });
    }),
  );
  createInterface({ input: child.stdout }).on("line", (line) => {
    const frame = JSON.parse(line);
    frames.push(frame);
    if (frame.kind === "response") {
      const p = pending.get(frame.id);
      pending.delete(frame.id);
      if (p) {
        if ("Ok" in frame.result) p.resolve(frame.result.Ok);
        else p.reject(Error(frame.result.Err));
      }
    } else
      void page
        .evaluate(({ id, frame }) => window.commandReceiver?.({ id, frame }), {
          id: sid,
          frame,
        })
        .catch((e) => errors.push(String(e)));
  });
  const hello = await peer.request("hello_identity", { version: 1 });
  return {
    id: sid,
    projectId: "fixture",
    threadId: hello.thread || undefined,
    workingModel: hello.workingModel,
  };
}
let cold;
await page.exposeFunction("commandBridge", async (method, args) => {
  if (method === "ui")
    return {
      theme: "light",
      drafts: {},
      followUp: "queue",
      ...(cold
        ? { lastView: { projectId: "fixture", threadId: cold.id } }
        : {}),
    };
  if (method === "threads")
    return {
      threads: cold
        ? [{ id: cold.id, title: "Recorded command fixture", archived: false }]
        : [],
      nextOffset: null,
    };
  if (method === "history") return cold.history;
  if (method === "open") return open();
  const p = peers.find((p) => p.sid === args[0]);
  assert(p);
  if (method === "send")
    return p.request("start", { text: args[1], input_id: args[4] });
  if (method === "resume") {
    claims.push(args);
    return p.request("resume_command_completion", { session: args[1] });
  }
  if (method === "interrupt") return p.request("interrupt", { turn: args[1] });
});
await page.addInitScript(() => {
  window.clew = {
    projects: async () => [
      { id: "fixture", name: "Command fixture", path: "/isolated" },
    ],
    readUI: () => window.commandBridge("ui", []),
    saveUI: async () => {},
    onBeforeClose: () => () => {},
    onBrowserPreview: () => () => {},
    peerInbox: async () => ({ items: [], hasMore: false }),
    onFrame: (f) => {
      window.commandReceiver = f;
      return () => {};
    },
    threads: () => window.commandBridge("threads", []),
    history: () => window.commandBridge("history", []),
    catalogRevision: async () => ({ catalog: "same", project: "same" }),
    fileCandidates: async () => ({ status: "empty", items: [] }),
    messageActions: async () => [],
    settings: async () => ({
      profiles: [
        {
          id: "fixture",
          model: "fixture-model",
          credentialStatus: "not_required",
        },
      ],
      defaultProfile: "fixture",
      permission: "full_access",
      version: "1",
    }),
    openSession: () => window.commandBridge("open", []),
    send: (...args) => window.commandBridge("send", args),
    resumeCommandCompletion: (...args) => window.commandBridge("resume", args),
    interrupt: (...args) => window.commandBridge("interrupt", args),
    threadPermission: async () => ({
      mode: "full_access",
      version: 0,
      autoAvailable: true,
    }),
    permissionState: async () => ({
      mode: "full_access",
      version: 0,
      autoAvailable: true,
    }),
    reviewFiles: async () => ({
      kind: "not-repo",
      files: [],
      truncated: false,
    }),
    childAgents: async () => ({ items: [], truncated: false }),
  };
});
try {
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  await page
    .getByTestId("composer-input")
    .fill("Run the background build fixture");
  await page.getByTestId("send").click();
  await page.getByText("ORIGINAL_TURN_FINISHED", { exact: true }).waitFor();
  const card = page
    .locator(".message-activity")
    .filter({ hasText: "run_command" });
  await card
    .getByText(mode === "resume" ? "后台运行中 · 完成后继续" : "后台运行中", {
      exact: true,
    })
    .waitFor();
  assert.equal(requests.length, 2);
  const original = peers[0].frames.find(
    (f) => f.event?.type === "turn_started",
  ).event;
  await page.screenshot({ path: path.join(root, "running.png") });
  await page.getByTestId("new-thread").click();
  await page.getByTestId("composer-input").fill("OTHER conversation");
  await page.getByTestId("send").click();
  await page.getByText("OTHER_CONVERSATION_DONE", { exact: true }).waitFor();
  const otherEnd = Date.now() + 15000;
  while (!peers[1].frames.some((f) => f.event?.type === "turn_result")) {
    assert(Date.now() < otherEnd);
    await new Promise((r) => setTimeout(r, 20));
  }
  await page.getByTestId("stop").waitFor({ state: "hidden" });
  await page.getByTestId("composer-input").fill("UNSENT_OTHER_DRAFT");
  assert.equal(
    await page.getByTestId("composer-input").inputValue(),
    "UNSENT_OTHER_DRAFT",
  );
  await writeFile(path.join(repo, ".command-release"), "release");
  const until = Date.now() + 15000;
  while (
    !peers[0].frames.some(
      (f) => f.event?.type === "command_activity" && f.event.state === "exited",
    )
  ) {
    assert(Date.now() < until);
    await new Promise((r) => setTimeout(r, 20));
  }
  if (mode === "resume") {
    const until = Date.now() + 15000;
    while (
      !peers[0].frames.some(
        (f) =>
          f.event?.type === "turn_result" &&
          f.event.trigger === "command_completion",
      )
    ) {
      assert(Date.now() < until);
      await new Promise((r) => setTimeout(r, 20));
    }
  }
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(
    await page.getByTestId("composer-input").inputValue(),
    "UNSENT_OTHER_DRAFT",
  );
  assert.equal(await card.count(), 0);
  await page.getByTestId("thread-" + original.thread).click();
  await card.getByText("失败 · 退出码 7", { exact: true }).waitFor();
  if (mode === "resume")
    await page
      .getByText("COMMAND_FOLLOWUP_FINISHED", { exact: true })
      .waitFor();
  assert.equal(requests.length, mode === "resume" ? 4 : 3);
  assert.equal(claims.length, mode === "resume" ? 1 : 0);
  assert.equal(await page.getByLabel("你", { exact: true }).count(), 1);
  assert.deepEqual(errors, []);
  await page.screenshot({ path: path.join(root, "terminal.png") });
  const terminals = peers[0].frames.filter(
    (f) => f.event?.type === "command_activity" && f.event.state === "exited",
  );
  assert.equal(terminals.length, 1);
  assert.equal(terminals[0].event.resources_reclaimed, true);
  await writeFile(
    path.join(root, "frames.json"),
    JSON.stringify(
      peers.map((p) => p.frames),
      null,
      2,
    ),
  );
  await writeFile(
    path.join(root, "requests.json"),
    JSON.stringify(requests, null, 2),
  );
  await writeFile(
    path.join(root, "result.json"),
    JSON.stringify(
      {
        mode,
        requests: requests.length,
        claims: claims.length,
        sidecars: peers.length,
        original,
        terminal: terminals[0].event,
        otherDraftPreserved: true,
        nativeWindow: false,
        sidecarPids: peers.map((p) => p.child.pid),
        httpPort: http.address().port,
      },
      null,
      2,
    ),
  );
  const read = spawn(bin, ["desktop-data"], {
    cwd: repo,
    env,
    stdio: ["pipe", "pipe", "pipe"],
  });
  let readOut = "",
    readErr = "";
  read.stdout.on("data", (b) => (readOut += b));
  read.stderr.on("data", (b) => (readErr += b));
  const readExit = new Promise((resolve) => read.once("close", resolve));
  read.stdin.end(
    JSON.stringify({ op: "read", repo, id: original.thread, limit: 60 }),
  );
  assert.equal(await readExit, 0, readErr + readOut);
  cold = { id: original.thread, history: JSON.parse(readOut) };
  await writeFile(
    path.join(root, "cold-history.json"),
    JSON.stringify(cold.history, null, 2),
  );
  const requestCount = requests.length;
  await page.reload();
  await page.getByTestId("thread-" + original.thread).click();
  await page
    .locator(".message-activity")
    .filter({ hasText: "run_command" })
    .getByText("失败 · 退出码 7", { exact: true })
    .waitFor();
  assert.equal(requests.length, requestCount);
  assert.equal(peers.length, 2, "cold read does not create another writer");
  await page.screenshot({ path: path.join(root, "cold-terminal.png") });
  assert.deepEqual(errors, []);
  console.log(
    "PASS real renderer+two STDIO sidecars + persisted cold card",
    mode,
    root,
  );
} catch (error) {
  await writeFile(
    path.join(root, "failed-frames.json"),
    JSON.stringify(
      peers.map((p) => p.frames),
      null,
      2,
    ),
  );
  await writeFile(
    path.join(root, "failed-ui.txt"),
    await page.locator("body").innerText(),
  );
  await page.screenshot({ path: path.join(root, "failed.png") });
  throw error;
} finally {
  for (const p of peers) {
    try {
      await p.request("close");
    } catch {}
    p.child.stdin.end();
    await p.exit;
  }
  await browser.close();
  await new Promise((r) => http.close(r));
  await rm(home, { recursive: true, force: true });
  await rm(repo, { recursive: true, force: true });
  await rm(config, { force: true });
}
