// Real Clew sidecar and loopback Responses server; synthetic private desktop
// reply. Does not open a native window or exercise native capture eligibility.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";
import { createInterface } from "node:readline";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_SIDECAR ?? ""));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const png =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==";
const observed = [];
const failures = [];
const service = createServer(async (req, res) => {
  try {
    assert.equal(req.url, "/v1/responses");
    let raw = "";
    for await (const chunk of req) {
      raw += chunk;
      assert(raw.length < 1024 * 1024);
    }
    const body = JSON.parse(raw);
    observed.push(body);
    const output =
      observed.length === 1
        ? [
            {
              type: "function_call",
              id: "screenshot-item",
              call_id: "screenshot-call",
              name: "browser_control",
              arguments: '{"action":"screenshot"}',
              status: "completed",
            },
          ]
        : [
            {
              type: "message",
              id: "screenshot-answer",
              role: "assistant",
              status: "completed",
              content: [
                {
                  type: "output_text",
                  text: "Image fixture checked.",
                  annotations: [],
                },
              ],
            },
          ];
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.end(
      "data: " +
        JSON.stringify({
          type: "response.completed",
          response: {
            id: "reply-" + observed.length,
            status: "completed",
            output,
            usage: { input_tokens: 12, output_tokens: 4, total_tokens: 16 },
          },
        }) +
        "\n\n",
    );
  } catch (error) {
    failures.push(error.message);
    res.writeHead(500).end();
  }
});
let fixture, child, exited, read, guard;
try {
  fixture = await newFixture();
  await new Promise((resolve) => service.listen(0, "127.0.0.1", resolve));
  const configPath = path.join(fixture.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.models.services.qa.base_url =
    "http://127.0.0.1:" + service.address().port + "/v1";
  Object.assign(config.models.profiles.qa, {
    protocol: "responses",
    image_input: "disabled",
    tool_image_input: true,
  });
  await writeFile(configPath, JSON.stringify(config));
  child = spawn(
    process.env.CLEW_QA_SIDECAR,
    ["app-server", "--stdio", "--repo", fixture.repo],
    { env: fixture.env, stdio: ["pipe", "pipe", "pipe"] },
  );
  exited = once(child, "exit");
  let errorOutput = "";
  child.stderr.on("data", (chunk) => (errorOutput += chunk));
  guard = setTimeout(() => child.kill("SIGKILL"), 15000);
  read = createInterface({ input: child.stdout });
  const next = read[Symbol.asyncIterator]();
  let id = 0;
  function send(method, data = {}) {
    child.stdin.write(
      JSON.stringify({ id: ++id, command: { method, ...data } }) + "\n",
    );
    return id;
  }
  async function advance(match) {
    for (;;) {
      const line = await next.next();
      if (line.done) throw Error("Sidecar exited: " + errorOutput.slice(-1200));
      const frame = JSON.parse(line.value);
      if (match(frame)) return frame;
      if (frame.kind === "event" && frame.event?.type === "turn_failed")
        throw Error("Turn failed: " + JSON.stringify(frame.event));
    }
  }
  async function ask(method, data = {}) {
    const selected = send(method, data);
    const frame = await advance(
      (f) => f.kind === "response" && f.id === selected,
    );
    assert("Ok" in frame.result, JSON.stringify(frame));
  }
  await ask("hello_identity", { version: 1 });
  await ask("enable_desktop_display", { manual_only: true });
  send("start", {
    input_id: "tool-image-fixture",
    text: "Check the fixture view.",
    desktop_user: true,
  });
  const { event } = await advance(
    (f) => f.event?.type === "desktop_browser_request",
  );
  assert.equal(event.action.action, "screenshot");
  assert.equal(event.task_input_id, "tool-image-fixture");
  send("desktop_browser_reply", {
    request_id: event.request_id,
    outcome: { status: "captured" },
    capture_png: png,
  });
  await advance(
    (f) =>
      f.event?.type === "turn_result" || f.event?.type === "turn_completed",
  );
  await ask("close");
  child.stdin.end();
  assert.deepEqual(await exited, [0, null]);
  assert.deepEqual(failures, []);
  assert(observed.length >= 2);
  const spec = observed[0].tools.find((t) => t.name === "browser_control");
  assert(JSON.stringify(spec).includes("screenshot"));
  const result = observed[1].input.find(
    (i) => i.type === "function_call_output",
  );
  assert.equal(result.call_id, "screenshot-call");
  assert.equal(JSON.parse(result.output[0].text).status, "captured");
  assert.match(result.output[1].image_url, /^data:image\/png;base64,/);
  assert(
    !observed[1].input.some(
      (i) => i.role === "user" && JSON.stringify(i).includes("input_image"),
    ),
  );
  console.log(
    "Real sidecar manual screenshot request → private PNG IPC → same CallID → Responses image function output, no user image.",
  );
} finally {
  clearTimeout(guard);
  read?.close();
  if (child && child.exitCode === null && child.signalCode === null) {
    child.kill("SIGKILL");
    await exited;
  }
  service.closeAllConnections();
  if (service.listening) await new Promise((resolve) => service.close(resolve));
  if (fixture) await fixture.clean();
}
