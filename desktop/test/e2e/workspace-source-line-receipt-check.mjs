// Real workbench Send, Electron and matching Rust. Only the fixture project
// chooser and loopback model are synthetic; no production accounts are used.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const evidence = process.env.CLEW_QA_EVIDENCE_DIR;
const open = (path, line, presentation = "show") => ({
  name: "open_in_clew",
  args: { kind: "file", path, line, presentation },
});
const activate = (tab_id, line) => ({
  name: "workspace_control",
  args: { action: "activate", tab_id, line },
});
const query = { name: "workspace_control", args: { action: "query" } };
const tasks = new Map(),
  outcomes = {};
const add = (name, ...steps) => {
  tasks.set(name, { steps, cursor: 0 });
  outcomes[name] = [];
  return name;
};
const find = (r, id) => r.tabs.find((t) => t.tab_id === id);
let app, page, failure;
const pane = () => page.getByTestId("right-workspace");
const source = () =>
  pane().getByTestId("workspace-file-source").filter({ visible: true });
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const task = tasks.get(user);
    if (!task) return false;
    try {
      assert(
        body.tools?.some((tool) => tool.function.name === "workspace_control"),
      );
      const raw = toolReply ? msgs.at(-1).content : undefined;
      if (raw)
        assert(!raw.includes(f.root) && !raw.includes("Fixture source marker"));
      const result = raw && JSON.parse(raw);
      if (result) outcomes[user].push(result);
      const step = task.steps[task.cursor++];
      const call = typeof step === "function" ? await step(result) : step;
      if (call) {
        assert.equal(typeof call.name, "string");
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "qa-line-" + task.cursor,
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
      } else emit({ content: "Done: " + user }, "stop");
    } catch (err) {
      failure = err;
      emit({ content: "Failed: " + user }, "stop");
    }
    return true;
  },
});

