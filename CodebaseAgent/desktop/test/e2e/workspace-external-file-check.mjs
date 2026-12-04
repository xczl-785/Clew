// Real Electron, native picker return boundary (isolated synthetic responses), matching Rust.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { symlink, writeFile, rename } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const cases = new Map();
const add = (name, steps) => (
  cases.set(name, { steps, outcomes: [], cursor: 0 }),
  name
);
const control = (args) => ({ name: "workspace_control", args });
const display = (args) => ({ name: "open_in_cba", args });
const ext = (result) => result.tabs.filter((t) => t.kind === "external_file");
const query = control({ action: "query" });
const source = "QA V2 source conversation";
const contents = "External canary not for the model.\nSelected source line.\n";
const htmlText =
  '<script>globalThis.externalScriptRan=true</script>\n<img src="http://127.0.0.1:1/not-loaded">';
const imageBytes = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jXioAAAAASUVORK5CYII=",
  "base64",
);
let app, page, failure, report, textId, imageId, lateId;
const errors = [];
const by = (id) => page.getByTestId(id);
const pane = () => by("right-workspace");
const composer = () => by("composer-input");
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const ctx = cases.get(user);
    if (!ctx) return false;
    try {
      assert(
        (body.tools ?? []).some(
          (t) => t.function?.name === "workspace_control",
        ),
      );
      if (toolReply) {
        const raw = msgs.at(-1).content;
        assert(
          !raw.includes(contents.slice(0, 30)) &&
            !raw.includes(imageBytes.toString("base64")) &&
            !raw.includes(f.root),
        );
        ctx.outcomes.push(JSON.parse(raw));
      }
      const step = ctx.steps[ctx.cursor++];
      const call =
        typeof step === "function" ? await step(ctx.outcomes.at(-1)) : step;
      if (call)
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: `${user}-${ctx.cursor}`,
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
    } catch (err) {
      failure = err;
      console.error(err);
      emit({ content: `Completed ${user}` }, "stop");
    }
    return true;
  },
});
try {
  const external = path.dirname(f.repo);
  report = path.join(external, "report.log");
  const pic = path.join(external, "screen.png");
  const html = path.join(external, "present.html");
  const late = path.join(external, "pending.txt");
  const linked = path.join(external, "linked.txt");
  await writeFile(report, contents);
  await writeFile(pic, imageBytes);
  await writeFile(html, htmlText);
  await writeFile(late, "Original conversation only.");
  if (process.platform !== "win32") await symlink(report, linked);

  add(source, [
    query,
    (r) => {
      assert.deepEqual(ext(r), []);
      // Manual picker remains separate; trying a missing Agent target cannot
      // create a tab before the native selection test below.
      return display({
        kind: "file",
        path: path.join(external, "missing.log"),
        presentation: "show",
      });
    },
    (r) => {
      assert.equal(r.code, "target_unavailable");
      return control({ action: "activate", tab_id: report });
    },
    (r) => assert.equal(r.status, "unknown_tab"),
  ]);
  const reselect = add("QA V2 activate selected snapshot", [
    query,
    async (r) => {
      const tab = ext(r).find((v) => v.label === "report.log");
      assert.equal(tab.content_state, "ready");
      textId = tab.tab_id;
      await composer().focus();
      return control({ action: "activate", tab_id: textId, line: 999 });
    },
    (r) => {
      assert.equal(r.status, "line_unavailable");
      assert.notEqual(r.selected_tab_id, textId);
      return control({ action: "activate", tab_id: textId, line: 2 });
    },
    async (r) => {
      assert.equal(r.status, "activated");
      assert.equal(r.selected_tab_id, textId);
      assert.equal(r.panel_visible, true);
      assert(
        await composer().evaluate((node) => document.activeElement === node),
      );
      assert.equal(
        await pane().locator('[data-source-line="2"]').textContent(),
        "Selected source line.",
      );
      return query;
    },
    (r) =>
      assert.equal(ext(r).find((v) => v.label === "report.log").tab_id, textId),
  ]);
  const image = add("QA V2 image and inert HTML", [
    query,
    (r) => {
      const tab = ext(r).find((v) => v.label === "screen.png");
      assert.equal(tab.content_state, "ready");
      imageId = tab.tab_id;
      assert(ext(r).some((v) => v.label === "present.html"));
      return control({ action: "activate", tab_id: imageId, line: 1 });
    },
    (r) => {
      assert.equal(r.status, "line_unavailable");
      return control({ action: "activate", tab_id: imageId });
    },
    (r) => {
      assert.equal(r.status, "activated");
      assert.equal(r.selected_tab_id, imageId);
    },
  ]);
  const isolated = add("QA V2 other conversation", [
    query,
    (r) => {
      assert.deepEqual(ext(r), []);
      return control({ action: "activate", tab_id: textId });
    },
    (r) => {
      assert.equal(r.status, "unknown_tab");
      return control({ action: "close", tab_id: imageId });
    },
    (r) => assert.equal(r.status, "unknown_tab"),
  ]);
  const closed = add("QA V2 close approved item", [
    query,
    (r) => {
      const tab = ext(r).find((v) => v.label === "pending.txt");
      assert(tab, "native picker result remains in its original conversation");
      lateId = tab.tab_id;
      return control({ action: "close", tab_id: textId });
    },
    (r) => {
      assert.equal(r.status, "closed");
      return control({ action: "activate", tab_id: textId });
    },
    (r) => {
      assert.equal(r.status, "unknown_tab");
      assert(ext(r).some((v) => v.tab_id === lateId));
    },
  ]);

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
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, isolated) => {
      if (app.getPath("userData") !== isolated.userData)
        throw Error("Not isolated");
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1320, 840);
      win.show();
      win.focus();
      if (isolated.controlled) win.isFocused = () => true;
      globalThis.qaExternal = {
        next: null,
        pending: false,
        calls: 0,
        release: null,
      };
      dialog.showOpenDialog = async (_owner, options) => {
        if (options.properties.includes("openDirectory"))
          return { filePaths: [isolated.repo], canceled: false };
        const qa = globalThis.qaExternal;
        if (
          !options.properties.includes("openFile") ||
          !options.properties.includes("noResolveAliases") ||
          !options.properties.includes("dontAddToRecent")
        )
          throw Error("Unexpected picker");
        qa.calls++;
        if (qa.pending)
          await new Promise((r) => {
            qa.release = r;
          });
        return { filePaths: qa.next ? [qa.next] : [], canceled: !qa.next };
      };
    },
    {
      userData: f.userData,
      repo: f.repo,
      controlled: process.env.CBA_QA_CONTROL_FOREGROUND === "1",
    },
  );
  await by("project-open").waitFor();
  if (process.env.CBA_QA_CONTROL_FOREGROUND === "1") {
    await page.evaluate(() =>
      Object.defineProperty(document, "hasFocus", { value: () => true }),
    );
    console.log(
      "QA controlled foreground signal; native OS activation not claimed",
    );
  }
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  const run = async (name) => {
    // Fresh/returning conversation draft projection settles after selection.
    await new Promise((resolve) => setTimeout(resolve, 200));
    await composer().fill(name);
    await by("send").click();
    await page.getByText(`Completed ${name}`, { exact: true }).waitFor();
    if (failure) throw failure;
    console.log("PASS", name);
  };
  const choose = async (next, pending = false) => {
    if (!(await pane().isVisible())) await by("right-workspace-toggle").click();
    if (!(await by("workspace-open-external").isVisible()))
      await pane()
        .getByRole("button", { name: "新标签页", exact: true })
        .click();
    await app.evaluate(
      (_electron, args) => Object.assign(globalThis.qaExternal, args),
      { next, pending },
    );
    await by("workspace-open-external").click();
  };
  await run(source);
  assert.equal(await app.evaluate(() => globalThis.qaExternal.calls), 0);
  await choose(null);
  await by("workspace-open-external").waitFor();
  if (process.platform !== "win32") {
    await choose(linked);
    await pane().getByRole("alert").filter({ hasText: "可读" }).waitFor();
    assert.equal(
      await pane()
        .getByRole("tab", { name: "linked.txt", exact: true })
        .count(),
      0,
    );
    console.log(
      "PASS native picker rejects symlink and cancels without registering a page",
    );
  }
  await choose(report);
  await pane()
    .getByRole("tab", { name: "report.log", exact: true, selected: true })
    .waitFor();
  await rename(report, report + ".old");
  await writeFile(report, "Replacement is not the approved snapshot.\n");
  await pane().getByRole("tab", { name: "新标签页", exact: true }).click();
  await run(reselect);
  assert.equal(
    await pane()
      .getByTestId("workspace-external-file-view")
      .filter({ visible: true })
      .getByTestId("workspace-file-source")
      .textContent(),
    contents,
  );
  await choose(pic);
  await pane().getByRole("img", { name: "screen.png", exact: true }).waitFor();
  await page.waitForFunction(
    () => document.querySelector('[alt="screen.png"]')?.naturalWidth === 1,
  );
  await choose(html);
  await pane()
    .getByRole("tab", { name: "present.html", exact: true, selected: true })
    .waitFor();
  const visibleSource = pane()
    .getByTestId("workspace-external-file-view")
    .filter({ visible: true });
  assert.equal(
    await visibleSource.getByTestId("workspace-file-source").textContent(),
    htmlText,
  );
  assert.equal(await visibleSource.locator("script,img,a,iframe").count(), 0);
  assert.equal(
    await page.evaluate(() => globalThis.externalScriptRan),
    undefined,
  );
  await run(image);
  await choose(late, true);
  await by("new-thread").first().click();
  await pane().waitFor({ state: "hidden" });
  await page
    .locator('.thread-row[aria-current="page"]')
    .filter({ hasText: source })
    .waitFor({ state: "hidden" });
  await app.evaluate(() => {
    if (!globalThis.qaExternal.release)
      throw Error("picker did not reach the held boundary");
    globalThis.qaExternal.release();
  });
  await run(isolated);
  await page.locator(".thread-row").filter({ hasText: source }).first().click();
  await run(closed);
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS picker scope, exact snapshot, text/line, raster, inert HTML, reuse, and revoke in actual Electron/Rust",
  );
} finally {
  if (app)
    await app
      .evaluate(() => globalThis.qaExternal?.release?.())
      .catch(() => {});
  if (app) await app.close();
  await f.clean();
}
