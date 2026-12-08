// Actual Electron and matching Rust, with a scripted local model and disposable Git.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { beforeText, newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const local = "Improve my preview and verify it";
const research = "Compare two public reference pages, then update the note";
const retry = "你再试试。又更新了";
const lostRoute = "A chat with no valid browser route";
const localText = "Preview update verified on the actual page.";
const researchText =
  "The namespace overview and the protocol registry are distinct.";
const docs = ["https://www.iana.org/domains", "https://www.iana.org/protocols"];
const prefix = "Finished workflow: ";
let lostRouteChecked = false;
const states = new Map();
const delayed = new Map();
const wait = (key) => new Promise((res) => delayed.set(key, res));
const delay = (ms) => new Promise((res) => setTimeout(res, ms));
async function until(predicate, label) {
  for (let n = 0; n < 240; n++) {
    if (await predicate()) return;
    await delay(35);
  }
  throw Error("Timed out: " + label);
}
const browser = (action, more = {}) => ["browser_control", { action, ...more }];
const open = (url) => ["open_in_clew", { kind: "web", url }];
const patch = (file, before, after) => [
  "apply_patch",
  {
    patch:
      "*** Begin Patch\n*** Update File: " +
      file +
      "\n@@\n-" +
      before +
      "\n+" +
      after +
      "\n*** End Patch",
  },
];
function result(p, step, status) {
  const value = p.outcomes[step];
  assert.equal(value?.status, status, JSON.stringify(value));
  return value;
}
function backgroundOpen(p, step) {
  const value = result(p, step, "opened");
  assert.equal(value.panel_visible, false);
  assert(typeof value.tab_id === "string" && value.tab_id);
  assert(
    value.tabs.some(
      (tab) => tab.tab_id === value.tab_id && tab.kind === "browser",
    ),
  );
  return value;
}
const readTab = (ctx, step) =>
  browser("observe", { tab: result(ctx, step, "opened").tab_id });
const applySample = (ctx, step) => {
  const button = result(ctx, step, "observed").controls.find(
    ({ label }) => label === "Apply sample",
  );
  assert(button);
  return browser("click", { reference: button.reference });
};
const localSteps = [
  () => patch("review.txt", beforeText.trim(), localText),
  () => open(localURL),
  async (ctx) => {
    backgroundOpen(ctx, 1);
    await wait("local-page-launched");
    return readTab(ctx, 1);
  },
  (ctx) => applySample(ctx, 2),
  (ctx) => readTab(ctx, 1),
  () => browser("refresh"),
  () => open(settingsURL),
  async (ctx) => {
    backgroundOpen(ctx, 6);
    await wait("docs-settings-launched");
    return readTab(ctx, 6);
  },
  (ctx) => applySample(ctx, 7),
  (ctx) => readTab(ctx, 6),
  () => open(localURL + "&token=fixture"),
  () => open("https://192.168.1.6/docs/settings"),
];
const publicSteps = [
  () => open(docs[0]),
  async (ctx) => {
    backgroundOpen(ctx, 0);
    await wait("public-0");
    return browser("list");
  },
  (ctx) => browser("observe", { tab: result(ctx, 1, "listed").tabs[0].tab }),
  () => open(docs[1]),
  async (ctx) => {
    backgroundOpen(ctx, 3);
    await wait("public-1");
    return browser("list");
  },
  (ctx) => {
    const previous = new Set(result(ctx, 1, "listed").tabs.map((t) => t.tab));
    const next = result(ctx, 4, "listed").tabs.filter(
      (t) => !previous.has(t.tab),
    );
    assert.equal(next.length, 1);
    return browser("observe", { tab: next[0].tab });
  },
  () => patch("review.txt", localText, researchText),
];
let localURL, settingsURL;
const fixture = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    if (user === lostRoute) {
      const names = (body.tools ?? []).map((t) => t.function?.name);
      assert(names.includes("read_file"));
      assert(
        !["browser_control", "workspace_control", "open_in_clew"].some((tool) =>
          names.includes(tool),
        ),
      );
      lostRouteChecked = true;
      emit({ content: prefix + user }, "stop");
      return true;
    }
    const steps =
      user === local
        ? localSteps
        : user === research
          ? publicSteps
          : user === retry
            ? [() => browser("list")]
            : undefined;
    if (!steps) return false;
    assert(
      (body.tools ?? []).some((t) => t.function?.name === "browser_control"),
    );
    let ctx = states.get(user);
    if (!ctx) {
      ctx = { outcomes: [] };
      states.set(user, ctx);
    }
    if (toolReply) {
      try {
        ctx.outcomes.push(JSON.parse(msgs.at(-1).content));
      } catch {
        ctx.outcomes.push(msgs.at(-1).content);
      }
    }
    const at = ctx.outcomes.length;
    if (!steps[at]) {
      emit({ content: prefix + user }, "stop");
      return true;
    }
    const [name, args] = await steps[at](ctx);
    emit(
      {
        tool_calls: [
          {
            index: 0,
            id: "browser-workflow-" + at,
            type: "function",
            function: { name, arguments: JSON.stringify(args) },
          },
        ],
      },
      "tool_calls",
    );
    return true;
  },
});
const fixtureFile = path.join(fixture.repo, "review.txt");
const localHits = [];
const localServer = createServer(async (req, res) => {
  localHits.push(req.url);
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  const value = await readFile(fixtureFile, "utf8");
  res.end(
    `<!doctype html><meta charset="utf-8"><title>Local development preview</title>
      <main><h1>Current test page</h1><p>${value.trim()}</p><p>${req.url}</p>
      <button type="button" onclick="document.querySelector('output').textContent='Changes applied'">Apply sample</button>
      <output>Awaiting input</output></main>`,
  );
});
await new Promise((res) => localServer.listen(0, "127.0.0.1", res));
const localOrigin = "http://127.0.0.1:" + localServer.address().port;
localURL = localOrigin + "/preview?theme=dark";
settingsURL = localOrigin + "/docs/settings";
const question = local;
let app, view;
const by = (label) => view.getByTestId(label);
const begin = async (text) => {
  await by("composer-input").fill(text);
  await by("send").click();
};
const complete = (text) =>
  view.getByText(prefix + text, { exact: true }).waitFor();
