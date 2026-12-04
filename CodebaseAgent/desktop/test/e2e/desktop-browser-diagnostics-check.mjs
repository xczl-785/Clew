// Real Electron + matching Rust, private profiles and two in-process loopback
// fixtures. Page text, address and input are synthetic privacy canaries.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { once } from "node:events";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";

const appPath = fileURLToPath(new URL("../..", import.meta.url));
const prefix = "CBA_BROWSER_PREVIEW ";
const pageText = "PRIVACY-DIAGNOSTIC-PAGE-CANARY";
const title = "PRIVACY-DIAGNOSTIC-TITLE-CANARY";
const route = "/PRIVACY-DIAGNOSTIC-PATH-CANARY";
const inputText = "PRIVACY-DIAGNOSTIC-INPUT-CANARY";
const urlSecret = "PRIVACY-DIAGNOSTIC-TOKEN-CANARY";
const example = createServer((req, res) => {
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  if (req.url === "/empty")
    return res.end("<!doctype html><title>Empty fixture</title>");
  res.end(
    `<!doctype html><title>${title}</title><h1>${pageText}</h1><button>${inputText}</button>`,
  );
});
example.listen(0, "127.0.0.1");
await once(example, "listening");
const site = "http://127.0.0.1:" + example.address().port;
const address = site + route + "?key=" + urlSecret;

function deferred() {
  let wake;
  const signal = new Promise((resolve) => (wake = resolve));
  return { signal, wake };
}
async function until(check, label) {
  for (let i = 0; i < 300; i++) {
    const state = await check();
    if (state) return state;
    await new Promise((resolve) => setTimeout(resolve, 30));
  }
  throw Error("Timed out waiting for " + label);
}

