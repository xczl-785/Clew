// Real Electron + matching Rust sidecar. All pages, commands and model replies
// are disposable fixtures on loopback. The model is scripted, not an autonomy test.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const html =
  "<title>Project validation</title><main><h1>Project validation</h1>" +
  "<button type=\"button\" onclick=\"document.querySelector('p').textContent='Changes applied'\">" +
  "Apply sample</button><p>Awaiting input</p></main>";
const initial = "核对项目的验收页和设置交互。";
const newBuild = "确认修改后，项目页的应用按钮能正常工作。";
const cases = new Map(
  [
    [initial, "already-running"],
    [newBuild, "task-started"],
  ].map(([prompt, label]) => [
    prompt,
    { label, step: "list", ready: false, proceed: deferred(), history: [] },
  ]),
);
for (const prompt of cases.keys())
  assert(!/浏览器|本机|端口|服务|localhost|https?:|\d/i.test(prompt));

function deferred() {
  let release;
  const wait = new Promise((resolve) => {
    release = resolve;
  });
  return { wait, release };
}

async function waitFor(check, label) {
  for (let i = 0; i < 250; i++) {
    if (await check()) return;
    await pause(30);
  }
  throw Error("Timed out: " + label);
}

const scriptName = "preview-fixture.mjs";
const urlFromPort = (port) => "http://127.0.0.1:" + port + "/";
let app, fixture, firstTab, existingUrl;
const requests = [];
const alreadyRunning = createServer((req, res) => {
  requests.push([req.method, req.url]);
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(html);
});
try {
  await new Promise((resolve, reject) => {
    alreadyRunning.once("error", reject);
    alreadyRunning.listen(0, "127.0.0.1", resolve);
  });
  existingUrl = urlFromPort(alreadyRunning.address().port);

  const node = process.execPath;
  const quotedNode =
    process.platform === "win32"
      ? "& '" + node.replaceAll("'", "''") + "'"
      : "'" + node.replaceAll("'", "'\\''") + "'";
  fixture = await newFixture({
    async scriptTurn({ body, msgs, user, toolReply, emit }) {
      const task = cases.get(user);
      if (!task) return false;
      const names = (body.tools ?? []).map(({ function: tool }) => tool?.name);
      assert(
        names.includes("browser_control") && names.includes("open_in_clew"),
      );
      const value = toolReply ? JSON.parse(msgs.at(-1).content) : undefined;
      if (value?.status) task.history.push(value.status);
      const issue = (step, name, args) => {
        task.step = step;
        task.calls = (task.calls ?? 0) + 1;
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "preview-" + task.calls,
                type: "function",
                function: { name, arguments: JSON.stringify(args) },
              },
            ],
          },
          "tool_calls",
        );
        return true;
      };
      const browser = (step, action, fields = {}) =>
        issue(step, "browser_control", { action, ...fields });
      const open = (step) =>
        issue(step, "open_in_clew", { kind: "web", url: task.url });
      const proceedToTarget = () => {
        if (task.label === "already-running") {
          task.url = existingUrl;
          return open("opened");
        }
        assert(names.includes("run_command"));
        return issue("running", "run_command", {
          command: quotedNode + " " + scriptName,
          timeout: 80,
          yield_time_ms: 160,
        });
      };
      switch (task.step) {
        case "list":
          return browser("empty", "list");
        case "empty":
          assert.deepEqual(value, { status: "listed", tabs: [] });
          return proceedToTarget();
        case "running": {
          assert.equal(value.state, "running");
          task.process = value.process_id ?? task.process;
          assert.equal(typeof task.process, "string");
          const port = value.stdout?.match(/\bPORT=(\d{2,5})\b/)?.[1];
          if (port) {
            assert.equal(
              port,
              await readFile(
                path.join(fixture.repo, "fixture-listen.port"),
                "utf8",
              ),
            );
            task.url = urlFromPort(port);
            assert.notEqual(task.url, existingUrl);
            return open("opened");
          }
          assert((task.launchPoll = (task.launchPoll ?? 0) + 1) < 20);
          return issue("running", "poll_command", {
            process_id: task.process,
            yield_time_ms: 150,
          });
        }
        case "opened":
          assert.equal(value.status, "opened");
          assert.equal(value.reused, false);
          task.tab = value.tab_id;
          assert.equal(typeof task.tab, "string");
          await waitFor(
            () =>
              app.evaluate(
                ({ webContents }, expected) =>
                  webContents
                    .getAllWebContents()
                    .some(
                      (page) => page.getURL() === expected && !page.isLoading(),
                    ),
                task.url,
              ),
            "real guest navigation",
          );
          return browser("listed", "list");
        case "listed":
          assert.deepEqual(
            value.tabs.map((tab) => tab.tab),
            [task.tab],
          );
          return firstTab
            ? browser("foreign", "observe", { tab: firstTab })
            : browser("observed", "observe", { tab: task.tab });
        case "foreign":
          assert.equal(value.status, "unknown_tab");
          return browser("observed", "observe", { tab: task.tab });
        case "observed": {
          assert.equal(value.status, "observed");
          assert(JSON.stringify(value).includes("Awaiting input"));
          const button = value.controls.find(
            ({ label }) => label === "Apply sample",
          );
          assert(button);
          return browser("acted", "click", { reference: button.reference });
        }
        case "acted":
          assert.equal(value.status, "action_issued");
          return browser("verified", "observe", { tab: task.tab });
        case "verified":
          assert.equal(value.status, "observed");
          assert(JSON.stringify(value).includes("Changes applied"));
          task.ready = true;
          await task.proceed.wait; // The GUI Stop is pressed while this task is still live.
          return browser("stopped", "observe", { tab: task.tab });
        case "stopped":
          assert.equal(value.status, "browser_stopped");
          return open("openAfterStop");
        case "openAfterStop":
          assert.equal(value.status, "not_displayed");
          assert.equal(value.code, "browser_stopped");
          if (task.process)
            return issue("finished", "stop_command", {
              process_id: task.process,
              yield_time_ms: 200,
            });
          break;
        case "finished":
          if (value.state === "running" || value.state === "stopping") {
            assert((task.stopPoll = (task.stopPoll ?? 0) + 1) < 20);
            return issue("finished", "poll_command", {
              process_id: task.process,
              yield_time_ms: 150,
            });
          }
          assert.equal(value.state, "exited");
          break;
        default:
          throw Error(task.step);
      }
      emit({ content: "QA browser finished: " + task.label }, "stop");
      return true;
    },
  });

  // Use the inherited real permission mode in disposable config. The Browser
  // tool has no new ability to grant command execution or network access.
  const configPath = path.join(fixture.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.permissions.mode = "full_access";
  await writeFile(configPath, JSON.stringify(config));
  await writeFile(
    path.join(fixture.repo, scriptName),
    `
import { createServer } from "node:http";
import { appendFileSync, writeFileSync } from "node:fs";
const server = createServer((req, res) => {
  appendFileSync("fixture-hit.log", req.method + " " + req.url + "\\n");
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(${JSON.stringify(html)});
});
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  writeFileSync("fixture-listen.port", String(port), { flag: "wx" });
  console.log("PORT=" + port);
});
`,
  );

  app = await _electron.launch({
    executablePath: (await import("electron")).default,
    args: [
      desktop,
      "--user-data-dir=" + fixture.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
    ],
    cwd: fixture.repo,
    env: fixture.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  await app.evaluate(({ BrowserWindow, dialog }, repo) => {
    BrowserWindow.getAllWindows()[0].hide(); // No desktop foreground takeover.
    dialog.showOpenDialog = async () => ({
      filePaths: [repo],
      canceled: false,
    });
  }, fixture.repo);
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await page.locator('.nav-project-row[aria-current="true"]').waitFor();
  for (const [prompt, task] of cases) {
    await by("new-thread").first().click();
    await by("composer-input").fill(prompt);
    await by("send").click();
    await waitFor(() => {
      if (fixture.errors.length) throw Error(fixture.errors.join("\n"));
      return task.ready;
    }, task.label + ": authoritative DOM readback");
    await by("browser-control-stop").click();
    await by("browser-control-stop").waitFor({ state: "hidden" });
    task.proceed.release();
    await page
      .getByText("QA browser finished: " + task.label, { exact: true })
      .waitFor();
    firstTab ??= task.tab;
    console.log("PASS", task.label, task.history.join(" -> "));
  }
  assert(requests.some(([method, url]) => method === "GET" && url === "/"));
  assert.match(
    await readFile(path.join(fixture.repo, "fixture-hit.log"), "utf8"),
    /^GET \/$/m,
  );
  assert.deepEqual(fixture.errors, []);
} finally {
  for (const task of cases.values()) task.proceed.release();
  await app?.close().catch(() => {});
  await fixture?.clean();
  alreadyRunning.closeAllConnections();
  await new Promise((resolve) => alreadyRunning.close(resolve));
}
