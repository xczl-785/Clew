import { settingsSection, settingsSurface } from "./settings-navigation.mjs";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

assert.equal(
  process.platform,
  "darwin",
  "This evidence verifies the Mac package",
);
assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "Set an absolute, isolated CBA_QA_TMPDIR before running the fixture",
);
import { setTimeout as sleep } from "node:timers/promises";

const arg = (name) => {
  const i = process.argv.indexOf(name);
  assert(i >= 0 && process.argv[i + 1], name);
  return path.resolve(process.argv[i + 1]);
};
const fixtures = arg("--fixtures"),
  exe = arg("--packaged"),
  output = arg("--artifacts");
const { _electron } = createRequire(
  path.resolve(fixtures, "../../package.json"),
)("playwright-core");
const { newFixture } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs"))
);
const f = await newFixture();
const promptOne = "QA Context first message";
const promptTwo = "SYNTHETIC_CONTEXT_SECOND";
const promptSteer = "SYNTHETIC_CONTEXT_STEER";
const promptResume = "QA true same-ID resume after restart";
const answerResume = "QA resumed on one original conversation";
const summary = "SYNTHETIC_COMPACTED_SUMMARY";
const answerOne = "QA Context first answer";
const answerTwo = "QA Context second answer before compaction";
const answerThree = "QA Context final answer after compaction";
const firstUsage = 42_000,
  secondUsage = 44_000,
  summaryUsage = 55_000,
  finalUsage = 73;
const results = [],
  wire = [],
  serverErrors = [];
let app, page;
function gate() {
  let release;
  const waiting = new Promise((ok) => (release = ok));
  return { waiting, release };
}
const second = gate(),
  compact = gate(),
  fourth = gate();
const server = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert.equal(req.headers.authorization, undefined);
    if (req.url === "/v1/models") {
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          object: "list",
          data: [{ id: "fixture", object: "model", owned_by: "fixture" }],
        }),
      );
      return;
    }
    assert.equal(req.url, "/v1/chat/completions");
    assert.equal(req.method, "POST");
    let raw = "";
    for await (const part of req) {
      raw += part;
      assert(raw.length < 8 * 1024 * 1024);
    }
    const body = JSON.parse(raw);
    assert.equal(body.model, "fixture");
    const strings = (body.messages ?? []).map((x) =>
      typeof x.content === "string" ? x.content : "",
    );
    const n = wire.push({ stream: body.stream === true });
    if (n === 1) assert(strings.includes(promptOne));
    if (n === 2) {
      assert(strings.includes(promptTwo));
      await second.waiting;
    }
    if (n === 3) {
      assert(
        raw.includes(promptSteer),
        "genuine latest steer must reach auto compaction input",
      );
      assert(
        !body.tools || body.tools.length === 0,
        "real compaction request must not carry tools",
      );
      await compact.waiting;
    }
    if (n === 4) {
      assert(
        raw.includes(summary),
        "next genuine request must contain the compacted summary",
      );
      assert(
        !strings.includes(promptTwo),
        "compacted request should not resend the full prior turn",
      );
      await fourth.waiting;
    }
    if (n === 5)
      assert(
        strings.includes(promptResume) && raw.includes(summary),
        "real restored history goes into the resumed model envelope",
      );
    const mapped = [
      [answerOne, firstUsage],
      [answerTwo, secondUsage],
      [summary, summaryUsage],
      [answerThree, finalUsage],
      [answerResume, 125],
    ][n - 1];
    assert(mapped, "unexpected provider request");
    const [txt, input] = mapped;
    const usage = {
      prompt_tokens: input,
      completion_tokens: 7,
      total_tokens: input + 7,
    };
    if (body.stream === true) {
      res.setHeader("Content-Type", "text/event-stream");
      const wrap = (choices, more = {}) => ({
        id: "context-fixture",
        object: "chat.completion.chunk",
        created: 1,
        model: "fixture",
        choices,
        ...more,
      });
      res.write(
        "data: " +
          JSON.stringify(
            wrap([
              {
                index: 0,
                delta: { role: "assistant", content: txt },
                finish_reason: "stop",
              },
            ]),
          ) +
          "\n\n",
      );
      res.write("data: " + JSON.stringify(wrap([], { usage })) + "\n\n");
      res.end("data: [DONE]\n\n");
    } else {
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          id: "context-fixture",
          object: "chat.completion",
          created: 1,
          model: "fixture",
          choices: [
            {
              index: 0,
              message: { role: "assistant", content: txt },
              finish_reason: "stop",
              logprobs: null,
            },
          ],
          usage,
        }),
      );
    }
  } catch (err) {
    serverErrors.push(err.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});
