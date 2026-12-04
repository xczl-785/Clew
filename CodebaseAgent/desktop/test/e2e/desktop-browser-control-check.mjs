// Real Electron + Rust + synthetic dev pages and model, optionally a neutral public
// website. No credentials or native input automation. Internal fixture probes are QA only.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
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
                name: "browser_control",
                arguments: JSON.stringify(args),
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
const samplePointer = async (guest) => {
  const actual = await app.evaluate(async ({ webContents }, id) => {
    const wc = webContents.fromId(id);
    const hit = await wc.executeJavaScript(
      "(()=>{const e=document.querySelector('[data-cba-agent-pointer]');const r=e?.getBoundingClientRect();const c=document.querySelector('#apply').getBoundingClientRect();return r&&{x:r.x,y:r.y,expected:[c.x+c.width/2,c.y+c.height/2],inner:[innerWidth,innerHeight],pointer:getComputedStyle(e).pointerEvents}})()",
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
          data[i + 1] < 128 &&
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
  assert(Math.abs(actual.hit.x - actual.hit.expected[0]) < 1);
  assert(Math.abs(actual.hit.y - actual.hit.expected[1]) < 1);
  if (process.env.CBA_RENDERER_OUTPUT) {
    await mkdir(process.env.CBA_RENDERER_OUTPUT, { recursive: true });
    await writeFile(
      path.join(
        process.env.CBA_RENDERER_OUTPUT,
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

  await startCase(obscuredByWorkbench);
  await by("settings").click();
  await by("settings-page").waitFor();
  for (let i = 0; i < 100 && (await views()).some((g) => g.visible); i++)
    await new Promise((r) => setTimeout(r, 25));
  assert(
    !(await views()).some((g) => g.visible),
    "untrusted browser is hidden behind settings",
  );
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

  await startCase(stopped);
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
    BrowserWindow.getAllWindows()[0].setContentSize(695, 820),
  );
  await page.waitForFunction(() => innerWidth === 695);
  await panel().waitFor({ state: "hidden" });
  const sidebar = page.locator(".sidebar-toggle");
  const narrowDrawerWasOpen = await page
    .locator('[data-nav-drawer="true"]')
    .count();
  if (narrowDrawerWasOpen) await sidebar.click();
  await openPane();
  assert(await panel().evaluate((e) => e.matches(":modal")));
  await panel().getByTestId("browser-control-stop").click();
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

  if (process.env.CBA_QA_PUBLIC_HTTPS === "1") {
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