const pageLoaded = async (url, gate) => {
  await until(
    async () =>
      app.evaluate(({ webContents }, wanted) => {
        // A background Guest renders but is deliberately not attached to
        // the displayed workbench. The exact fixture URL identifies it.
        return webContents
          .getAllWebContents()
          .some((guest) => guest.getURL() === wanted && !guest.isLoading());
      }, url),
    gate,
  );
  await until(() => delayed.has(gate), "provider readback gate " + gate);
  delayed.get(gate)();
  delayed.delete(gate);
};
async function launch() {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [desktop, "--user-data-dir=" + fixture.userData],
    env: fixture.env,
    cwd: fixture.repo,
  });
  view = await app.firstWindow();
  view.setDefaultTimeout(12000);
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, identity) => {
      if (app.getPath("userData") !== identity.userData)
        throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].setContentSize(1320, 840);
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [identity.repo],
        canceled: false,
      });
    },
    { userData: fixture.userData, repo: fixture.repo },
  );
}
try {
  await launch();
  await by("project-open").click();
  await begin(question);
  await by("approve-once").click(); // Existing code-edit approval; not a browser permission.
  await pageLoaded(localURL, "local-page-launched");
  await pageLoaded(settingsURL, "docs-settings-launched");
  await complete(question);
  const ctx = states.get(question);
  for (const [before, click, after, route] of [
    [2, 3, 4, "/preview?theme=dark"],
    [7, 8, 9, "/docs/settings"],
  ]) {
    const prior = result(ctx, before, "observed");
    assert(prior.visible.includes(localText) && prior.visible.includes(route));
    result(ctx, click, "action_issued");
    assert(result(ctx, after, "observed").visible.includes("Changes applied"));
    assert.equal(localHits.filter((hit) => hit === route).length, 1);
  }
  assert.equal(result(ctx, 5, "refresh_ineligible").started, false);
  for (const index of [10, 11]) {
    const rejected = result(ctx, index, "not_displayed");
    assert.equal(rejected.code, "browser_target_blocked");
    assert.equal(rejected.reason, "address_policy");
  }
  assert(!localHits.some((hit) => hit.includes("token=")));
  assert.equal((await readFile(fixtureFile, "utf8")).trim(), localText);
  console.log(
    "PASS real approved edit -> both ordinary URL shapes open and accept ordinary clicks without user naming them; unsupported refresh, sensitive query and LAN refuse",
  );

  if (process.env.CLEW_RENDERER_OUTPUT) {
    // UX evidence is captured from the actual selected native child, not
    // the renderer's placeholder. This is QA-only and doesn't call the
    // Agent screenshot action.
    const out = process.env.CLEW_RENDERER_OUTPUT;
    assert(path.isAbsolute(out));
    await mkdir(out, { recursive: true });
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].showInactive(),
    );
    try {
      if (await by("right-workspace-toggle").isVisible())
        await by("right-workspace-toggle").click();
      for (const [index, url, name] of [
        [1, localURL, "local-query"],
        [2, settingsURL, "local-docs-settings"],
      ]) {
        await by("right-workspace")
          .getByRole("tab", {
            name: "浏览器 " + index,
            exact: true,
          })
          .click();
        let png;
        await until(async () => {
          png = await app.evaluate(async ({ BrowserWindow }, target) => {
            const w = BrowserWindow.getAllWindows()[0];
            if (!w.isVisible() || w.isMinimized()) return;
            const guest = w.contentView.children.find(
              (v) => v.webContents?.getURL() === target && v.getVisible(),
            );
            if (!guest || guest.webContents.isLoading()) return;
            const image = await guest.webContents
              .capturePage()
              .catch(() => null);
            if (image && !image.isEmpty())
              return image.toPNG().toString("base64");
          }, url);
          return !!png;
        }, "presented native preview " + name);
        await writeFile(
          path.join(out, name + ".png"),
          Buffer.from(png, "base64"),
        );
      }
      console.log(
        "PASS both pages are actually presented in the right workspace; native UX images saved",
      );
    } finally {
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].hide(),
      );
    }
  }

  if (process.env.CLEW_QA_PUBLIC_HTTPS === "1") {
    await by("new-thread").first().click();
    await begin(research);
    await pageLoaded(docs[0], "public-0");
    await pageLoaded(docs[1], "public-1");
    await by("approve-once").click();
    await complete(research);
    const first = JSON.stringify(result(states.get(research), 2, "observed"));
    const second = JSON.stringify(result(states.get(research), 5, "observed"));
    assert.match(first, /Domain Name|DNS Root Zone/i);
    assert.match(second, /Protocol Registr/i);
    assert.equal((await readFile(fixtureFile, "utf8")).trim(), researchText);
    console.log(
      "PASS two public docs opened and observed in one real Desktop task, then actual approved repository edit",
    );
  }

  await app.close();
  app = undefined;
  await launch();
  await view.locator(".thread-row").filter({ hasText: local }).click();
  await complete(question);
  await begin(retry);
  await complete(retry);
  assert.deepEqual(states.get(retry).outcomes[0], {
    status: "listed",
    tabs: [],
  });
  console.log(
    "PASS cold existing-thread continuation declares tool and returns an honest empty list after browser exit",
  );
  // Exercise a lost optional browser scope at the real bridge, not the
  // rendered form. A root chat still runs but no browser can be guessed.
  await view.evaluate(async (text) => {
    const api = window.clew;
    const [project] = await api.projects();
    const writer = await api.openSession(project.id);
    let cleanup;
    try {
      const ended = new Promise((resolve) => {
        cleanup = api.onFrame((notice) => {
          if (
            notice.id === writer.id &&
            notice.frame.kind === "event" &&
            notice.frame.event.type === "turn_result"
          )
            resolve();
        });
      });
      await api.send(
        writer.id,
        text,
        undefined,
        undefined,
        undefined,
        "malformed scope",
      );
      await ended;
    } finally {
      cleanup?.();
      await api.release(writer.id);
    }
  }, lostRoute);
  assert(lostRouteChecked, "real model request inspected, not default fixture");
  console.log(
    "PASS malformed workspace scope has no Desktop tool origin, ordinary chat still completes",
  );
  assert.deepEqual(fixture.errors, []);
} finally {
  for (const finish of delayed.values()) finish();
  if (app) await app.close().catch(() => {});
  localServer.closeAllConnections();
  await new Promise((res) => localServer.close(res));
  await fixture.clean();
}
