// Actual Electron + matching Rust and an isolated text-only model.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const hits = new Map();
let breakRefresh = false,
  armStop = false,
  releaseStop;
const stopGate = new Promise((r) => {
  releaseStop = r;
});
let stopArrived;
const refreshEntered = new Promise((r) => {
  stopArrived = r;
});
const guest = createServer(async (req, res) => {
  const key = req.method + " " + req.url;
  const n = (hits.get(key) ?? 0) + 1;
  hits.set(key, n);
  if (req.url === "/redirect" && n > 1) {
    res.writeHead(302, { Location: "/auth/should-not-be-read" });
    res.end();
    return;
  }
  if (req.url === "/failed" && breakRefresh) {
    req.socket.destroy();
    return;
  }
  if (req.url === "/slow" && armStop) {
    stopArrived();
    await stopGate;
  }
  if (req.url === "/favicon.ico") {
    res.writeHead(404);
    res.end();
    return;
  }
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  if (req.url === "/anchor") {
    res.setHeader("Cache-Control", "no-store");
    res.end(
      `<title>Anchor fixture</title><main><a href="#part">Jump to part</a>
      <div style="height:1200px"></div><section id="part" style="min-height:100vh">
      <h2>At anchor generation ${n}</h2><button>Anchor button ${n}</button></section></main>`,
    );
    return;
  }
  if (req.url === "/widgets") {
    res.end(`<!doctype html><title>Timeline fixture</title>
      <label>Timeline <input type="range" min="0" max="100" step=".5" value="0"></label>
      <label>Camera <select><option value="same">Top</option>
        <option value="same">Side</option><option disabled>Hidden</option></select></label>
      <canvas aria-label="Orbit view" style="display:block;width:240px;height:160px"></canvas>
      <output>Initial settings</output><p id="zoom">Camera is still</p><script>
      const state = () => document.querySelector("output").textContent =
        "Frame " + document.querySelector("input").value + ", View " +
        document.querySelector("select").selectedOptions[0].label;
      document.querySelector("input").addEventListener("input", state);
      document.querySelector("select").addEventListener("change", state);
      document.querySelector("canvas").addEventListener("wheel", e =>
        document.querySelector("#zoom").textContent = "Camera wheel delta " + e.deltaY);
      </script>`);
    return;
  }
  if (req.url === "/disclosure") {
    res.end(`<!doctype html><title>Disclosure fixture</title>
      <details id="report"><summary>Show report details</summary>
        <p>Details body is now visible</p><summary>Second summary</summary></details>
      <summary>Orphan summary</summary>
      <summary role="button">Existing ARIA button</summary>
      <div role="summary">Non-native summary</div>
      <details><summary aria-disabled="true">Disabled summary</summary><p>Disabled content</p></details>
      <details><summary>Delete all records</summary><p>Sensitive content</p></details>`);
    return;
  }
  res.end(
    `<title>Test page</title><main><h1>Generation ${n}</h1><button>Button generation ${n}</button></main>`,
  );
});
await new Promise((r) => guest.listen(0, "127.0.0.1", r));
const origin = `http://127.0.0.1:${guest.address().port}`;
let app, page, failure;
const errors = [],
  cases = new Map();
const add = (name, steps) => (
  cases.set(name, { steps, receipts: [], index: 0 }),
  name
);
const open = (suffix, show = false) => ({
  name: "open_in_clew",
  args: {
    kind: "web",
    url: origin + suffix,
    ...(show ? { presentation: "show" } : {}),
  },
});
const control = (args) => ({ name: "browser_control", args });
const query = { name: "workspace_control", args: { action: "query" } };
const by = (id) => page.getByTestId(id);
async function ready(suffix) {
  for (let n = 0; n < 100; n++) {
    if (
      await app.evaluate(
        ({ webContents }, url) =>
          webContents
            .getAllWebContents()
            .some((w) => w.getURL() === url && !w.isLoading()),
        origin + suffix,
      )
    )
      return;
    await new Promise((r) => setTimeout(r, 20));
  }
  throw Error("Guest not ready: " + suffix);
}
const anchorHistorySize = () =>
  app.evaluate(
    ({ webContents }, url) =>
      webContents
        .getAllWebContents()
        .find((w) => w.getURL() === url)
        ?.navigationHistory.getAllEntries().length,
    origin + "/anchor#part",
  );
