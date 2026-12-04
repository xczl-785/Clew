// Real workbench Send, Electron and matching Rust. Only the fixture project
// chooser and loopback model are synthetic; no production accounts are used.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const evidence = process.env.CBA_QA_EVIDENCE_DIR;
const open = (path) => ({
  name: "open_in_cba",
  args: { kind: "file", path, presentation: "show" },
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
    writeFile(external, marked + " external"),
  ]);
  const cfgPath = path.join(f.home, ".cba", "config.json");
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
  const applied = async (r, id, line, text) => {
    shown(r, id);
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
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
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
    { userData: f.userData, repo: f.repo },
  );
  await page.getByTestId("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  for (const name of [openReady, active, switchBack, negativeAndExternal]) {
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
