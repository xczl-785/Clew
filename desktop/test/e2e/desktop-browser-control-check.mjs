// Real Electron + Rust + synthetic dev pages and model, optionally a neutral public
// website. No credentials or native input automation. Internal fixture probes are QA only.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { beforeText, newFixture, receipt } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const appPath = fileURLToPath(new URL("../..", import.meta.url));
const deferred = () => {
  let release;
  const wait = new Promise((resolve) => {
    release = resolve;
  });
  return { wait, release };
};
const mark = (text) => console.log("PASS", text);
async function until(promise, label) {
  let timer;
  try {
    return await Promise.race([
      promise,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error("Timed out: " + label)), 9500);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

const bind = async (server) => {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return "http://127.0.0.1:" + server.address().port;
};
const close = async (server) => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
};
const redirectStarted = deferred(),
  redirectRelease = deferred();
let unwanted = 0;
const other = createServer((_q, res) => {
  unwanted++;
  res.end("Do not load");
});
const otherOrigin = await bind(other);
const server = createServer(async (req, res) => {
  if (req.url === "/queued-redirect") {
    redirectStarted.release();
    await redirectRelease.wait;
    if (!res.destroyed) {
      res.writeHead(302, { Location: otherOrigin + "/redirect-destination" });
      res.end();
    }
    return;
  }
  res.setHeader(
    "Content-Security-Policy",
    "default-src 'none'; style-src 'self'; script-src 'self'",
  );
  if (req.url === "/app.css") {
    res.setHeader("Content-Type", "text/css");
    return res.end(
      "body{margin:42px;background:white;font:16px sans-serif}main{min-height:1400px}#cover{position:fixed;inset:0;background:#222;z-index:5}button,input{height:30px;margin:4px}a{display:inline-block}span{pointer-events:auto!important}",
    );
  }
  if (req.url === "/app.js") {
    res.setHeader("Content-Type", "text/javascript");
    return res.end(
      `let count=0;
       const readback=document.querySelector("#readback");
       function hook(){document.querySelector("#apply").addEventListener("click",()=>{readback.textContent=location.pathname+" applied "+(++count)})} hook();
       document.querySelector("#name").addEventListener("input",e=>readback.textContent="Typed "+e.target.value);
       document.querySelector("#route").addEventListener("click",()=>{history.pushState({}, "", "#updated");document.querySelector("#heading").textContent="Updated dev view";});
       document.querySelector("#foreign").addEventListener("click",()=>{location.href=${JSON.stringify(otherOrigin + "/outside")};});`,
    );
  }
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(`<!doctype html><meta charset=utf-8><title>Local fixture</title><link rel=stylesheet href=/app.css><main>
    <h1 id=heading>Dev surface</h1><label for=name>Example note</label><input id=name type=text>
    <button id=apply type=button>Apply sample</button><button id=another type=button>Apply sample</button>
    <button id=route type=button>Change local view</button><button id=foreign type=button>Visit second fixture</button><a href="/queued-redirect" id=redirect>Open local redirect</a>
    <form><button id=submit>Send test form</button></form>
    <label for=password>Database password</label><input id=password type=password value="dummy-not-for-model">
    <p hidden>hidden-canary</p><output id=readback>Initial ${req.url}</output></main><script src="/app.js"></script>`);
});
const site = await bind(server);
const cases = new Map();
const add = (label, steps) => {
  const name = "QA control: " + label;
  cases.set(name, {
    steps,
    outcomes: [],
    choices: [],
    calls: 0,
    declared: null,
    declarations: [],
  });
  return name;
};
const pick = (ctx, label, occurrence = 0) =>
  ctx.outcomes
    .findLast((x) => x?.status === "observed")
    ?.controls.filter((c) => c.label === label)[occurrence]?.reference;
const observe = { action: "observe" };
const click = (label, occurrence) => (ctx) => {
  const reference = pick(ctx, label, occurrence);
  assert(
    reference,
    "Fixture target not observed: " +
      label +
      " | " +
      JSON.stringify(ctx.outcomes.at(-1)),
  );
  return { action: "click", reference };
};
const typed = (ctx) => ({
  action: "type",
  reference: pick(ctx, "Example note"),
  text: "fixture 測試",
});
const holdVisible = deferred(),
  pendingVisible = deferred();
const visible = add("visible controls", [
  observe,
  typed,
  observe,
  click("Apply sample"),
  async () => {
    pendingVisible.release();
    await holdVisible.wait;
    return observe;
  },
]);
const gate = [];
function gated(label, after) {
  const wait = deferred(),
    ready = deferred();
  const name = add(label, [
    observe,
    async (ctx) => {
      ready.release();
      await wait.wait;
      return after(ctx);
    },
    observe,
  ]);
  gate.push(wait);
  return { name, ready, wait };
}
const same = gated(
  "same conversation A while B selected",
  click("Apply sample"),
);
const switched = add("switch selected source target without moving user view", [
  { action: "list" },
  (ctx) => ({ action: "observe", tab: ctx.outcomes[0].tabs[0].tab }),
  (ctx) => ({ action: "observe", tab: ctx.outcomes[0].tabs[1].tab }),
  (ctx) => ({
    action: "click",
    reference: ctx.outcomes[1].controls.find((c) => c.label === "Apply sample")
      .reference,
  }),
]);
const foreignThread = gated(
  "another conversation B remains active",
  click("Apply sample"),
);
const newBackgroundReady = deferred();
const newBackgroundStart = deferred();
const newBackgroundFinish = deferred();
gate.push(newBackgroundStart, newBackgroundFinish);
const newBackground = add("first target opened after switching conversations", [
  async () => {
    newBackgroundReady.release();
    await newBackgroundStart.wait;
    return { fixtureOpen: "/first-background" };
  },
  async (ctx) => {
    const result = ctx.outcomes[0];
    assert.equal(result.status, "opened");
    assert.equal(result.reused, false);
    assert.equal(result.panel_visible, false);
    for (let i = 0; i < 250; i++) {
      if ((await views()).some((g) => g.url === site + "/first-background"))
        return { action: "observe", tab: result.tab_id };
      await new Promise((r) => setTimeout(r, 25));
    }
    throw Error("New background Guest did not load");
  },
  click("Apply sample"),
  observe,
  async (ctx) => {
    await newBackgroundFinish.wait;
    return { action: "observe", tab: ctx.outcomes[0].tab_id };
  },
]);
const foreignTarget = add(
  "cannot observe a different conversation's new Guest",
  [
    () => ({
      action: "observe",
      tab: cases.get(newBackground).outcomes[0].tab_id,
    }),
  ],
);
const obscuredByWorkbench = gated(
  "settings and minimize do not stop task",
  () => observe,
);
const stopped = gated(
  "stop prevents action or switching tabs",
  click("Apply sample"),
);
cases
  .get(stopped.name)
  .steps.push((ctx) => ({ action: "observe", tab: ctx.choices[0][1].tab }));

const waitingForApproval = add("browser stop does not answer code approval", [
  observe,
  { fixturePatch: true },
  observe,
]);

const stale = gated("reject stale reference", click("Apply sample"));
const obscured = gated("reject overlay", click("Apply sample"));
const reloaded = gated(
  "reload invalidates DOM refs, not tab",
  click("Apply sample"),
);
cases.get(reloaded.name).steps[2] = (ctx) => ({
  action: "observe",
  tab: ctx.choices[0][0].tab,
});
const closed = gated("close removes grant", click("Apply sample"));
const cross = add("cross origin revoked", [
  observe,
  click("Visit second fixture"),
  observe,
]);
const redirectActionSeen = deferred(),
  redirectNext = deferred();
const redirect = add("cancel while same-origin redirect is pending", [
  observe,
  click("Open local redirect"),
  async () => {
    redirectActionSeen.release();
    await redirectNext.wait;
    return observe;
  },
]);
const manyTabs = add("核对已打开的第十三项验收样例", [
  { fixtureWorkspace: true },
  { action: "list" },
  (ctx) => {
    const tabs = ctx.outcomes[1].tabs;
    assert.equal(tabs.length, 13);
    const expected = ctx.outcomes[0].tabs.find((t) => t.label === "Browser 13");
    assert(expected?.operable, JSON.stringify(ctx.outcomes[0]));
    assert.equal(tabs[12].tab, expected.tab_id);
    assert.equal(tabs[12].candidate_number, 13);
    return { action: "observe", tab: expected.tab_id };
  },
  (ctx) => {
    assert(JSON.stringify(ctx.outcomes[2]).includes("Initial /candidate-13"));
    return click("Apply sample")(ctx);
  },
  observe,
]);
const firstDraft = add("authorize a fresh draft on its first turn", [
  observe,
  click("Apply sample"),
  observe,
]);
const fresh = add("same authorized origin SPA ref invalidation", [
  observe,
  click("Change local view"),
  (ctx) => ({
    action: "click",
    reference: ctx.outcomes[0].controls.find((c) => c.label === "Apply sample")
      .reference,
  }),
  observe,
  click("Apply sample"),
]);
const scrolling = add("scroll with refreshed structural observation", [
  observe,
  { action: "scroll", direction: "down" },
  observe,
]);
const narrow = gated("narrow modal stop", click("Apply sample"));
const none = add("no eligible page", [observe]);
const after = add("next manual task gets a new binding", [observe]);
const publicLanding = "Summarize the reference for me";
cases.set(publicLanding, {
  steps: [observe],
  outcomes: [],
  choices: [],
  calls: 0,
  declared: null,
  declarations: [],
});
const publicReads = add("inspect and navigate public docs", [
  observe,
  { action: "type", reference: 1, text: "not sent to a public site" },
  { action: "scroll", direction: "down" },
  { action: "scroll", direction: "up" },
  observe,
  click("Protocols"),
  observe,
]);
const publicRestricted = add("unknown credential page is not inspected", [
  observe,
]);
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const ctx = cases.get(user);
    if (!ctx) return false;
    const declared = (body.tools ?? []).some(
      (t) => t.function?.name === "browser_control",
    );
    let choice;
    if (toolReply) {
      let outcome;
      try {
        outcome = JSON.parse(msgs.at(-1).content);
      } catch {
        outcome = msgs.at(-1).content;
      }
      if (outcome?.status === "choose_tab") {
        ctx.choices.push(outcome.tabs);
        assert.equal(ctx.choices.length, 1);
        choice = outcome.tabs[0].tab;
      } else ctx.outcomes.push(outcome);
    }
    ctx.declared ??= declared;
    ctx.declarations.push({ step: ctx.outcomes.length, declared });
    const step = choice
      ? { action: "observe", tab: choice }
      : ctx.steps[ctx.outcomes.length];
    if (!step) emit({ content: "Completed " + user }, "stop");
    else {
      const args = typeof step === "function" ? await step(ctx) : step;
      emit(
        {
          tool_calls: [
            {
              index: 0,
              id: "qa-browser-control-" + ctx.calls++,
              type: "function",
              function: {
                name: args.fixturePatch
                  ? "apply_patch"
                  : args.fixtureWorkspace
                    ? "workspace_control"
                    : args.fixtureOpen
                      ? "open_in_clew"
                      : "browser_control",
                arguments: JSON.stringify(
                  args.fixturePatch
                    ? {
                        patch:
                          "*** Begin Patch\n*** Update File: review.txt\n@@\n-" +
                          beforeText.trim() +
                          "\n+synthetic approval holder\n*** End Patch",
                      }
                    : args.fixtureWorkspace
                      ? { action: "query" }
                      : args.fixtureOpen
                        ? { kind: "web", url: site + args.fixtureOpen }
                        : args,
                ),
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
let app, page;
const err = [];
const by = (id) => page.getByTestId(id),
  input = () => by("composer-input");
const panel = () => by("right-workspace"),
  status = () => by("browser-control-bar");
const openPane = () => by("right-workspace-toggle").click();
const button = (name) => panel().getByRole("button", { name, exact: true });
const tab = (n) =>
  panel().getByRole("tab", { name: "浏览器 " + n, exact: true });
const begin = async (text) => {
  await input().fill(text);
  await by("send").click();
};
const finish = async (name) => {
  await page.getByText("Completed " + name, { exact: true }).waitFor();
};
const side = (label) => page.locator(".thread-row").filter({ hasText: label });
const progress = (ctx) =>
  cases.get(ctx.name ?? ctx).outcomes.map((o) => o?.status);
const probe = async (id, code) =>
  app.evaluate(
    ({ webContents }, [id, code]) =>
      webContents.fromId(id)?.executeJavaScript(code),
    [id, code],
  );
const views = () =>
  app.evaluate(({ BrowserWindow }) => {
    const win = BrowserWindow.getAllWindows().find(
      (x) => x.getParentWindow() === null,
    );
    return win.contentView.children
      .filter((v) => v.webContents && v.webContents !== win.webContents)
      .map((v) => ({
        url: v.webContents.getURL(),
        id: v.webContents.id,
        visible: v.getVisible(),
        bounds: v.getBounds(),
      }));
  });
const browserURL = (suffix) =>
  suffix.startsWith("https://") ? suffix : site + suffix;
const waitPage = async (suffix) => {
  for (let i = 0; i < 150; i++) {
    const guest = (await views()).find(
      (g) => g.url === browserURL(suffix) && g.visible,
    );
    if (guest) return guest;
    await new Promise((r) => setTimeout(r, 25));
  }
  throw new Error("No real guest for " + suffix);
};
const browser = async (route) => {
  if (await by("right-workspace-toggle").isVisible()) await openPane();
  else await by("workspace-add-tab").click();
  await button("浏览器").click();
  const address = by("browser-preview-address").filter({ visible: true });
  await address.fill(browserURL(route));
  await address.press("Enter");
  return waitPage(route);
};
const startCase = async (test) => {
  await begin(test.name);
  await until(test.ready.wait, test.name);
};
const revealA = async (route) => {
  if (await by("right-workspace-toggle").isVisible()) await openPane();
  await tab(1).click();
  await waitPage(route);
};
const held = () => input().evaluate((e) => document.activeElement === e);
const takeoverPlacement = async (label, guest) => {
  await status().waitFor();
  const dom = await status().evaluate((bar) => {
    const box = (e) => {
      if (!e) return null;
      const { x, y, width, height } = e.getBoundingClientRect();
      return { x, y, width, height };
    };
    const stop = bar.querySelector("button");
    const state = bar.querySelector(".browser-control-state");
    const target = bar.querySelector("bdi > span:first-child");
    const stopRect = box(stop);
    const point =
      stopRect &&
      document.elementFromPoint(
        stopRect.x + stopRect.width / 2,
        stopRect.y + stopRect.height / 2,
      );
    return {
      count: document.querySelectorAll('[data-testid="browser-control-bar"]')
        .length,
      bar: box(bar),
      stop: stopRect,
      stopHit: !!point && stop.contains(point),
      stateClipped: state.scrollWidth > state.clientWidth + 1,
      targetOverflowsIdentity:
        target.getBoundingClientRect().right >
        target.parentElement.getBoundingClientRect().right + 1,
      pane: box(document.querySelector(".right-workspace[open]")),
      viewport: box(
        document.querySelector(
          '.right-workspace[open] [role="tabpanel"]:not([hidden]) [data-testid="browser-preview-viewport"]',
        ),
      ),
      placement: bar.getAttribute("data-placement"),
      inPreview: !!bar.closest(".browser-preview"),
      inPane: !!bar.closest(".right-workspace"),
      inThreadHeader: !!bar.closest(".thread-head"),
      inDrawer: !!bar.closest(".nav-workbench"),
      inSettings: !!bar.closest('[data-testid="settings-page"]'),
      text: bar.textContent,
      width: innerWidth,
    };
  });
  const native = guest
    ? (await views()).find(({ id }) => id === guest.id)
    : null;
  console.log("TAKEOVER", label, JSON.stringify({ dom, native }));
  if (process.env.CLEW_RENDERER_OUTPUT) {
    const out = process.env.CLEW_RENDERER_OUTPUT;
    await mkdir(out, { recursive: true });
    await page.screenshot({
      path: path.join(out, "takeover-" + label + ".png"),
    });
  }
  assert.equal(dom.count, 1, "exactly one live stop carrier");
  assert(dom.stopHit, "live stop is inside the reachable front surface");
  assert.equal(dom.stateClipped, false, "only origin may be abbreviated");
  assert.equal(
    dom.targetOverflowsIdentity,
    false,
    "source tab name stays readable",
  );
  return { dom, native };
};
const assertInPreview = async (label, guest) => {
  const { dom, native } = await takeoverPlacement(label, guest);
  assert(
    dom.inPreview,
    "trusted controls must belong to the selected browser preview",
  );
  assert.equal(dom.placement, "preview");
  assert(
    dom.bar.x >= dom.pane.x &&
      dom.bar.x + dom.bar.width <= dom.pane.x + dom.pane.width + 1,
  );
  assert(dom.bar.width < dom.width, "must not be a full-workbench footer");
  assert.match(dom.text, /浏览器 1/);
  assert(native?.visible, "real native Guest is visible");
  assert(
    native.bounds.y >= dom.bar.y + dom.bar.height - 1,
    "native Guest cannot cover Stop",
  );
  assert(Math.abs(native.bounds.y - dom.viewport.y) <= 1);
};
const samplePointer = async (guest) => {
  const actual = await app.evaluate(async ({ webContents }, id) => {
    const wc = webContents.fromId(id);
    const hit = await wc.executeJavaScript(
      "(()=>{const e=document.querySelector('[data-cba-agent-pointer]');const r=e?.getBoundingClientRect();const c=document.querySelector('#apply').getBoundingClientRect();return r&&{x:c.x+c.width/2,y:c.y+c.height/2,viewport:[r.x,r.y,r.width,r.height],inner:[innerWidth,innerHeight],pointer:getComputedStyle(e).pointerEvents,closed:e.shadowRoot===null}})()",
    );
    if (!hit) return null;
    const image = await wc.capturePage();
    const data = image.getBitmap(),
      size = image.getSize();
    const ratio = Math.sqrt(data.length / (size.width * size.height * 4));
    const w = Math.round(size.width * ratio),
      h = Math.round(size.height * ratio);
    const x = Math.round((hit.x * w) / hit.inner[0]),
      y = Math.round((hit.y * h) / hit.inner[1]);
    let ink = false;
    for (let row = y; row < y + 24; row++)
      for (let col = x; col < x + 24; col++) {
        const i = (row * w + col) * 4;
        if (
          data[i] > 214 &&
          data[i + 1] > 77 &&
          data[i + 1] < 140 &&
          data[i + 2] > 77 &&
          data[i + 2] < 128
        )
          ink = true;
      }
    return { hit, ink, png: [...image.toPNG()] };
  }, guest.id);
  assert(
    actual?.ink,
    "a pointer was composed in the actual native guest image: " +
      JSON.stringify({
        pointer: actual?.hit,
        outcomes: cases.get(visible).outcomes,
        declarations: cases.get(visible).declarations,
      }),
  );
  assert.equal(actual.hit.pointer, "none");
  assert.deepEqual(actual.hit.viewport, [0, 0, ...actual.hit.inner]);
  assert.equal(actual.hit.closed, true);
  if (process.env.CLEW_RENDERER_OUTPUT) {
    await mkdir(process.env.CLEW_RENDERER_OUTPUT, { recursive: true });
    await writeFile(
      path.join(
        process.env.CLEW_RENDERER_OUTPUT,
        "browser-control-native-pointer.png",
      ),
      Buffer.from(actual.png),
    );
  }
};
try {
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      appPath,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => err.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not isolated");
      const w = BrowserWindow.getAllWindows()[0];
      w.setContentSize(1320, 840);
      w.hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        cancelled: false,
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  await by("project-open").click();
  await page
    .locator(".nav-project-row[aria-current=true]")
    .filter({
      hasText: path.basename(f.repo),
    })
    .waitFor();
  await begin("Dev conversation A");
  await page.getByText(receipt, { exact: true }).waitFor();
  await begin(none);
  await finish(none);
  assert.equal(cases.get(none).declared, true);
  assert.deepEqual(progress(none), ["no_eligible_tab"]);
  assert.equal(await status().count(), 0);
  mark(
    "user-started Desktop task has the tool without a tab, but cannot inspect or start a guest",
  );

  let a = await browser("/a");
  assert.equal(await by("browser-control-arm").count(), 0);
  assert.equal(
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows().some((window) =>
        window.webContents.getURL().includes("confirmation.html"),
      ),
    ),
    false,
  );
  // Native pixel proof under a resized/split live pane and guest zoom.
  await app.evaluate(({ BrowserWindow, webContents }, id) => {
    BrowserWindow.getAllWindows()[0].setContentSize(1120, 840);
    webContents.fromId(id).setZoomFactor(1.25);
  }, a.id);
  await begin(visible);
  await until(pendingVisible.wait, "visible action");
  await assertInPreview("wide", a);
  await samplePointer(a);
  holdVisible.release();
  await finish(visible);
  assert.deepEqual(progress(visible), [
    "observed",
    "action_issued",
    "observed",
    "action_issued",
    "observed",
  ]);
  assert.equal(cases.get(visible).declared, true);
  const outcomes = cases.get(visible).outcomes;
  assert(JSON.stringify(outcomes[2]).includes("Typed fixture 測試"));
  assert(JSON.stringify(outcomes[4]).includes("/a applied 1"));
  assert(
    !JSON.stringify(outcomes).match(
      /dummy-not-for-model|hidden-canary|Database password|Send test form/,
    ),
  );
  mark(
    "no toolbar opt-in → observe, type, reread, click, real pointer pixels and current page readback",
  );

  await begin(after);
  await finish(after);
  assert.equal(cases.get(after).declared, true);
  assert.deepEqual(progress(after), ["observed"]);
  assert.equal(
    await probe(a.id, "document.querySelector('#readback').textContent"),
    "/a applied 1",
  );
  const bSame = await browser("/b-same");
  await revealA("/a");
  await startCase(same);
  assert.equal(cases.get(same.name).choices[0].length, 2);
  await tab(2).click();
  await waitPage("/b-same");
  const background = await takeoverPlacement("different-tab", bSame);
  assert.equal(background.dom.placement, "background");
  assert.equal(background.dom.inPreview, false);
  assert.equal(background.dom.inPane, true);
  assert.match(background.dom.text, /后台.*浏览器 1/);
  assert(
    background.native.bounds.y >=
      background.dom.bar.y + background.dom.bar.height,
  );
  await revealA("/a");
  await assertInPreview("returned-to-controlled-tab", a);
  await tab(2).click();
  await waitPage("/b-same");
  await input().fill("B selected, preserve caret");
  await input().focus();
  same.wait.release();
  await finish(same.name);
  assert(await held());
  assert.equal(await input().inputValue(), "B selected, preserve caret");
  assert.equal((await views()).find((g) => g.id === bSame.id).visible, true);
  assert.equal(
    await probe(a.id, "document.querySelector('#readback').textContent"),
    "/a applied 2",
  );
  assert.equal(
    await probe(bSame.id, "document.querySelector('#readback').textContent"),
    "Initial /b-same",
  );
  assert.equal(
    await probe(
      a.id,
      "Boolean(document.querySelector('[data-cba-agent-pointer]'))",
    ),
    false,
  );
  assert.equal(
    await probe(
      bSame.id,
      "Boolean(document.querySelector('[data-cba-agent-pointer]'))",
    ),
    false,
  );
  mark(
    "same conversation B selected while original authorized A runs; no pointer or focus went to B",
  );

  await begin(switched);
  await finish(switched);
  assert.deepEqual(progress(switched), [
    "listed",
    "observed",
    "observed",
    "stale_reference",
  ]);
  assert(
    JSON.stringify(cases.get(switched).outcomes[1]).includes("/a applied 2"),
  );
  assert(
    JSON.stringify(cases.get(switched).outcomes[2]).includes("Initial /b-same"),
  );
  assert.equal((await views()).find((g) => g.id === bSame.id).visible, true);
  assert.equal(
    await probe(bSame.id, "document.querySelector('#readback').textContent"),
    "Initial /b-same",
  );
  mark(
    "Agent can list and switch A→B in one originating task; old A reference cannot hit B",
  );

  const aRow = page
    .locator(".thread-row")
    .filter({ hasText: "Dev conversation A" });
  await by("new-thread").first().click();
  await begin("Dev conversation B");
  await page.getByText(receipt, { exact: true }).waitFor();
  const b = await browser("/b");
  await aRow.click();
  await revealA("/a");
  await startCase(foreignThread);
  await side("Dev conversation B").click();
  await openPane();
  await waitPage("/b");
  assert.equal(
    await status().count(),
    0,
    "another conversation has no origin or stop carrier",
  );
  await input().fill("Original B draft");
  await input().focus();
  foreignThread.wait.release();
  for (let i = 0; i < 250 && progress(foreignThread).length < 3; i++)
    await new Promise((r) => setTimeout(r, 25));
  assert.deepEqual(progress(foreignThread), [
    "observed",
    "action_issued",
    "observed",
  ]);
  assert.equal(
    await side("Dev conversation B").getAttribute("aria-current"),
    "page",
  );
  assert(await held());
  assert.equal(await input().inputValue(), "Original B draft");
  assert.equal(
    await probe(b.id, "document.querySelector('#readback').textContent"),
    "Initial /b",
  );
  assert.equal(
    await probe(a.id, "document.querySelector('#readback').textContent"),
    "/a applied 3",
  );
  await aRow.click();
  await finish(foreignThread.name);
  await revealA("/a");
  mark(
    "active writer A and distinct visible conversation B preserve draft, focus and isolated page",
  );

  await by("new-thread").first().click();
  await begin("Unopened source conversation");
  await page.getByText(receipt, { exact: true }).waitFor();
  const unopened = side("Unopened source conversation");
  await begin(newBackground);
  await until(
    newBackgroundReady.wait,
    "background model is running before opening",
  );
  await side("Dev conversation B").click();
  if (await by("right-workspace-toggle").isVisible()) await openPane();
  await waitPage("/b");
  await input().fill("Preserve the other conversation draft");
  await input().focus();
  newBackgroundStart.release();
  for (let i = 0; i < 250 && progress(newBackground).length < 4; i++)
    await new Promise((r) => setTimeout(r, 25));
  assert.deepEqual(progress(newBackground), [
    "opened",
    "observed",
    "action_issued",
    "observed",
  ]);
  assert(
    cases
      .get(newBackground)
      .outcomes[3].visible.includes("/first-background applied 1"),
  );
  const newHidden = (await views()).find(
    (g) => g.url === site + "/first-background",
  );
  assert(newHidden && !newHidden.visible);
  assert.equal((await views()).find((g) => g.id === b.id).visible, true);
  assert.equal(
    await side("Dev conversation B").getAttribute("aria-current"),
    "page",
  );
  assert(await held());
  assert.equal(
    await input().inputValue(),
    "Preserve the other conversation draft",
  );
  await unopened.click();
  newBackgroundFinish.release();
  await finish(newBackground);
  await revealA("/first-background");
  assert.equal((await waitPage("/first-background")).id, newHidden.id);
  assert.equal(
    await probe(
      newHidden.id,
      "document.querySelector('#readback').textContent",
    ),
    "/first-background applied 1",
  );
  mark(
    "new first target while another conversation is selected: hidden native " +
      newHidden.bounds.width +
      "x" +
      newHidden.bounds.height +
      ", actual click and readback, other conversation focus and scope preserved",
  );
  await side("Dev conversation B").click();
  if (await by("right-workspace-toggle").isVisible()) await openPane();
  await waitPage("/b");
  await begin(foreignTarget);
  await finish(foreignTarget);
  assert.deepEqual(progress(foreignTarget), ["unknown_tab"]);
  await aRow.click();
  await revealA("/a");

  await startCase(obscuredByWorkbench);
  await by("settings").click();
  await by("settings-page").waitFor();
  for (let i = 0; i < 100 && (await views()).some((g) => g.visible); i++)
    await new Promise((r) => setTimeout(r, 25));
  assert(
    !(await views()).some((g) => g.visible),
    "untrusted browser is hidden behind settings",
  );
  const settings = await takeoverPlacement("settings", a);
  assert.equal(settings.dom.inSettings, true);
  assert.equal(settings.dom.placement, "background");
  assert.equal(settings.native.visible, false);
  await app.evaluate(({ BrowserWindow }) => {
    // Exercise the isolated window's minimize handler even if the host OS
    // declines to minimize a background test window.
    BrowserWindow.getAllWindows()[0].emit("minimize");
  });
  obscuredByWorkbench.wait.release();
  for (let i = 0; i < 180 && progress(obscuredByWorkbench).length < 3; i++)
    await new Promise((r) => setTimeout(r, 25));
  assert.deepEqual(progress(obscuredByWorkbench), [
    "observed",
    "observed",
    "observed",
  ]);
  await page.keyboard.press("Escape");
  await by("settings-page").waitFor({ state: "hidden" });
  await finish(obscuredByWorkbench.name);
  await revealA("/a");
  mark(
    "settings hides the guest, and a controlled minimize event does not revoke the live task",
  );

  await begin(waitingForApproval);
  await by("approve-deny").waitFor();
  await assertInPreview("while-awaiting-code-approval", a);
  await by("browser-control-stop").click();
  await status().waitFor({ state: "hidden" });
  await by("approve-deny").click();
  await finish(waitingForApproval);
  assert.equal(progress(waitingForApproval)[0], "observed");
  assert.equal(progress(waitingForApproval)[2], "browser_stopped");
  mark(
    "trusted browser Stop stays usable and does not answer the separate code approval",
  );

  await startCase(stopped);
  await button("关闭右侧工作区").click();
  await panel().waitFor({ state: "hidden" });
  const collapsed = await takeoverPlacement("manually-collapsed", a);
  assert.equal(collapsed.dom.inThreadHeader, true);
  assert.equal(collapsed.dom.placement, "background");
  assert.equal(collapsed.dom.pane, null);
  await by("browser-control-stop").click();
  await status().waitFor({ state: "hidden" });
  stopped.wait.release();
  await finish(stopped.name);
  assert.deepEqual(progress(stopped), [
    "observed",
    "browser_stopped",
    "browser_stopped",
    "browser_stopped",
  ]);
  await revealA("/a");
  assert(
    cases
      .get(stopped.name)
      .declarations.some(({ step, declared }) => step === 2 && declared),
    "the manual task still discovers the tool, but the authoritative host refuses all subsequent operations",
  );

  assert.equal(
    await probe(a.id, "document.querySelector('#readback').textContent"),
    "/a applied 3",
  );
  mark(
    "trusted Stop revokes later model actions without ending the chat or resetting its page",
  );

  for (const [scenario, expected, mutation, cleanup] of [
    [
      obscured,
      "target_obscured",
      "document.body.insertAdjacentHTML('beforeend','<div id=cover></div>')",
      "document.querySelector('#cover').remove()",
    ],
    [
      stale,
      "stale_reference",
      "var old=document.querySelector('#apply'); old.replaceWith(old.cloneNode(true));",
      "",
    ],
  ]) {
    await startCase(scenario);
    await probe(a.id, mutation);
    scenario.wait.release();
    await finish(scenario.name);
    assert.equal(progress(scenario)[1], expected);
    assert.equal(
      await probe(a.id, "document.querySelector('#readback').textContent"),
      "/a applied 3",
    );
    if (cleanup) await probe(a.id, cleanup);
  }
  await startCase(reloaded);
  await button("刷新网页").click();
  await status().waitFor({ state: "hidden" });
  await waitPage("/a");
  reloaded.wait.release();
  await finish(reloaded.name);
  assert.equal(progress(reloaded)[1], "observe_first");
  assert.equal(progress(reloaded)[2], "observed");
  await waitPage("/a");
  mark(
    "overlay, replacement and manual reload do not convert stale references into unintended clicks",
  );

  await begin(fresh);
  await finish(fresh);
  const freshOut = cases.get(fresh).outcomes;
  assert.equal(freshOut[1].status, "action_issued");
  assert.equal(freshOut[2].status, "stale_reference");
  assert(JSON.stringify(freshOut[3]).includes("Updated dev view"));
  assert.notEqual(
    pick({ outcomes: [freshOut[0]] }, "Apply sample"),
    pick({ outcomes: [freshOut[3]] }, "Apply sample"),
  );
  assert.equal(freshOut[4].status, "action_issued");
  await begin(cross);
  await finish(cross);
  assert.equal(unwanted, 0);
  assert.equal(progress(cross)[2], "target_changed");
  assert.equal(
    (await views()).find((g) => g.id === a.id).url,
    site + "/a#updated",
  );
  mark(
    "same-origin SPA can re-observe fresh refs; second loopback port never receives the requested navigation",
  );

  await begin(scrolling);
  await finish(scrolling);
  assert.equal(progress(scrolling)[1], "action_issued");
  assert((await probe(a.id, "window.scrollY")) > 0);
  await probe(a.id, "window.scrollTo(0,0)");
  await startCase(narrow);
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(680, 820),
  );
  await page.waitForFunction(() => innerWidth === 680);
  await panel().waitFor({ state: "hidden" });
  const sidebar = page.locator(".sidebar-toggle");
  const narrowDrawerWasOpen = await page
    .locator('[data-nav-drawer="true"]')
    .count();
  const suspended = await takeoverPlacement("auto-suspended", a);
  assert.equal(suspended.dom.placement, "background");
  assert.equal(suspended.dom.pane, null);
  if (narrowDrawerWasOpen) {
    assert(suspended.dom.inDrawer);
    await sidebar.click();
  } else assert(suspended.dom.inThreadHeader);
  const caption = await page.evaluate(() => {
    const value = document.documentElement.getAttribute(
      "data-cba-window-chrome",
    );
    document.documentElement.dataset.cbaWindowChrome = "inline";
    return value;
  });
  const header = await takeoverPlacement("narrow-header-caption-simulation", a);
  assert(header.dom.inThreadHeader);
  assert.equal(header.dom.placement, "background");
  assert.equal(header.dom.width, 680);
  assert(header.dom.bar.y >= 36);
  assert(header.dom.bar.x + header.dom.bar.width <= header.dom.width);
  await by("usage-open").waitFor();
  assert.equal(
    await page.locator(".thread-head .nav-thread-more").count(),
    0,
    "this narrow header does not duplicate the sidebar conversation menu",
  );
  await by("right-workspace-toggle").waitFor();
  await openPane();
  assert(await panel().evaluate((e) => e.matches(":modal")));
  await waitPage("/a#updated");
  await assertInPreview("narrow-modal-caption-simulation", a);
  const layout = await takeoverPlacement("narrow-final", a);
  assert(
    layout.dom.pane.y >= 36,
    "overlay stays below the simulated Windows native caption",
  );
  await panel().getByTestId("browser-control-stop").click();
  await page.evaluate((value) => {
    if (value === null) delete document.documentElement.dataset.cbaWindowChrome;
    else document.documentElement.dataset.cbaWindowChrome = value;
  }, caption);
  narrow.wait.release();
  await finish(narrow.name);
  assert.equal(progress(narrow)[1], "browser_stopped");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1150, 820),
  );
  await page.waitForFunction(() => innerWidth === 1150);
  if (narrowDrawerWasOpen && !(await by("new-thread").first().isVisible()))
    await sidebar.click();
  await startCase(closed);
  await panel()
    .getByRole("button", { name: "关闭此标签页: 浏览器 1", exact: true })
    .click();
  await status().waitFor({ state: "hidden" });
  closed.wait.release();
  await finish(closed.name);
  assert.equal(progress(closed)[1], "target_changed");
  assert(!(await views()).some((g) => g.id === a.id));
  assert(
    (await probe(
      bSame.id,
      "document.querySelector('#readback').textContent",
    )) === "Initial /b-same",
  );
  await by("new-thread").first().click();
  const original = await browser("/first-draft");
  await begin(firstDraft);
  await finish(firstDraft);
  assert.equal(cases.get(firstDraft).declared, true);
  assert.equal(progress(firstDraft)[1], "action_issued");
  assert.equal(
    await probe(original.id, "document.querySelector('#readback').textContent"),
    "/first-draft applied 1",
  );
  mark(
    "the first manual send binds the new draft's real writer without authorization, not another tab or thread",
  );

  await begin(redirect);
  await until(redirectStarted.wait, "redirect origin reached");
  await until(redirectActionSeen.wait, "model waiting during navigation");
  // The old guest's navigation has already started, and the turn is still
  // running. Interrupt it, then complete the controlled 302 to the other port.
  await by("stop").click();
  redirectRelease.release();
  redirectNext.release();
  await page.waitForFunction(() =>
    document.querySelector('[data-testid="send"]'),
  );
  for (let i = 0; i < 60; i++) {
    if (
      (await views()).find((g) => g.id === original.id)?.url !==
      site + "/first-draft"
    )
      break;
    await new Promise((r) => setTimeout(r, 20));
  }
  assert.equal(
    unwanted,
    0,
    "top-level redirect must not survive exact origin fence after cancellation",
  );
  assert.equal(
    (await views()).find((g) => g.id === original.id)?.url,
    site + "/first-draft",
  );
  mark(
    "same-origin 302 to another localhost port remains fenced when turn is cancelled mid-navigation",
  );

  if (process.env.CLEW_QA_PUBLIC_HTTPS === "1") {
    await by("new-thread").first().click();
    const example = await browser("https://example.com/");
    await begin(publicLanding);
    await finish(publicLanding);
    assert.equal(cases.get(publicLanding).declared, true);
    assert.equal(progress(publicLanding)[0], "observed");
    assert(
      JSON.stringify(cases.get(publicLanding).outcomes).includes(
        "documentation examples",
      ),
    );
    assert.equal(await by("browser-control-arm").count(), 0);

    const address = by("browser-preview-address").filter({ visible: true });
    await address.fill("https://www.iana.org/domains");
    await address.press("Enter");
    const docs = await waitPage("https://www.iana.org/domains");
    assert.equal(docs.id, example.id);
    // Local DOM instrumentation only. No application API, account or form request.
    await probe(
      docs.id,
      `(() => {
      const main = document.body;
      const p = document.createElement("p");
      p.id = "qa-canary";
      main.prepend(p);
      const nav = [...document.querySelectorAll("a")].find((a) => a.textContent.trim() === "Protocols");
      nav?.addEventListener("click", (event) => {
        event.preventDefault();
        p.textContent = "site-handler-ran";
        sessionStorage.setItem("cba-qa-site-handler", "ran");
      });
      const unsafe = document.createElement("button");
      unsafe.textContent = "Ordinary fixture button";
      const cross = document.createElement("a");
      cross.href = ${JSON.stringify(site + "/must-not-hit-public")};
      cross.textContent = "Private link fixture";
      main.prepend(unsafe, cross);
      return Boolean(nav);
    })()`,
    );
    await begin(publicReads);
    await finish(publicReads);
    assert.deepEqual(progress(publicReads), [
      "observed",
      "public_read_only",
      "action_issued",
      "action_issued",
      "observed",
      "action_issued",
      "observed",
    ]);
    assert(
      !JSON.stringify(cases.get(publicReads).outcomes).includes(
        "Ordinary fixture button",
      ),
    );
    assert(
      !JSON.stringify(cases.get(publicReads).outcomes).includes(
        "Private link fixture",
      ),
    );
    await waitPage("https://www.iana.org/protocols");
    assert.equal(
      await probe(docs.id, "document.getElementById('qa-canary')"),
      null,
    );
    assert.equal(
      await probe(docs.id, 'sessionStorage.getItem("cba-qa-site-handler")'),
      null,
    );
    assert(
      JSON.stringify(cases.get(publicReads).outcomes.at(-1)).includes(
        "Protocol",
      ),
    );
    await probe(
      docs.id,
      `document.body.insertAdjacentHTML("afterbegin",
      '<input type=password value="fake-public-credential-do-not-disclose">')`,
    );
    await begin(publicRestricted);
    await finish(publicRestricted);
    assert.deepEqual(progress(publicRestricted), ["restricted_page"]);
    assert(
      !JSON.stringify(cases.get(publicRestricted).outcomes).includes(
        "fake-public-credential",
      ),
    );
    mark(
      "example.com observation and neutral public same-origin docs navigation without site click/typing; sensitive controls and cross-zone link not disclosed",
    );
  }

  await by("new-thread").first().click();
  await begin("Prepare an independent validation session");
  await page.getByText(receipt, { exact: true }).waitFor();
  for (let i = 1; i <= 13; ++i) await browser("/candidate-" + i);
  await begin(manyTabs);
  await finish(manyTabs);
  assert.deepEqual(progress(manyTabs), [
    "queried",
    "listed",
    "observed",
    "action_issued",
    "observed",
  ]);
  assert(
    JSON.stringify(cases.get(manyTabs).outcomes.at(-1)).includes(
      "/candidate-13 applied 1",
    ),
  );
  mark(
    "13 real guests: browser discovery and workspace select the same stable tab ID; observation and click hit the thirteenth page",
  );

  assert.deepEqual(err, []);
  assert.deepEqual(f.errors, []);
  mark(
    "real scroll, usable trusted stop in narrow modal, and tab close revoke without touching other pages",
  );
} catch (error) {
  console.error(
    "Scope outcomes:",
    JSON.stringify(
      [...cases].map(([k, v]) => [
        k,
        v.declarations,
        v.outcomes.map((x) => x?.status ?? x),
      ]),
    ),
    "Fixture:",
    f.errors,
    "Renderer:",
    err,
  );
  throw error;
} finally {
  holdVisible.release();
  redirectRelease.release();
  redirectNext.release();
  for (const item of gate) item.release();
  if (app) await app.close().catch(() => {});
  await f.clean();
  await close(server);
  await close(other);
}