async function run(enabled) {
  const cases = new Map(
    [
      "shown",
      "pane closed",
      "window minimized",
      "window hidden",
      "restored",
      "empty DOM",
      "no tab",
    ].map((name) => [
      name,
      { entered: deferred(), proceed: deferred(), outcome: undefined },
    ]),
  );
  const f = await newFixture({
    async scriptTurn({ user, msgs, emit, toolReply }) {
      const name = user.replace(inputText + " ", "");
      const test = cases.get(name);
      if (!test || !user.startsWith(inputText + " ")) return false;
      if (toolReply) {
        test.outcome = JSON.parse(msgs.at(-1).content);
        emit({ content: "Synthetic diagnostic complete: " + name }, "stop");
      } else {
        test.entered.wake();
        await test.proceed.signal;
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "privacy-diagnostic-call",
                type: "function",
                function: {
                  name: "browser_control",
                  arguments: '{"action":"observe"}',
                },
              },
            ],
          },
          "tool_calls",
        );
      }
      return true;
    },
  });
  let app;
  let terminal;
  const lines = [];
  try {
    app = await _electron.launch({
      executablePath: createRequire(import.meta.url)("electron"),
      args: [
        appPath,
        "--user-data-dir=" + f.userData,
        ...(enabled ? ["--cba-browser-preview-diagnostics"] : []),
      ],
      cwd: f.repo,
      env: f.env,
    });
    terminal = createInterface({ input: app.process().stdout });
    terminal.on("line", (line) => {
      if (line.startsWith(prefix)) lines.push(line.slice(prefix.length));
    });
    const page = await app.firstWindow();
    page.setDefaultTimeout(15000);
    await app.evaluate(
      ({ app, dialog, BrowserWindow }, data) => {
        assertProfile();
        BrowserWindow.getAllWindows()[0].setContentSize(1320, 840);
        dialog.showOpenDialog = async () => ({
          canceled: false,
          filePaths: [data.repo],
        });
        function assertProfile() {
          if (app.getPath("userData") !== data.profile)
            throw Error("Not isolated");
        }
      },
      { profile: f.userData, repo: f.repo },
    );
    const by = (name) => page.getByTestId(name);
    const panel = by("right-workspace");
    const visible = () =>
      app.evaluate(({ BrowserWindow }) => {
        const w = BrowserWindow.getAllWindows()[0];
        return {
          shown: w.isVisible(),
          minimized: w.isMinimized(),
          guest: w.contentView.children.some(
            (v) =>
              v.webContents &&
              v.webContents !== w.webContents &&
              v.getVisible(),
          ),
        };
      });
    const task = async (name, whileHeld = () => {}) => {
      await by("composer-input").fill(inputText + " " + name);
      await by("send").click();
      const test = cases.get(name);
      await until(
        () =>
          Promise.race([
            test.entered.signal.then(() => true),
            new Promise((r) => setTimeout(() => r(false), 80)),
          ]),
        "model enter " + name,
      );
      await whileHeld();
      test.proceed.wake();
      const result = await until(() => test.outcome, name);
      assert(
        !("diagnostic" in result) &&
          !("surface" in result) &&
          !("dom" in result),
      );
      await page
        .getByText("Synthetic diagnostic complete: " + name, { exact: true })
        .waitFor({ state: "attached" });
      if (name === "empty DOM") {
        assert.equal(result.status, "observed");
        assert.deepEqual(result.visible, []);
        assert.deepEqual(result.controls, []);
      } else if (name !== "no tab") {
        assert.equal(result.status, "observed");
        assert(
          result.visible.includes(pageText),
          "same fixture page still readable: " + name,
        );
      } else assert.equal(result.status, "no_eligible_tab");
      return result;
    };
    await by("project-open").click();
    await page
      .locator(".nav-project-row[aria-current=true]")
      .filter({ hasText: path.basename(f.repo) })
      .waitFor();
    await by("composer-input").fill("Create synthetic QA conversation");
    await by("send").click();
    await page.getByText(receipt, { exact: true }).waitFor();
    await by("right-workspace-toggle").click();
    await panel.getByRole("button", { name: "浏览器", exact: true }).click();
    const field = by("browser-preview-address").filter({ visible: true });
    await field.fill(address);
    await field.press("Enter");
    await until(() => visible().then((v) => v.guest), "presented native guest");
    await task("shown");
    await app.evaluate(async ({ BrowserWindow }, original) => {
      const window = BrowserWindow.getAllWindows()[0];
      const guest = window.contentView.children.find(
        (v) => v.webContents?.getURL() === original,
      )?.webContents;
      if (!guest) throw Error("No fixture Guest");
      await guest.executeJavaScript(
        'location.hash = "PRIVACY-DIAGNOSTIC-HASH-CANARY"',
      );
    }, address);
    await panel.getByRole("button", { name: "关闭右侧工作区" }).click();
    await until(
      () => visible().then((v) => !v.guest),
      "withdrawn native guest",
    );
    await task("pane closed");
    await by("right-workspace-toggle").click();
    await until(
      () => visible().then((v) => v.guest),
      "presented native guest again",
    );
    await task("window hidden", async () => {
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].hide(),
      );
      await until(
        () => visible().then((v) => !v.shown && !v.minimized),
        "actual native hide",
      );
    });
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].showInactive(),
    );
    await until(
      () => visible().then((v) => v.shown && v.guest),
      "actual native show",
    );
    await task("window minimized", async () => {
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].minimize(),
      );
      await until(
        () => visible().then((v) => v.minimized),
        "actual native minimize",
      );
    });
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].restore(),
    );
    await until(
      () => visible().then((v) => v.shown && !v.minimized),
      "actual native restore",
    );
    await task("restored");
    await field.fill(site + "/empty");
    await field.press("Enter");
    await until(
      () =>
        app.evaluate(({ BrowserWindow }, url) => {
          const w = BrowserWindow.getAllWindows()[0];
          return w.contentView.children.some(
            (v) =>
              v.webContents?.getURL() === url && !v.webContents.isLoading(),
          );
        }, site + "/empty"),
      "new empty document loaded",
    );
    await task("empty DOM");
    await panel.getByRole("button", { name: "关闭此标签页: 浏览器 1" }).click();
    await task("no tab");
  } finally {
    for (const test of cases.values()) test.proceed.wake();
    await app?.close();
    terminal?.close();
    await f.clean();
  }
  if (!enabled) {
    assert.deepEqual(
      lines,
      [],
      "default launch must emit no browser diagnostic lines",
    );
    console.log(
      "PASS switch off: no diagnostic records and real observe outcomes unchanged",
    );
    return;
  }
  assert(lines.length > 0, "opt-in browser diagnostic stream missing");
  const records = lines.map(JSON.parse);
  const observed = records.filter((r) => r.event === "observe");
  assert.deepEqual(
    observed.map((r) => r.status),
    [
      "observed",
      "observed",
      "observed",
      "observed",
      "observed",
      "observed",
      "no_eligible_tab",
    ],
  );
  const [shown, pane, hidden, minimized, restored, empty, absent] = observed;
  assert(shown.surface.presented && shown.surface.viewVisible);
  assert.equal(pane.surface.presented, false);
  assert.equal(pane.surface.viewVisible, false);
  assert.equal(minimized.surface.minimized, true);
  assert.equal(hidden.surface.windowVisible, false);
  assert.equal(hidden.surface.minimized, false);
  assert(restored.surface.presented && restored.surface.viewVisible);
  assert.equal(absent.surface, undefined);
  assert.equal(empty.surface.tab, shown.surface.tab);
  assert.equal(empty.surface.guest, shown.surface.guest);
  assert.notEqual(empty.surface.document, shown.surface.document);
  assert.equal(empty.visible, 0);
  assert.equal(empty.controls, 0);
  assert.equal(empty.dom.visited, 0);
  for (const row of observed.slice(0, 5)) {
    assert.equal(row.surface.tab, shown.surface.tab);
    assert.equal(row.surface.guest, shown.surface.guest);
    assert.equal(row.surface.document, shown.surface.document);
    assert.equal(row.surface.attached, true);
    assert(row.visible > 0 && row.controls > 0);
    assert(row.dom.width > 0 && row.dom.height > 0 && row.dom.visited > 0);
  }
  // Electron does not necessarily emit hide/show on Mac. Assert its actual
  // isVisible state at observe instead, and require emitted minimize/restore.
  for (const event of ["minimize", "restore"])
    assert(
      records.some((r) => r.event === "window" && r.transition === event),
      event,
    );
  for (const event of [
    "tab_opened",
    "guest_attached",
    "document_started",
    "same_document",
    "guest_detached",
    "tab_closed",
  ])
    assert(
      records.some((r) => r.event === event),
      event,
    );
  const detached = records.find((r) => r.event === "guest_detached");
  assert.equal(detached.surface.guest, shown.surface.guest);
  assert.equal(detached.surface.attached, false);
  const output = lines.join("\n");
  for (const secret of [
    pageText,
    title,
    route,
    inputText,
    urlSecret,
    "PRIVACY-DIAGNOSTIC-HASH-CANARY",
    site,
    "127.0.0.1",
    f.repo,
    f.userData,
  ])
    assert(
      !output.includes(secret),
      "diagnostic stream leaked a synthetic input",
    );
  if (process.env.CBA_RENDERER_OUTPUT)
    await writeFile(
      path.join(process.env.CBA_RENDERER_OUTPUT, "diagnostic-on.jsonl"),
      output + "\n",
    );
  console.log(
    "PASS switch on: native shown/pane closed/minimized/hidden/restored then no tab, with identical readback, lifecycle and sanitized diagnostic rows",
  );
}

try {
  await run(false);
  await run(true);
} finally {
  example.closeAllConnections();
  await new Promise((resolve) => example.close(resolve));
}
