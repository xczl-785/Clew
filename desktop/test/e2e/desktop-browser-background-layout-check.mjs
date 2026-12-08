// Real Electron, bundled Rust and one disposable loopback site. The optional
// collapsed-size run substitutes only the minimized owner's client-size
// report; Chromium layout and the tool path remain real.
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const simulated = process.argv.includes("--collapsed-client-size");
const hide = process.argv.includes("--hide");
const prompt = "检查这个项目的标题和确认按钮。";
const title = "Background layout ready";
const label = "Confirm example";
let hits = 0;
const server = createServer((req, res) => {
  if (req.url !== "/review") return res.writeHead(404).end();
  assert.equal(req.method, "GET");
  hits++;
  res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
  res.end(
    "<!doctype html><title>Layout check</title><style>body{margin:24px}h1{font-size:20px}</style>" +
      "<main><h1>" +
      title +
      '</h1><button type="button">' +
      label +
      "</button></main>",
  );
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const url = `http://127.0.0.1:${server.address().port}/review`;

async function until(check, name) {
  for (let tries = 0; tries < 250; tries++) {
    const result = await check();
    if (result) return result;
    await new Promise((r) => setTimeout(r, 30));
  }
  throw Error("Timed out: " + name);
}
let app, fixture, observed, repeated, afterRestore, tab, windowSize;
let step = 0;
const states = [];
let beginOpen;
const mayOpen = new Promise((resolve) => (beginOpen = resolve));
const appPath = fileURLToPath(new URL("../..", import.meta.url));
const surface = () =>
  app.evaluate(({ BrowserWindow }, url) => {
    const win = BrowserWindow.getAllWindows()[0];
    const view = win.contentView.children.find(
      (v) => v.webContents?.getURL() === url,
    );
    return {
      minimized: win.isMinimized(),
      windowVisible: win.isVisible(),
      focused: win.isFocused(),
      bounds: view?.getBounds(),
      guest: view?.webContents.id,
      visible: view?.getVisible(),
    };
  }, url);
try {
  fixture = await newFixture({
    async scriptTurn({ user, msgs, toolReply, emit }) {
      if (user !== prompt) return false;
      const current = toolReply ? JSON.parse(msgs.at(-1).content) : undefined;
      const call = (name, args) => {
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "background-layout-" + step,
                type: "function",
                function: { name, arguments: JSON.stringify(args) },
              },
            ],
          },
          "tool_calls",
        );
        return true;
      };
      const observe = () => call("browser_control", { action: "observe", tab });
      switch (++step) {
        case 1:
          await mayOpen;
          return call("open_in_clew", { kind: "web", url });
        case 2:
          assert.equal(current.status, "opened", JSON.stringify(current));
          assert.equal(current.reused, false);
          assert.equal(current.panel_visible, false);
          tab = current.tab_id;
          // Wait for navigation without reading or sizing the DOM ourselves.
          // 'query' exposes the actual ready fact from the normal host path.
          return call("workspace_control", { action: "query" });
        case 3:
          assert.equal(current.panel_visible, false);
          await until(
            () =>
              app.evaluate(
                ({ webContents }, expected) =>
                  webContents
                    .getAllWebContents()
                    .some((wc) => wc.getURL() === expected && !wc.isLoading()),
                url,
              ),
            "new hidden Guest loaded",
          );
          return observe();
        case 4:
          observed = current;
          states.push(await surface());
          return observe();
        case 5:
          repeated = current;
          states.push(await surface());
          await app.evaluate(({ BrowserWindow }, hidden) => {
            const win = BrowserWindow.getAllWindows()[0];
            if (hidden) win.showInactive();
            else win.restore();
          }, hide);
          await until(async () => {
            const state = await surface();
            return state.windowVisible && !state.minimized;
          }, "native restore");
          return call("workspace_control", { action: "activate", tab_id: tab });
        case 6:
          assert.equal(current.status, "activated", JSON.stringify(current));
          assert.equal(current.panel_visible, true);
          assert.equal(current.tab_id, tab);
          await until(
            async () => (await surface()).visible,
            "native Guest presented",
          );
          states.push(await surface());
          return observe();
        case 7:
          afterRestore = current;
          emit(
            { content: "Synthetic background layout check complete." },
            "stop",
          );
          return true;
        default:
          throw Error("Unexpected fixture step " + step);
      }
    },
  });
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [appPath, "--user-data-dir=" + fixture.userData],
    cwd: fixture.repo,
    env: fixture.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  await app.evaluate(
    ({ app, dialog, BrowserWindow }, { repo, userData }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
      const window = BrowserWindow.getAllWindows()[0];
      window.setContentSize(1320, 840);
      window.showInactive();
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [repo],
      });
    },
    { repo: fixture.repo, userData: fixture.userData },
  );
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await page
    .locator(".nav-project-row[aria-current=true]")
    .filter({ hasText: path.basename(fixture.repo) })
    .waitFor();
  await by("composer-input").fill("Create a synthetic project conversation.");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await by("composer-input").fill(prompt);
  await by("send").click();
  await until(() => step === 1, "model waiting before opening");
  await app.evaluate(({ BrowserWindow }, simulate) => {
    const w = BrowserWindow.getAllWindows()[0];
    if (!w.isVisible()) throw Error("The isolated owner was not shown");
    if (simulate) {
      const read = w.getContentSize.bind(w);
      w.getContentSize = () =>
        w.isMinimized() || !w.isVisible() ? [0, 0] : read();
      w.qaNativeContentSize = read;
    }
    w.hide();
  }, simulated);
  if (!hide) {
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].showInactive(),
    );
    await until(
      async () => (await surface()).windowVisible,
      "native owner shown before minimizing",
    );
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].minimize(),
    );
  }
  await until(async () => {
    const state = await surface();
    return hide ? !state.windowVisible && !state.minimized : state.minimized;
  }, "native owner hidden before opening");
  windowSize = await app.evaluate(({ BrowserWindow }) => {
    const w = BrowserWindow.getAllWindows()[0];
    return {
      native: (w.qaNativeContentSize ?? (() => w.getContentSize()))(),
      used: w.getContentSize(),
    };
  });
  beginOpen();
  await until(
    () => afterRestore,
    "full tool exchange (" + (simulated ? "collapsed" : "native") + ")",
  );
  await page
    .getByText("Synthetic background layout check complete.", { exact: true })
    .waitFor()
    .catch((error) => {
      throw Error(
        JSON.stringify({
          step,
          windowSize,
          states,
          fixtureErrors: fixture.errors,
          observed,
          repeated,
          afterRestore,
        }),
        { cause: error },
      );
    });
  assert.deepEqual(fixture.errors, []);
  const facts = (r) => [r.status, r.visible.length, r.controls.length];
  console.log(
    JSON.stringify({
      simulated,
      hide,
      windowSize,
      states,
      observations: [observed, repeated, afterRestore].map(facts),
      hits,
    }),
  );
  assert.equal(hits, 1, "no refresh or replacement Guest");
  assert(
    states
      .slice(0, 2)
      .every((s) => (hide ? !s.windowVisible && !s.minimized : s.minimized)),
  );
  assert(!states[0].focused && !states[1].focused);
  assert(!states[0].visible && !states[1].visible && states[2].visible);
  assert(
    states[0].guest > 0 && states.every((s) => s.guest === states[0].guest),
  );
  for (const result of [observed, repeated, afterRestore]) {
    assert.equal(result.status, "observed");
    assert(result.visible.includes(title), "hidden Guest has readable text");
    assert(result.controls.some((element) => element.label === label));
  }
  await by("right-workspace")
    .getByRole("tab", { name: "浏览器 1", selected: true })
    .waitFor();
} finally {
  beginOpen();
  await app?.close();
  await fixture?.clean();
  server.closeAllConnections();
  await new Promise((r) => server.close(r));
}