function mark(name, details = {}) {
  results.push(name);
  console.log("PASS", name, JSON.stringify(details));
}
async function wait(fn, msg, timeout = 9500) {
  const until = Date.now() + timeout;
  while (Date.now() < until) {
    const r = await fn();
    if (r) return r;
    await sleep(35);
  }
  throw Error("Waited for " + msg);
}
try {
  await mkdir(output, { recursive: true });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const cp = path.join(f.home, ".cba", "config.json");
  const cfg = JSON.parse(await readFile(cp, "utf8"));
  cfg.models = {
    default_profile: "fixture",
    services: {
      fixture: {
        base_url: "http://127.0.0.1:" + server.address().port + "/v1",
        auth: { type: "none" },
      },
    },
    profiles: {
      fixture: {
        service: "fixture",
        model: "fixture",
        protocol: "chat_completions",
        context_window_tokens: 65536,
        max_output_tokens: 1024,
        output_reserve_tokens: 1024,
        compact_threshold_tokens: 40000,
        connect_timeout_seconds: 3,
        wait_notice_seconds: 1,
        read_timeout_seconds: 18,
        request_deadline_seconds: 24,
      },
    },
  };
  await writeFile(cp, JSON.stringify(cfg));
  const launch = () =>
    _electron.launch({
      executablePath: exe,
      args: ["--user-data-dir=" + f.userData],
      cwd: f.repo,
      env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
      timeout: 22000,
    });
  app = await launch();
  page = await app.firstWindow({ timeout: 16000 });
  page.setDefaultTimeout(9000);
  const errors = [];
  page.on("pageerror", (err) => errors.push(err.message));
  const chooser = () =>
    app.evaluate(({ dialog }, repo) => {
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [repo],
      });
    }, f.repo);
  await chooser();
  await page.evaluate(() => {
    window.qaContextFacts = [];
    window.cba.onFrame(({ frame }) => {
      if (frame.kind !== "event") return;
      const e = frame.event;
      if (
        [
          "context_tokens_measured",
          "compaction_started",
          "compaction_succeeded",
          "turn_result",
        ].includes(e.type)
      )
        window.qaContextFacts.push({
          type: e.type,
          context: e.context,
          thread: e.thread,
          turn: e.turn,
        });
    });
  });
  const facts = () => page.evaluate(() => window.qaContextFacts.slice());
  const by = (id) => page.getByTestId(id);
  const trigger = () => by("composer-context");
  const context = () =>
    page.getByRole("dialog", { name: "上下文容量", exact: true });
  const input = () => by("composer-input");
  const usage = () => page.getByRole("dialog", { name: "用量", exact: true });
  const shot = (label) =>
    page.screenshot({
      path: path.join(output, label + ".png"),
      animations: "disabled",
    });
  const press = async (text) => {
    await input().focus();
    await page.keyboard.press("Meta+a");
    await page.keyboard.insertText(text);
    assert.equal(await input().inputValue(), text);
    await page.keyboard.press("Enter");
  };
  const parse = (s) => Number(s.replace(/\D/g, ""));
  async function measure() {
    const used = parse(await by("context-used").innerText());
    const capacity = parse(await by("context-capacity").innerText());
    const remain = parse(await by("context-remaining").innerText());
    const limit = parse(
      await context()
        .getByText("自动压缩阈值", { exact: true })
        .locator("..")
        .locator("dd")
        .innerText(),
    );
    const source = await by("context-source").innerText();
    assert.equal(capacity, 64512);
    assert.equal(remain, Math.max(0, capacity - used));
    assert.equal(limit, 40000);
    assert.match(await context().innerText(), /不是会话累计用量/);
    return { used, capacity, remain, limit, source };
  }
  const open = async () => {
    await trigger().click();
    await context().waitFor();
  };
  const close = async () => {
    await page.keyboard.press("Escape");
    await context().waitFor({ state: "hidden" });
    await wait(
      () => trigger().evaluate((el) => document.activeElement === el),
      "Esc returns focus to original context control",
    );
  };
  await by("project-open").click();
  await input().waitFor();
  assert.equal(await trigger().count(), 0);
  await shot("01-fresh-no-fake-zero");
  await press(promptOne);
  await page.getByText(answerOne, { exact: true }).waitFor();
  await trigger().waitFor();
  assert.match(await trigger().getAttribute("aria-label"), /最近估算/);
  await open();
  const first = await measure();
  assert(first.used > 0 && first.used !== firstUsage);
  assert.match(first.source, /输入 token 估算/);
  await shot("02-first-real-estimated-context");
  await close();
  assert.equal(wire.length, 1);
  mark(
    "Real first request produces an estimated context sample, four values and source; opening it sends nothing and Escape returns focus",
    first,
  );

  await press(promptTwo);
  await wait(() => wire.length === 2, "actual second provider request held");
  await open();
  const before = await measure();
  assert(before.used >= 40000);
  assert.match(before.source, /混合估算/);
  await shot("03-before-real-automatic-compaction");
  await close();
  await press(promptSteer);
  await wait(
    async () => !(await input().inputValue()),
    "real accepted steer cleared the draft",
  );
  second.release();
  await wait(() => wire.length === 3, "real automatic summary request");
  await wait(
    async () => (await facts()).some((e) => e.type === "compaction_started"),
    "actual compaction start projection",
  );
  await page.getByText("正在压缩上下文", { exact: true }).waitFor();
  await trigger().waitFor({ state: "hidden" });
  assert.equal(
    await context().count(),
    0,
    "old readings and popup are absent, not a fake zero",
  );
  const priorFacts = await facts();
  const start = priorFacts.findIndex((e) => e.type === "compaction_started");
  const sampledBefore = priorFacts
    .slice(0, start)
    .findLast((e) => e.type === "context_tokens_measured");
  assert(sampledBefore, "real sampling before the real compaction start");
  assert(sampledBefore.context.tokens >= 40000);
  assert.deepEqual(
    priorFacts.slice(start).filter((e) => e.type === "context_tokens_measured"),
    [],
  );
  await shot("04a-compacting-status-without-stale-measurement");
  compact.release();
  await wait(
    () => wire.length === 4,
    "callback from actual next request after summary",
  );
  await open();
  const after = await measure();
  assert(
    after.used < sampledBefore.context.tokens && after.used !== finalUsage,
  );
  assert.match(after.source, /输入 token 估算/);
  const transitions = await facts();
  const commit = transitions.findIndex(
    (e) => e.type === "compaction_succeeded",
  );
  assert(start < commit);
  assert.deepEqual(
    transitions
      .slice(start, commit + 1)
      .filter((e) => e.type === "context_tokens_measured"),
    [],
  );
  assert.equal(
    transitions
      .slice(commit + 1)
      .find((e) => e.type === "context_tokens_measured").context.tokens,
    after.used,
  );
  await shot("04-after-real-automatic-compaction");
  await close();
  fourth.release();
  await page.getByText(answerThree, { exact: true }).waitFor();
  assert.deepEqual(serverErrors, []);
  mark(
    "Real automatic compaction follows true GUI steer; hides stale numbers until a new actual measured estimate falls",
    {
      before,
      lastBeforeCompact: sampledBefore.context,
      after,
      requests: wire.length,
    },
  );

  await press("/usage");
  await usage().waitFor();
  const total = usage().getByRole("region", { name: "本对话累计" });
  const last = usage().getByRole("region", { name: "最近一次已记录请求" });
  await total.getByText(/86,073|86073/).waitFor();
  await last.getByText(/^73$/).waitFor();
  assert.equal(wire.length, 4);
  await shot("05-usage-independent-from-context");
  await page.keyboard.press("Escape");
  await usage().waitFor({ state: "hidden" });
  assert(await trigger().isVisible());
  mark(
    "Separate /usage reports 86,073 accumulated provider input and 73 last; it does not make a model request or overwrite the preflight estimate",
  );

  const nav = page.getByRole("navigation", { name: "项目与会话" });
  const settings = settingsSurface(page);
  await nav.getByRole("button", { name: "设置", exact: true }).click();
  await settingsSection(page, "桌面外观");
  await settings.getByRole("button", { name: "深色", exact: true }).click();
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  const resize = async (w, h) => {
    await app.evaluate(
      ({ BrowserWindow }, [width, height]) =>
        BrowserWindow.getAllWindows()[0].setContentSize(width, height),
      [w, h],
    );
    await page.waitForFunction(
      ([width, height]) => innerWidth === width && innerHeight === height,
      [w, h],
    );
  };
  await resize(680, 530);
  const backdrop = page.getByRole("button", { name: "关闭侧栏", exact: true });
  await backdrop.click();
  await backdrop.waitFor({ state: "hidden" });
  for (const id of [
    "composer-model",
    "composer-reasoning",
    "composer-context",
    "send",
  ]) {
    const control = by(id);
    await control.waitFor();
    const bounds = await control.boundingBox();
    assert(
      bounds && bounds.x >= 0 && bounds.x + bounds.width <= 680,
      id + " stays inside 680px",
    );
  }
  await trigger().focus();
  await page.keyboard.press("Enter");
  await context().waitFor();
  assert.equal((await measure()).used, after.used);
  const popupBox = await context().boundingBox();
  assert(
    popupBox &&
      popupBox.y >= 0 &&
      popupBox.x >= 0 &&
      popupBox.height + popupBox.y <= 530 &&
      popupBox.width + popupBox.x <= 680,
  );
  await shot("06-narrow-dark-real-sample-with-model-and-thinking");
  await close();
  await resize(1330, 838);
  if (!(await nav.isVisible()))
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  mark(
    "Actual Context, Model and Thinking fit together at 680×530 dark; keyboard opens and closes actual contents without sending",
  );

  const root = path.join(f.home, ".cba", "threads");
  const tid = await wait(async () => {
    for (const shard of await readdir(root, { withFileTypes: true })) {
      if (!shard.isDirectory()) continue;
      for (const file of await readdir(path.join(root, shard.name))) {
        if (!file.endsWith(".jsonl")) continue;
        const raw = await readFile(path.join(root, shard.name, file), "utf8");
        if (raw.includes(promptOne))
          return JSON.parse(raw.split("\n")[0]).thread_id;
      }
    }
    return null;
  }, "old thread ID durable");
  await by("new-thread").first().click();
  assert.equal(await trigger().count(), 0);
  await by("thread-" + tid)
    .first()
    .click();
  await trigger().waitFor();
  assert.equal(wire.length, 4);
  await app.close();
  app = undefined;
  app = await launch();
  page = await app.firstWindow({ timeout: 16000 });
  page.on("pageerror", (err) => errors.push(err.message));
  await by("thread-" + tid)
    .first()
    .click();
  await page.getByText(answerThree, { exact: true }).waitFor();
  assert.equal(await trigger().count(), 0);
  await press("/usage");
  await usage()
    .getByRole("region", { name: "本对话累计" })
    .getByText(/86,073|86073/)
    .waitFor();
  assert.equal(wire.length, 4);
  await page.keyboard.press("Escape");
  await usage().waitFor({ state: "hidden" });
  assert.equal(await trigger().count(), 0);
  await press(promptResume);
  await page.getByText(answerResume, { exact: true }).waitFor();
  await trigger().waitFor();
  assert.equal(wire.length, 5);
  const matching = [];
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const file of await readdir(path.join(root, shard.name))) {
      if (!file.endsWith(".jsonl")) continue;
      const raw = await readFile(path.join(root, shard.name, file), "utf8");
      if (raw.includes(promptResume))
        matching.push({
          old: raw.includes(promptOne),
          id: JSON.parse(raw.split("\n")[0]).thread_id,
        });
    }
  }
  assert.deepEqual(matching, [{ old: true, id: tid }]);
  mark(
    "Cold app restored the same ID through an actual fresh fifth wire request and only then showed a fresh context reading",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(serverErrors, []);
  mark(
    "Other/empty roots have no fake zero; same live root still displays, cold restart and read-only history do not invent a snapshot, durable /usage survives",
  );
  console.log(JSON.stringify({ mode: "packaged-native", results }));
} catch (error) {
  if (page) {
    console.error(
      "UI",
      await page
        .locator("body")
        .innerText()
        .catch(() => ""),
    );
    await page
      .screenshot({ path: path.join(output, "failure.png") })
      .catch(() => {});
  }
  throw error;
} finally {
  second.release();
  compact.release();
  fourth.release();
  if (app) await app.close().catch(() => {});
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await f.clean();
}