try {
  const named = [
    "五行 LF.txt",
    "五行 CRLF.txt",
    "阅读报告.md",
    "unsupported.pdf",
    "picture.png",
    "background only.txt",
    "delayed source.txt",
  ];
  const external = path.join(f.root, "external-reference.txt");
  const marked = "Fixture source marker";
  const lf = Array.from({ length: 5 }, (_, i) => marked + " LF " + (i + 1));
  const crlf = Array.from({ length: 5 }, (_, i) => marked + " CRLF " + (i + 1));
  const md = [
    "# 渲染报告",
    "",
    ...Array.from(
      { length: 80 },
      (_, i) => "Report paragraph " + (i + 1) + "\n",
    ),
    marked + " Markdown last",
  ];
  const markdown = md.join("\n");
  const mdLast = markdown.split("\n").length;
  await Promise.all([
    writeFile(path.join(f.repo, named[0]), lf.join("\n")),
    writeFile(path.join(f.repo, named[1]), crlf.join("\r\n") + "\r\n"),
    writeFile(path.join(f.repo, named[2]), markdown),
    writeFile(path.join(f.repo, named[3]), "Synthetic unsupported file."),
    writeFile(
      path.join(f.repo, named[4]),
      Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==",
        "base64",
      ),
    ),
    writeFile(path.join(f.repo, named[5]), marked + " background"),
    writeFile(path.join(f.repo, named[6]), marked + " delayed"),
    writeFile(external, marked + " external"),
  ]);
  const cfgPath = path.join(f.home, ".clew", "config.json");
  const cfg = JSON.parse(await readFile(cfgPath, "utf8"));
  cfg.permissions.readonly.push(external);
  await writeFile(cfgPath, JSON.stringify(cfg));
  if (evidence) await mkdir(evidence, { recursive: true });

  let file, cr, markdownId, unsupported, ext;
  const shown = (r, id, status = "activated") => {
    assert.equal(r.status, status, JSON.stringify(r));
    assert.equal(r.tab_id, id);
    assert.equal(r.selected_tab_id, id);
    assert.equal(r.panel_visible, true);
  };
  const applied = async (r, id, line, text, status) => {
    shown(r, id, status);
    const marker = source().locator('[data-source-line="' + line + '"]');
    await marker.waitFor();
    assert.equal(await marker.textContent(), text);
    const geometry = await marker.evaluate((element) => {
      const scroll = element.closest(".workspace-file-scroll");
      const outer = scroll.getBoundingClientRect();
      const inner = element.getBoundingClientRect();
      return {
        visible:
          inner.height > 0 &&
          inner.top >= outer.top &&
          inner.bottom <= outer.bottom,
        scrollTop: scroll.scrollTop,
      };
    });
    assert(geometry.visible, JSON.stringify(geometry));
    assert(
      await page
        .getByTestId("composer-input")
        .evaluate((el) => document.activeElement === el),
    );
    return geometry;
  };
  let directId, picture, cover;
  const direct = add(
    "QA open source lines directly and distinguish real position from opening",
    open(named[0], 1),
    async (r) => {
      directId = r.tab_id;
      assert.equal(r.line_status, "presented", JSON.stringify(r));
      await applied(r, directId, 1, lf[0], "opened");
      return open(named[0], 5);
    },
    async (r) => {
      assert.equal(r.reused, true);
      assert.equal(r.line_status, "presented");
      await applied(r, directId, 5, lf[4], "opened");
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "direct-last-line.png"),
        });
      return open(named[0], 999);
    },
    async (r) => {
      shown(r, directId, "opened");
      assert.equal(r.line_status, "line_unavailable");
      await pane().locator(".workspace-file-line-status").waitFor();
      return open(named[4], 1);
    },
    async (r) => {
      picture = r.tab_id;
      shown(r, picture, "opened");
      assert.equal(r.line_status, "line_unavailable");
      await pane().locator(".workspace-file-image:visible").waitFor();
      return open(named[5], 1, "background");
    },
    async (r) => {
      assert.equal(r.status, "opened");
      assert.equal(r.line_status, "not_presented");
      assert.equal(r.selected_tab_id, picture);
      assert.equal(find(r, r.tab_id)?.content_state, "unloaded");
      cover = await page.addStyleTag({
        content: "[data-source-line] { display: none !important; }",
      });
      return open(named[0], 1);
    },
    async (r) => {
      shown(r, directId, "opened");
      assert.equal(
        r.line_status,
        "not_presented",
        "a DOM marker that is not visible is not success",
      );
      await cover.evaluate((el) => el.remove());
      return open(named[6], 1);
    },
    async (r) => {
      shown(r, r.tab_id, "opened");
      assert.equal(r.line_status, "not_presented");
      assert.equal(find(r, r.tab_id)?.content_state, "loading");
      // Release the original fixture IPC only after the real tool has replied.
      // Reading/layout use the production handler once it receives control.
      assert.equal(
        await app.evaluate(() => globalThis.qaReleaseLinePreview()),
        1,
      );
      await source()
        .getByText(marked + " delayed")
        .waitFor();
      await source().locator('[data-source-line="1"]').waitFor();
    },
  );
  const openReady = add(
    "QA open the five-line worktree file before requesting a line",
    open(named[0]),
    async (r) => {
      file = r.tab_id;
      shown(r, file, "opened");
      await source().getByText(lf[4], { exact: false }).waitFor();
      return query;
    },
    (r) => assert.equal(find(r, file)?.content_state, "ready"),
  );
  const active = add(
    "QA activate the ready five-line LF file",
    () => activate(file, 5),
    async (r) => {
      await applied(r, file, 5, lf[4]);
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "ready-lf-line-5.png"),
        });
      return activate(file, 1);
    },
    async (r) => {
      await applied(r, file, 1, lf[0]);
      return activate(file, 6);
    },
    async (r) => {
      assert.equal(r.status, "line_unavailable");
      assert.equal(r.selected_tab_id, file);
      assert.equal(
        await source()
          .locator("[data-source-line]")
          .getAttribute("data-source-line"),
        "1",
      );
    },
  );
  const switchBack = add(
    "QA switch back to earlier worktree tabs with CRLF and Markdown",
    open(named[1]),
    async (r) => {
      cr = r.tab_id;
      shown(r, cr, "opened");
      await source().getByText(crlf[4], { exact: false }).waitFor();
      return open(named[2]);
    },
    async (r) => {
      markdownId = r.tab_id;
      shown(r, markdownId, "opened");
      await pane().getByRole("heading", { name: "渲染报告" }).waitFor();
      return activate(cr, 5);
    },
    async (r) => {
      await applied(r, cr, 5, crlf[4]);
      return activate(cr, 7);
    },
    (r) => {
      assert.equal(r.status, "line_unavailable");
      assert.equal(r.selected_tab_id, cr);
      return activate(markdownId, mdLast);
    },
    async (r) => {
      assert(
        (await applied(r, markdownId, mdLast, marked + " Markdown last"))
          .scrollTop > 0,
      );
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "markdown-source-scrolled.png"),
        });
      return activate(file, 5);
    },
    async (r) => {
      await applied(r, file, 5, lf[4]);
      return activate(cr, 5);
    },
    async (r) => {
      await applied(r, cr, 5, crlf[4]);
    },
  );
  const negativeAndExternal = add(
    "QA keep invalid worktree lines out and external line activation working",
    open(named[3]),
    (r) => {
      unsupported = r.tab_id;
      shown(r, unsupported, "opened");
      return open(external);
    },
    async (r) => {
      ext = r.tab_id;
      shown(r, ext, "opened");
      await source()
        .getByText(marked + " external")
        .waitFor();
      return activate(unsupported, 1);
    },
    (r) => {
      assert.equal(r.status, "line_unavailable");
      assert.equal(r.selected_tab_id, ext);
      return activate(ext, 1);
    },
    async (r) => {
      await applied(r, ext, 1, marked + " external");
      await writeFile(path.join(f.repo, named[0]), lf.slice(0, 2).join("\n"));
      return activate(file, 5);
    },
    (r) => {
      assert.equal(r.status, "line_unavailable");
      assert.equal(r.selected_tab_id, ext);
      return activate(file, 2);
    },
    async (r) => {
      await applied(r, file, 2, lf[1]);
      const newLine = marked + " changed on disk";
      await writeFile(path.join(f.repo, named[0]), [...lf, newLine].join("\n"));
      return activate(file, 6);
    },
    async (r) => {
      await applied(r, file, 6, marked + " changed on disk");
    },
  );

  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog, ipcMain }, { userData, repo, delayed }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
      const channel = "cba:workspaceFilesPreview";
      const original = ipcMain._invokeHandlers.get(channel);
      if (!original)
        throw Error("Fixture could not find the actual preview route");
      let release,
        reads = 0;
      const held = new Promise((done) => (release = done));
      globalThis.qaReleaseLinePreview = () => {
        release();
        return reads;
      };
      ipcMain.removeHandler(channel);
      ipcMain.handle(channel, async (event, project, source) => {
        if (source === delayed) {
          reads++;
          await held;
        }
        return original(event, project, source);
      });
      const win = BrowserWindow.getAllWindows()[0];
      win.setContentSize(1320, 810);
      win.show();
      win.focus();
      dialog.showOpenDialog = async (_owner, options) => {
        if (!options.properties.includes("openDirectory"))
          throw Error("Unexpected file picker");
        return { filePaths: [repo], canceled: false };
      };
    },
    { userData: f.userData, repo: f.repo, delayed: named[6] },
  );
  await page.getByTestId("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  for (const name of [
    direct,
    openReady,
    active,
    switchBack,
    negativeAndExternal,
  ]) {
    await page.getByTestId("composer-input").fill(name);
    await page.getByTestId("send").click();
    await page.getByTestId("composer-input").focus();
    await page
      .getByText("Done: " + name, { exact: true })
      .or(page.getByText("Failed: " + name, { exact: true }))
      .waitFor({ timeout: 20000 });
    if (failure) throw failure;
    console.log("PASS", name);
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
} finally {
  try {
    if (evidence)
      await writeFile(
        path.join(evidence, "receipts.json"),
        JSON.stringify(outcomes, null, 2),
      );
  } finally {
    if (app) await app.close();
    await f.clean();
  }
}
