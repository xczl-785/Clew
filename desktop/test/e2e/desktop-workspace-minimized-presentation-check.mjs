// Run with same-revision Electron and Rust builds, isolated model and loopback page only.
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture, receipt } from "./fixture.mjs";

const desktop =
  process.env.CLEW_QA_DESKTOP ??
  fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const cases = process.argv.slice(2);
const modes = [
  "show",
  "activate",
  "background",
  "other-thread",
  "closed-target",
];
assert(cases.every((mode) => modes.includes(mode)));

const requests = new Map();
const server = createServer((req, res) => {
  if (req.method !== "GET" || req.url === "/favicon.ico") {
    res.writeHead(404).end();
    return;
  }
  requests.set(req.url, (requests.get(req.url) ?? 0) + 1);
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(
    '<!doctype html><title>Counter preview</title><main style="margin:24px"><h1>Counter preview</h1><p id="counter">Count 0</p><button type="button" onclick="document.querySelector(\'#counter\').textContent=\'Count 1\'">Increase sample count</button></main>',
  );
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const origin = `http://127.0.0.1:${server.address().port}`;

async function waitFor(read, accepted, description) {
  const deadline = Date.now() + 15000;
  let last;
  do {
    last = await read();
    if (accepted(last)) return last;
    await new Promise((resolve) => setTimeout(resolve, 32));
  } while (Date.now() < deadline);
  throw new Error(`${description}: ${JSON.stringify(last)}`);
}

async function check(mode) {
  const activate = mode === "activate";
  const background = mode === "background";
  const otherThread = mode === "other-thread";
  const closeTarget = mode === "closed-target";
  const acceptsIntent = !background && !otherThread;
  const showsOnRestore = acceptsIntent && !closeTarget;
  const url = `${origin}/${mode}`;
  const oldUrl = `${url}-previous`;
  const prompt =
    "Inspect the project development preview and confirm the counter.";
  const done = "Synthetic counter check finished.";
  const source = "Source conversation A";
  const unrelated = "Independent conversation B";
  const output = {};
  let app, previous, target, atMinimizeGate, continueTurn, preMinimize;
  let responseIndex = 0;
  const minimizeGate = new Promise((proceed) => (continueTurn = proceed));

  const inspectWindow = () =>
    app.evaluate(
      ({ BrowserWindow }, urls) => {
        const window = BrowserWindow.getAllWindows()[0];
        return {
          visible: window.isVisible(),
          minimized: window.isMinimized(),
          width: window.getContentSize()[0],
          guests: window.contentView.children
            .filter((view) => urls.includes(view.webContents?.getURL()))
            .map((view) => ({
              url: view.webContents.getURL(),
              id: view.webContents.id,
              shown: view.getVisible(),
              bounds: view.getBounds(),
            })),
        };
      },
      [url, oldUrl],
    );
  const guestFor = (state, address = url) =>
    state.guests.find((guest) => guest.url === address);
  const guestReady = () =>
    app.evaluate(
      ({ webContents }, url) =>
        webContents
          .getAllWebContents()
          .some((wc) => wc.getURL() === url && !wc.isLoading()),
      url,
    );
  const readCounter = (id) =>
    app.evaluate(
      ({ webContents }, id) =>
        webContents
          .fromId(id)
          .executeJavaScript(
            "({ counter: document.querySelector('#counter').textContent, epoch: performance.timeOrigin })",
          ),
      id,
    );
  const open = (presentation) => ({
    name: "open_in_clew",
    args: { kind: "web", url, presentation },
  });
  const workspace = (action, args = {}) => ({
    name: "workspace_control",
    args: { action, ...args },
  });
  const browser = (action, args = {}) => ({
    name: "browser_control",
    args: { action, ...(action === "observe" ? { tab: target } : {}), ...args },
  });
  const afterMinimize = async () => {
    atMinimizeGate = true;
    await minimizeGate;
    return activate
      ? workspace("activate", { tab_id: target })
      : open(background ? "background" : "show");
  };
  const calls = [
    ...(activate
      ? [
          () => open("background"),
          async (got) => {
            assert.equal(got.status, "opened", JSON.stringify(got));
            assert.equal(got.selected_tab_id, previous);
            target = got.tab_id;
            assert(target && target !== previous);
            await waitFor(
              guestReady,
              Boolean,
              "pre-existing target document ready",
            );
            return afterMinimize();
          },
        ]
      : [afterMinimize]),
    async (got) => {
      output.explicit = got;
      target ??= got.tab_id;
      assert(target && target !== previous, JSON.stringify(got));
      await waitFor(
        guestReady,
        Boolean,
        "target document ready while minimized",
      );
      preMinimize = guestFor(await inspectWindow());
      assert(preMinimize, "target Guest attached before restore");
      output.beforeClick = await readCounter(preMinimize.id);
      return browser("observe");
    },
    (got) => {
      assert.equal(got.status, "observed", JSON.stringify(got));
      assert(got.visible.includes("Count 0"), JSON.stringify(got));
      const control = got.controls.find(
        (control) => control.label === "Increase sample count",
      );
      assert(control, JSON.stringify(got));
      return browser("click", { reference: control.reference });
    },
    (got) => {
      assert.equal(got.status, "action_issued", JSON.stringify(got));
      return browser("observe");
    },
    (got) => {
      assert.equal(got.status, "observed", JSON.stringify(got));
      assert(got.visible.includes("Count 1"), JSON.stringify(got));
      return workspace("query");
    },
    (got) => {
      output.query = got;
      return closeTarget ? workspace("close", { tab_id: target }) : undefined;
    },
    ...(closeTarget
      ? [
          (got) => {
            output.close = got;
          },
        ]
      : []),
  ];

  const fixture = await newFixture({
    async scriptTurn({ user, msgs, toolReply, emit }) {
      if (user !== prompt) return false;
      const got = toolReply ? JSON.parse(msgs.at(-1).content) : undefined;
      assert(responseIndex < calls.length, "unexpected additional model call");
      const next = await calls[responseIndex++](got);
      emit(
        next
          ? {
              tool_calls: [
                {
                  index: 0,
                  id: `minimized-tool-${responseIndex}`,
                  type: "function",
                  function: {
                    name: next.name,
                    arguments: JSON.stringify(next.args),
                  },
                },
              ],
            }
          : { content: done },
        next ? "tool_calls" : "stop",
      );
      return true;
    },
  });

  try {
    app = await _electron.launch({
      executablePath: require("electron"),
      args: [desktop, `--user-data-dir=${fixture.userData}`],
      cwd: fixture.repo,
      env: fixture.env,
    });
    const page = await app.firstWindow();
    page.setDefaultTimeout(15000);
    const by = (id) => page.getByTestId(id);
    const pane = () => by("right-workspace");
    const thread = (name) =>
      page.locator(".thread-row").filter({ hasText: name });
    const selection = () =>
      page.evaluate(() => {
        const pane = document.querySelector(
          '[data-testid="right-workspace"][open]',
        );
        return {
          paneOpen: Boolean(pane),
          selected:
            pane
              ?.querySelector('[role="tab"][aria-selected="true"]')
              ?.getAttribute("data-workspace-tab-id") ?? null,
        };
      });
    const send = async (text) => {
      await by("composer-input").fill(text);
      await by("send").click();
    };
    const seed = async (text) => {
      await send(text);
      await page.getByText(receipt, { exact: true }).waitFor();
      await by("send").waitFor();
    };

    await app.evaluate(
      ({ app, dialog, BrowserWindow }, { profile, repo }) => {
        if (app.getPath("userData") !== profile)
          throw new Error("Not an isolated QA profile");
        const window = BrowserWindow.getAllWindows()[0];
        window.setContentSize(1320, 840);
        window.showInactive();
        dialog.showOpenDialog = async () => ({
          canceled: false,
          filePaths: [repo],
        });
      },
      { profile: fixture.userData, repo: fixture.repo },
    );
    await by("project-open").click();
    await page
      .locator(".nav-project-row[aria-current=true]")
      .filter({ hasText: path.basename(fixture.repo) })
      .waitFor();
    await seed(source);
    if (otherThread) {
      await by("new-thread").first().click();
      await seed(unrelated);
      await thread(source).click();
    }

    if (!(await pane().isVisible())) await by("right-workspace-toggle").click();
    await pane().getByRole("button", { name: "浏览器", exact: true }).click();
    const address = by("browser-preview-address").filter({ visible: true });
    await address.fill(oldUrl);
    await address.press("Enter");
    await waitFor(
      inspectWindow,
      (state) => guestFor(state, oldUrl)?.shown,
      "previous browser tab visible",
    );
    previous = (await selection()).selected;
    assert(previous);
    if (!activate)
      await pane()
        .getByRole("button", { name: "关闭右侧工作区", exact: true })
        .click();

    await send(prompt);
    await waitFor(
      () => ({ atMinimizeGate, errors: fixture.errors }),
      (state) => state.atMinimizeGate || state.errors.length,
      "model waits before explicit presentation",
    );
    assert.deepEqual(fixture.errors, []);
    if (otherThread) {
      await thread(unrelated).click();
      await by("composer-input").fill("Independent draft");
    }

    // On macOS first normalize an inactive test window through a real native
    // hide/show. Do not replace native visibility or OS/DOM focus predicates.
    if (process.platform === "darwin") {
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].hide(),
      );
      await app.evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0].showInactive(),
      );
    }
    await waitFor(
      inspectWindow,
      (state) => state.visible && !state.minimized,
      "native window available to minimize",
    );
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].minimize(),
    );
    await waitFor(
      inspectWindow,
      (state) => state.minimized,
      "actually minimized native window",
    );
    continueTurn();

    await waitFor(
      () => ({
        query: Boolean(output.query),
        close: Boolean(output.close),
        errors: fixture.errors,
      }),
      (state) =>
        (state.query && (!closeTarget || state.close)) || state.errors.length,
      "model receives minimized tool outcomes",
    );
    assert.deepEqual(fixture.errors, []);
    if (!otherThread) {
      await page
        .getByText(done, { exact: true })
        .waitFor({ state: "attached" });
      await by("stop").waitFor({ state: "detached" });
    }
    const during = await inspectWindow();
    assert.equal(
      during.minimized,
      true,
      "tools must not implicitly restore the window",
    );
    assert.equal(
      output.explicit.status,
      activate ? "not_presented" : "opened",
      JSON.stringify(output.explicit),
    );
    assert.equal(
      output.explicit.panel_visible,
      false,
      JSON.stringify(output.explicit),
    );
    assert.equal(
      output.explicit.selected_tab_id,
      previous,
      JSON.stringify(output.explicit),
    );
    if (!closeTarget) {
      assert.equal(
        guestFor(during)?.shown,
        false,
        "target is not presented before restore",
      );
    }
    assert.equal(output.query.status, "queried");
    const targetMetadata = output.query.tabs.find(
      (tab) => tab.tab_id === target,
    );
    assert.deepEqual(
      {
        content: targetMetadata?.content_state,
        operable: targetMetadata?.operable,
      },
      { content: "ready", operable: true },
      JSON.stringify(output.query),
    );
    assert.equal(output.query.panel_visible, false);
    assert.equal(output.query.selected_tab_id, previous);
    assert.equal(
      output.explicit.presentation_pending === true,
      acceptsIntent,
      JSON.stringify(output.explicit),
    );
    if (acceptsIntent)
      assert.equal(output.explicit.presentation_reason, "window_not_visible");
    if (otherThread)
      assert.equal(
        output.explicit.presentation_reason,
        "background_conversation",
      );
    if (closeTarget)
      assert.equal(output.close.status, "closed", JSON.stringify(output.close));

    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0].restore(),
    );
    await waitFor(
      inspectWindow,
      (state) => state.visible && !state.minimized && state.width >= 1200,
      "user restores a wide window",
    );

    if (showsOnRestore) {
      await waitFor(
        selection,
        (state) => state.paneOpen && state.selected === target,
        "target auto-presented without another Agent or user activation",
      );
      const after = await waitFor(
        inspectWindow,
        (state) => {
          const guest = guestFor(state);
          return (
            guest?.shown &&
            guest.bounds.x > 0 &&
            guest.bounds.width > 0 &&
            guest.bounds.height > 0
          );
        },
        "the target native viewport is visible",
      );
      const presented = guestFor(after);
      assert.equal(
        presented.id,
        preMinimize.id,
        "same native guest, not a reopened page",
      );
      assert.deepEqual(await readCounter(presented.id), {
        counter: "Count 1",
        epoch: output.beforeClick.epoch,
      });
      assert.equal(guestFor(after, oldUrl)?.shown, false);
      console.log(
        mode,
        JSON.stringify({
          receipt: output.explicit,
          restored: await selection(),
          guest: presented,
          wasMinimized: during.minimized,
          wasSelectedBeforeRestore: output.query.selected_tab_id,
          count: "Count 1",
          mainRequests: requests.get(`/${mode}`),
        }),
      );
    } else {
      if (otherThread) {
        assert.equal(
          await by("composer-input").inputValue(),
          "Independent draft",
        );
        assert.equal(
          await thread(unrelated).getAttribute("aria-current"),
          "page",
        );
        await thread(source).click();
        await page
          .getByText(done, { exact: true })
          .waitFor({ state: "attached" });
      }
      await page.evaluate(
        () =>
          new Promise((resolve) =>
            requestAnimationFrame(() => requestAnimationFrame(resolve)),
          ),
      );
      assert.deepEqual(await selection(), { paneOpen: false, selected: null });
      const after = await inspectWindow();
      if (closeTarget) assert.equal(guestFor(after), undefined);
      else {
        assert.equal(guestFor(after)?.shown, false);
        assert.equal(guestFor(after)?.id, preMinimize.id);
      }
      console.log(
        mode,
        JSON.stringify({
          receipt: output.explicit,
          restored: await selection(),
          stillInBackground: guestFor(after)?.shown === false,
        }),
      );
    }
    assert.equal(
      requests.get(`/${mode}`),
      1,
      "no second page request on restore",
    );
  } catch (error) {
    console.error(
      mode,
      JSON.stringify({
        responseIndex,
        receipts: output,
        modelErrors: fixture.errors,
        windows: app ? await inspectWindow().catch(() => null) : null,
      }),
    );
    throw error;
  } finally {
    continueTurn();
    await app?.close();
    await fixture.clean();
  }
}

try {
  for (const mode of cases.length ? cases : modes) await check(mode);
} finally {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
}