const main = add("QA V3 refresh " + origin, [
  open("/first", true),
  async (ctx, r) => {
    assert.equal(r.panel_visible, true);
    await ready("/first");
    ctx.tab = r.tab_id;
    return control({ action: "observe", tab: ctx.tab });
  },
  async (ctx, r) => {
    assert(r.visible.includes("Generation 1"));
    ctx.ref = r.controls[0].reference;
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].setContentSize(715, 840),
    );
    await by("right-workspace").waitFor({ state: "hidden" });
    return query;
  },
  (ctx, r) => {
    assert.equal(r.panel_visible, false);
    assert.equal(r.selected_tab_id, ctx.tab);
    assert.equal(r.tabs.find((t) => t.tab_id === ctx.tab).operable, true);
    return control({ action: "refresh" });
  },
  (ctx, r) => {
    assert.deepEqual(r, {
      status: "refresh_ready",
      tab: ctx.tab,
      started: true,
      observation_required: true,
    });
    return control({ action: "click", reference: ctx.ref });
  },
  (ctx, r) => {
    assert.equal(r.status, "observe_first");
    return control({ action: "list" });
  },
  (ctx, r) => {
    assert(r.tabs.some((t) => t.tab === ctx.tab));
    return control({ action: "observe", tab: ctx.tab });
  },
  async (ctx, r) => {
    assert(r.visible.includes("Generation 2"));
    assert.notEqual(r.controls[0].reference, ctx.ref);
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].setContentSize(1320, 840),
    );
    await by("right-workspace")
      .getByRole("tab", { name: "浏览器 1", exact: true, selected: true })
      .waitFor();
    return control({ action: "click", reference: ctx.ref });
  },
  (_ctx, r) => {
    assert.equal(r.status, "stale_reference");
    return control({ action: "screenshot" });
  },
  (_ctx, r) => assert.equal(r.status, "model_tool_images_unsupported"),
]);
const anchored = add("QA 检查页内定位后刷新能否读取新内容", [
  open("/anchor", true),
  async (ctx, r) => {
    assert.equal(r.panel_visible, true, JSON.stringify(r));
    ctx.tab = r.tab_id;
    await ready("/anchor");
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    const jump = r.controls.find((element) => element.label === "Jump to part");
    assert(jump);
    return control({ action: "click", reference: jump.reference });
  },
  async (ctx) => {
    await ready("/anchor#part");
    assert.equal(
      hits.get("GET /anchor"),
      1,
      "anchor unexpectedly loaded a document",
    );
    ctx.historySize = await anchorHistorySize();
    assert(ctx.historySize > 0);
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert(r.visible.includes("At anchor generation 1"), JSON.stringify(r));
    return control({ action: "refresh" });
  },
  async (ctx, r) => {
    assert.deepEqual(r, {
      status: "refresh_ready",
      tab: ctx.tab,
      started: true,
      observation_required: true,
    });
    assert.equal(hits.get("GET /anchor"), 2, "refresh must cause one real GET");
    await ready("/anchor#part");
    assert(
      (await anchorHistorySize()) <= ctx.historySize + 1,
      "restoring the anchor must not add a second history entry",
    );
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert(r.visible.includes("At anchor generation 2"), JSON.stringify(r));
    assert(r.controls.some((element) => element.label === "Anchor button 2"));
  },
]);
const disclosed = add("QA 确认详细内容能展开与收起", [
  open("/disclosure", true),
  async (ctx, r) => {
    assert.equal(r.panel_visible, true, JSON.stringify(r));
    ctx.tab = r.tab_id;
    await ready("/disclosure");
    return control({ action: "observe", tab: ctx.tab });
  },
  (ctx, r) => {
    assert.equal(r.status, "observed");
    const summary = r.controls.find(
      (entry) => entry.label === "Show report details",
    );
    assert(summary, JSON.stringify(r));
    assert.equal(summary.role, "button");
    assert.equal(
      r.controls.find((entry) => entry.label === "Existing ARIA button")?.role,
      "button",
    );
    assert(!r.visible.includes("Details body is now visible"));
    assert(
      !r.controls.some((entry) =>
        [
          "Orphan summary",
          "Non-native summary",
          "Disabled summary",
          "Delete all records",
        ].includes(entry.label),
      ),
    );
    ctx.firstReference = summary.reference;
    return control({ action: "click", reference: summary.reference });
  },
  (ctx, r) => {
    assert.equal(r.status, "action_issued");
    return control({ action: "observe", tab: ctx.tab });
  },
  (ctx, r) => {
    assert(
      r.visible.includes("Details body is now visible"),
      JSON.stringify(r),
    );
    const summary = r.controls.find(
      (entry) => entry.label === "Show report details",
    );
    assert(summary);
    assert.notEqual(summary.reference, ctx.firstReference);
    assert(!r.controls.some((entry) => entry.label === "Second summary"));
    ctx.secondReference = summary.reference;
    return control({ action: "click", reference: ctx.firstReference });
  },
  (ctx, r) => {
    assert.equal(r.status, "stale_reference");
    return control({ action: "click", reference: ctx.secondReference });
  },
  (ctx, r) => {
    assert.equal(r.status, "action_issued");
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert(r.controls.some((entry) => entry.label === "Show report details"));
    assert(!r.visible.includes("Details body is now visible"));
  },
]);
const widgets = add("QA 让时间轴到 25.5，查看侧视状态", [
  open("/widgets"), // operation capability is independent of presentation
  async (ctx, r) => {
    await ready("/widgets");
    ctx.tab = r.tab_id;
    return control({ action: "observe", tab: ctx.tab });
  },
  (ctx, r) => {
    const slider = r.controls.find((item) => item.role === "slider");
    const select = r.controls.find((item) => item.role === "combobox");
    assert.deepEqual(slider.range, { value: 0, min: 0, max: 100, step: 0.5 });
    assert.deepEqual(
      select.options.map(({ index, label }) => [index, label]),
      [
        [0, "Top"],
        [1, "Side"],
      ],
    );
    ctx.slider = slider.reference;
    return control({
      action: "set_range",
      reference: slider.reference,
      value: 25.3,
    });
  },
  (ctx, r) => {
    assert.equal(r.status, "invalid_range_value");
    return control({ action: "set_range", reference: ctx.slider, value: 25.5 });
  },
  (ctx, r) => {
    assert.equal(r.status, "action_issued");
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert.equal(
      r.controls.find((item) => item.role === "slider").range.value,
      25.5,
    );
    assert(r.visible.includes("Frame 25.5, View Top"));
    const select = r.controls.find((item) => item.role === "combobox");
    return control({
      action: "select_option",
      reference: select.reference,
      index: 1,
    });
  },
  (ctx, r) => {
    assert.equal(r.status, "action_issued");
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert(r.visible.includes("Frame 25.5, View Side"));
    assert.equal(
      r.controls.find((item) => item.role === "combobox").options[1].selected,
      true,
    );
    const canvas = r.controls.find((item) => item.role === "canvas");
    return control({
      action: "canvas_wheel",
      reference: canvas.reference,
      x: 0.25,
      y: 0.25,
      delta_y: -36,
    });
  },
  (ctx, r) => {
    assert.equal(r.status, "action_issued");
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => assert(r.visible.includes("Camera wheel delta -36")),
]);
const failed = add("QA V3 fail " + origin, [
  open("/failed"),
  async (ctx, r) => {
    await ready("/failed");
    ctx.tab = r.tab_id;
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert.equal(r.status, "observed");
    breakRefresh = true;
    return control({ action: "refresh" });
  },
  (ctx, r) => {
    assert.equal(r.status, "refresh_failed");
    assert.equal(r.started, true);
    assert.equal(r.tab, ctx.tab);
    return query;
  },
  (ctx, r) => {
    const tab = r.tabs.find((t) => t.tab_id === ctx.tab);
    assert.equal(tab.content_state, "failed");
    assert.equal(tab.operable, false);
  },
]);
const redirected = add(
  "QA V3 rejects a refresh redirect to sensitive path " + origin,
  [
    open("/redirect"),
    async (ctx, r) => {
      await ready("/redirect");
      ctx.tab = r.tab_id;
      return control({ action: "observe", tab: ctx.tab });
    },
    (_ctx, r) => {
      assert.equal(r.status, "observed");
      return control({ action: "refresh" });
    },
    (_ctx, r) => {
      assert.equal(r.status, "refresh_failed");
      assert.equal(r.started, true);
      assert.equal(hits.get("GET /auth/should-not-be-read"), undefined);
    },
  ],
);
const stopped = add("QA V3 stop " + origin, [
  open("/slow", true),
  async (ctx, r) => {
    await ready("/slow");
    ctx.tab = r.tab_id;
    return control({ action: "observe", tab: ctx.tab });
  },
  (_ctx, r) => {
    assert.equal(r.status, "observed");
    armStop = true;
    return control({ action: "refresh" });
  },
  (_ctx, r) => {
    assert.equal(r.status, "action_outcome_unknown");
    assert.equal(r.started, true);
    return control({ action: "list" });
  },
  (_ctx, r) => assert.equal(r.status, "browser_stopped"),
]);
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const ctx = cases.get(user);
    if (!ctx) return false;
    try {
      const browser = body.tools.find(
        (t) => t.function?.name === "browser_control",
      ).function;
      assert(browser.parameters.properties.action.enum.includes("refresh"));
      assert(browser.parameters.properties.action.enum.includes("set_range"));
      assert(
        browser.parameters.properties.action.enum.includes("select_option"),
      );
      assert(!browser.parameters.properties.action.enum.includes("screenshot"));
      if (toolReply) {
        const r = JSON.parse(msgs.at(-1).content);
        ctx.receipts.push(r);
        console.log(`RECEIPT ${user} ${JSON.stringify(r)}`);
      }
      const step = ctx.steps[ctx.index++];
      const call =
        typeof step === "function"
          ? await step(ctx, ctx.receipts.at(-1))
          : step;
      if (call)
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "v3-" + ctx.index,
                type: "function",
                function: {
                  name: call.name,
                  arguments: JSON.stringify(call.args),
                },
              },
            ],
          },
          "tool_calls",
        );
      else emit({ content: `Completed ${user}` }, "stop");
    } catch (e) {
      failure = e;
      console.error(e);
      emit({ content: `Completed ${user}` }, "stop");
    }
    return true;
  },
});
try {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("Not isolated");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1320, 840);
      win.showInactive();
      if (f.foreground) win.isFocused = () => true;
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        canceled: false,
      });
    },
    {
      userData: f.userData,
      repo: f.repo,
      foreground: process.env.CLEW_QA_CONTROL_FOREGROUND === "1",
    },
  );
  await by("project-open").waitFor();
  if (process.env.CLEW_QA_CONTROL_FOREGROUND === "1")
    await page.evaluate(() =>
      Object.defineProperty(document, "hasFocus", { value: () => true }),
    );
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  const begin = async (name) => {
    await by("composer-input").fill(name);
    await by("send").click();
  };
  const finish = async (name) => {
    await page.getByText(`Completed ${name}`, { exact: true }).waitFor();
    if (failure) throw failure;
    console.log("PASS", name);
  };
  await begin(main);
  await finish(main);
  assert.equal(hits.get("GET /first"), 2);
  await begin(anchored);
  await finish(anchored);
  await begin(disclosed);
  await finish(disclosed);
  await begin(widgets);
  await finish(widgets);
  await begin(failed);
  await finish(failed);
  await begin(redirected);
  await finish(redirected);
  await begin(stopped);
  await Promise.race([
    refreshEntered,
    new Promise((_, reject) => {
      setTimeout(
        () => reject(Error("Refresh did not reach held HTTP response")),
        12000,
      ).unref();
    }),
  ]);
  await by("browser-control-stop").filter({ visible: true }).first().click();
  releaseStop();
  await finish(stopped);
  assert.equal(hits.get("GET /slow"), 2);
  assert.equal([...hits.keys()].filter((k) => k.startsWith("POST ")).length, 0);
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log("PASS real refresh, failure, stop and incompatible model gate");
} finally {
  releaseStop();
  if (app) await app.close();
  await f.clean();
  guest.closeAllConnections?.();
  await new Promise((r) => guest.close(r));
}
