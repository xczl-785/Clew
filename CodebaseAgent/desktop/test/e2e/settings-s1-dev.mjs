// Actual npm run dev: isolated macOS Electron, real Rust and a loopback fixture.
// From a separate development clone's CodebaseAgent directory, with dependencies
// already installed and offline toolchain caches copied to a disposable directory:
// CBA_QA_DEV_ROOT="$PWD" CBA_QA_TMPDIR=/absolute/scratch/runs \
// CBA_QA_NPM="$(command -v npm)" node desktop/test/e2e/settings-s1-dev.mjs \
//   /absolute/scratch/artifacts /absolute/scratch/cargo-home /absolute/toolchain/bin
// The native picker and clipboard destinations are intercepted in this fixture
// only; no real Pasteboard, model credentials, account, or project is touched.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import {
  chmod,
  mkdir,
  readFile,
  readdir,
  stat,
  utimes,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const root = path.dirname(desktop);
const [out, cargo, toolchain] = process.argv.slice(2);
for (const p of [root, out, cargo, toolchain, process.env.CBA_QA_TMPDIR])
  assert(path.isAbsolute(p ?? ""));
assert.equal(
  process.platform,
  "darwin",
  "this fixture qualifies native macOS desktop only",
);
assert.equal(
  root,
  process.env.CBA_QA_DEV_ROOT,
  "explicitly authorize an independent dev clone (npm dev writes its build output)",
);
const npm =
  process.env.CBA_QA_NPM ?? path.join(path.dirname(process.execPath), "npm");
assert(path.isAbsolute(npm));
const { _electron } = createRequire(path.join(desktop, "package.json"))(
  "playwright-core",
);
const { newFixture, receipt } = await import("./fixture.mjs");
const f = await newFixture();
const config = path.join(f.home, ".cba/config.json"),
  state = path.join(f.userData, "desktop-state-v1.json");
const wrapper = path.join(f.root, "npm-dev");
const env = {
  ...f.env,
  PATH: [
    toolchain,
    path.dirname(npm),
    path.dirname(process.execPath),
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
  ].join(path.delimiter),
  CARGO_HOME: cargo,
  CARGO_NET_OFFLINE: "true",
  npm_config_offline: "true",
  npm_config_cache: path.join(f.root, "npm-cache"),
  CI: "1",
};
const cli = path.join(desktop, "resources/bin/codebase-agent");
const checks = [],
  faults = [];
let app, page;
const by = (id) => page.getByTestId(id);
const settings = () => by("settings-page");
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const archiveSearch = () => by("settings-archive-search");
const archiveList = () => by("settings-archive-list");
const workingList = () => by("settings-workspace-list");
const archived = (repo, offset = 0) =>
  rust({ op: "list", repo, archived: true, offset, limit: 45 });
const loadedCount = () =>
  archiveList().getByTestId("settings-archive-open").count();
const check = (label, result = {}) => {
  checks.push({ label, ...result });
  console.log("PASS", label, JSON.stringify(result));
};
const awaitIt = async (pred, msg, timeout = 10000) => {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await pred()) return;
    await sleep(35);
  }
  throw Error(msg);
};
function rust(q) {
  const p = spawnSync(cli, ["desktop-data"], {
    env: f.env,
    cwd: f.repo,
    input: JSON.stringify(q) + "\n",
    encoding: "utf8",
    timeout: 6500,
  });
  const r = JSON.parse(p.stdout);
  assert.equal(p.status, 0, JSON.stringify(r));
  return r;
}
async function capture(name) {
  if (!page) return;
  await page.evaluate(() => document.activeElement?.blur());
  await page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
  });
}
async function size(w, h) {
  await app.evaluate(
    ({ BrowserWindow }, s) =>
      BrowserWindow.getAllWindows()[0].setContentSize(...s),
    [w, h],
  );
  await page.waitForFunction(
    ([w, h]) => innerWidth === w && innerHeight === h,
    [w, h],
  );
}
async function section(id) {
  if (!(await settings().isVisible()))
    await nav().getByRole("button", { name: "设置", exact: true }).click();
  await settings()
    .locator('[aria-controls="cba-settings-panel-' + id + '"]')
    .click();
  assert.equal(await settings().getByRole("tabpanel").count(), 1);
}
async function closeSettings() {
  await by("settings-back").click();
  await settings().waitFor({ state: "hidden" });
}
async function theme(name) {
  await section("display");
  await settings()
    .getByRole("button", {
      name: name === "light" ? "浅色" : "深色",
      exact: true,
    })
    .click();
  await page.waitForFunction(
    (v) => document.documentElement.dataset.theme === v,
    name,
  );
}
async function openFromWorkbench(repo) {
  await app.evaluate((_electron, dir) => {
    globalThis.qaSelectedFolder = dir;
  }, repo);
  await by("project-open").click();
  const project = nav().getByRole("button", {
    name: path.basename(repo),
    exact: true,
  });
  await project.waitFor();
  return (await project.getAttribute("data-testid")).slice("project-".length);
}
async function sendAndRelease(text) {
  await by("composer-input").fill(text);
  await by("send").click();
  await page
    .getByLabel("会话记录", { exact: true })
    .getByText(receipt, { exact: true })
    .last()
    .waitFor();
  await awaitIt(() => by("release-session").isEnabled(), "turn ended");
  await by("release-session").click();
  await by("release-session").waitFor({ state: "hidden" });
  await by("composer-input").fill("QA unsent handoff sentinel");
  await awaitIt(
    () => by("send").isEnabled(),
    "release and timeline reload complete",
  );
  await by("composer-input").fill("");
}
async function findThread(text) {
  const p = path.join(f.home, ".cba", "threads");
  for (const part of await readdir(p, { withFileTypes: true })) {
    if (!part.isDirectory()) continue;
    const d = path.join(p, part.name);
    for (const name of await readdir(d)) {
      if (!name.endsWith(".jsonl")) continue;
      const file = path.join(d, name),
        buffer = await readFile(file, "utf8");
      if (buffer.includes(text))
        return {
          file,
          buffer,
          records: buffer.trimEnd().split("\n").map(JSON.parse),
        };
    }
  }
  throw Error("no actual Rust base record for " + text);
}
async function seed(repo, base, titleFor, prefix, count) {
  const input = base.records.find((row) =>
    ["user_message", "user_message_submitted"].includes(row.event),
  );
  assert(input?.content);
  const original = base.records[0].thread_id;
  const rows = [];
  for (let n = 1; n <= count; n++) {
    const id = prefix + "-" + String(n).padStart(3, "0");
    const title = titleFor(n);
    const file = path.join(path.dirname(base.file), id + ".jsonl");
    const lines = base.records.map((r) =>
      JSON.stringify(r === input ? { ...r, content: title } : r).replaceAll(
        original,
        id,
      ),
    );
    await writeFile(file, lines.join("\n") + "\n", { flag: "wx" });
    const dated = new Date(Date.UTC(2025, 1, 1, 0, count - n));
    await utimes(file, dated, dated);
    assert.deepEqual(rust({ op: "archive", repo, id }), { id, archived: true });
    rows.push({ id, title, file });
  }
  return rows;
}
const workspaceRow = (id) =>
  workingList().locator('[data-project-id="' + id + '"]');
async function assertCopy(button, expected) {
  const copies = async () => [
    ...(await page.evaluate(() => window.qaCopied)),
    ...(await app.evaluate(() => globalThis.qaClipboard)),
  ];
  const count = (await copies()).length;
  await button.click();
  await awaitIt(
    async () => (await copies()).length > count,
    "app attempted a clipboard write",
  );
  assert.equal((await copies()).at(-1), expected);
}
async function run() {
  try {
    await mkdir(out, { recursive: true });
    const quote = (s) => "'" + s.replace(/'/g, "'\\''") + "'";
    await writeFile(
      wrapper,
      "#!/bin/sh\nexec " + quote(npm) + ' run dev -- "$@"\n',
    );
    await chmod(wrapper, 0o755);
    const oldConfig = await readFile(config, "utf8");
    app = await _electron.launch({
      executablePath: wrapper,
      args: ["--user-data-dir=" + f.userData],
      env,
      cwd: desktop,
      timeout: 220000,
    });
    page = await app.firstWindow();
    page.on("pageerror", (e) => faults.push(e.message));
    page.setDefaultTimeout(8500);
    await app.evaluate(({ dialog, clipboard }, repo) => {
      globalThis.qaSelectedFolder = repo;
      globalThis.qaClipboard = [];
      globalThis.qaFolderCalls = [];
      dialog.showOpenDialog = async (_w, opts) => {
        globalThis.qaFolderCalls.push(opts?.properties ?? []);
        return globalThis.qaSelectedFolder
          ? { canceled: false, filePaths: [globalThis.qaSelectedFolder] }
          : { canceled: true, filePaths: [] };
      };
      // Intercept only the test process's clipboard destination; never touch macOS Pasteboard.
      clipboard.writeText = (s) => {
        globalThis.qaClipboard.push(s);
      };
    }, f.repo);
    await page.evaluate(() => {
      window.qaCopied = [];
      const sink = async (value) => {
        window.qaCopied.push(value);
      };
      if (navigator.clipboard)
        Object.defineProperty(navigator.clipboard, "writeText", {
          value: sink,
        });
      else
        Object.defineProperty(navigator, "clipboard", {
          value: { writeText: sink },
        });
      const nativeExec = document.execCommand.bind(document);
      document.execCommand = (command, ...args) => {
        if (command.toLowerCase() === "copy") {
          const textarea = document.querySelector("textarea.clip-proxy");
          if (!textarea) return false;
          window.qaCopied.push(textarea.value);
          return true;
        }
        return nativeExec(command, ...args);
      };
    });
    await size(1200, 800);
    await theme("light");
    await closeSettings();
    const A = await openFromWorkbench(f.repo);
    const textA = "QA S1 base normal repo conversation";
    await sendAndRelease(textA);
    const first = await findThread(textA);
    const B = await openFromWorkbench(f.worktree);
    const textB = "QA S1 base existing linked worktree had separate history";
    await sendAndRelease(textB);
    const linked = await findThread(textB);
    assert((await stat(path.join(f.repo, ".git"))).isDirectory());
    assert((await stat(path.join(f.worktree, ".git"))).isFile());
    const Arows = await seed(
      f.repo,
      first,
      (n) =>
        n === 1
          ? "Page one RESTORE TITLE"
          : n === 47
            ? "Page two uniquely searchable LATE-NEEDLE"
            : "Archive A row " + String(n).padStart(2, "0"),
      "qa-s1-a",
      48,
    );
    const Brows = await seed(
      f.worktree,
      linked,
      (n) =>
        n === 1 ? "Linked title only WORKTREE-MARKER" : "Linked archive two",
      "qa-s1-b",
      2,
    );
    assert.equal(archived(f.repo).threads.length, 45);
    assert.equal(archived(f.repo).nextOffset, 45);
    assert.equal(archived(f.repo, 45).threads.length, 3);
    check(
      "real isolated npm run dev; two registered Git roots and 48 + 2 Rust-managed archives seeded",
    );
    await section("workspaces");
    await workingList().waitFor();
    assert.equal(
      await workingList().getByTestId("settings-workspace-row").count(),
      2,
    );
    const ar = workspaceRow(A),
      br = workspaceRow(B);
    assert.equal(await br.getAttribute("data-current"), "true");
    assert.notEqual(await ar.getAttribute("data-current"), "true");
    assert.equal(
      (await ar.getByTestId("settings-workspace-path").innerText()).trim(),
      f.repo,
    );
    assert.equal(
      (await br.getByTestId("settings-workspace-path").innerText()).trim(),
      f.worktree,
    );
    await settings()
      .getByRole("tabpanel")
      .getByText(
        /设置不会扫描文件夹.*Git 根目录|设置只显示登记的目录.*不检查 Git 状态/,
      )
      .waitFor();
    const sources = by("settings-config-sources");
    await sources.waitFor();
    await sources.getByText(config, { exact: true }).waitFor();
    await sources.getByText(state, { exact: true }).waitFor();
    assert.equal(
      (await by("settings-path-shared-config").innerText()).trim(),
      config,
    );
    assert.equal(
      (await by("settings-path-desktop-state").innerText()).trim(),
      state,
    );
    assert(
      !(await sources.innerText()).includes("qa-model"),
      "no shared config content projected",
    );
    await sources.getByText("macOS", { exact: true }).waitFor();
    await capture("01-wide-light-workspace-sources");
    await assertCopy(ar.getByTestId("settings-copy-workspace-path"), f.repo);
    await assertCopy(
      br.getByTestId("settings-copy-workspace-path"),
      f.worktree,
    );
    await assertCopy(by("settings-copy-shared-config"), config);
    await assertCopy(by("settings-copy-desktop-state"), state);
    await by("project-rename").click();
    const rename = page.getByRole("dialog", {
      name: "项目显示名称",
      exact: true,
    });
    await rename
      .getByRole("textbox", { name: "显示名称" })
      .fill("QA linked alias");
    await rename.getByRole("button", { name: "保存名称", exact: true }).click();
    await rename.waitFor({ state: "hidden" });
    await br.getByText("QA linked alias", { exact: true }).waitFor();
    await app.evaluate(() => {
      globalThis.qaSelectedFolder = null;
    });
    await by("settings-open-workspace").click();
    await settings().waitFor();
    await app.evaluate((_e, repo) => {
      globalThis.qaSelectedFolder = repo;
    }, f.repo);
    await by("settings-open-workspace").click();
    await settings().waitFor({ state: "hidden" });
    await section("workspaces");
    await awaitIt(
      async () => (await ar.getAttribute("data-current")) === "true",
      "existing picker changed active project",
    );
    assert.equal(await readFile(config, "utf8"), oldConfig);
    check(
      "registered paths and known config/desktop locations copy exactly; existing rename and native picker; no invented worktree type or config contents",
    );

    await section("shortcuts");
    const short = by("settings-shortcut-search");
    const originalRows = await settings()
      .getByRole("tabpanel")
      .getByRole("row")
      .count();
    const visible = () => settings().getByRole("tabpanel").locator("tbody tr");
    const expected = "查找已加载会话";
    for (const query of ["查找已加载", "Cmd+K", "⌘ K"]) {
      await short.fill(query);
      await awaitIt(
        async () => (await visible().count()) === 1,
        "one result for " + query,
      );
      assert((await visible().first().innerText()).includes(expected));
    }
    await capture("02-wide-light-shortcut-binding-search");
    await short.press("Meta+k");
    assert(await settings().isVisible());
    assert.equal(
      await page.getByRole("dialog", { name: "查找会话", exact: true }).count(),
      0,
    );
    assert.equal(
      await short.evaluate((n) => n === document.activeElement),
      true,
    );
    await short.fill("NO-THE-SHORTCUT-FOUND");
    await settings()
      .getByText(/没有匹配|未找到|没有符合/)
      .first()
      .waitFor();
    assert.equal(await visible().count(), 0);
    await by("settings-shortcut-clear").click();
    assert.equal(await short.inputValue(), "");
    assert.equal(
      await settings().getByRole("tabpanel").getByRole("row").count(),
      originalRows,
    );
    await short.fill("Cmd+K");
    await short.press("Escape");
    assert(await settings().isVisible());
    assert.equal(await short.inputValue(), "");
    await short.focus();
    await short.press("Escape");
    await settings().waitFor({ state: "hidden" });
    await page.keyboard.press("Meta+k");
    await page.getByRole("dialog", { name: "查找会话", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    check(
      "shortcut matches CBA names + typed platform key aliases, empty clears; focused physical shortcut inert, ordinary Meta+K still works outside settings",
    );

    await section("archives");
    const picker = by("settings-archive-project");
    assert.equal(await picker.inputValue(), "");
    await picker.selectOption(A);
    await awaitIt(
      async () => (await loadedCount()) === 45,
      "first page 45 archived rows",
    );
    await settings().locator("#settings-archive-scope").waitFor();
    assert.match(
      await settings().locator("#settings-archive-scope").innerText(),
      /此工作区已加载的标题.*不自动读取更多/,
    );
    await archiveSearch().fill("late-needle");
    await awaitIt(
      async () => (await loadedCount()) === 0,
      "hidden second page does not become search scope",
    );
    await by("settings-archive-next").click();
    await archiveList().getByText(Arows[46].title, { exact: true }).waitFor();
    assert.equal(await loadedCount(), 1);
    assert.equal(await archiveSearch().inputValue(), "late-needle");
    await by("settings-archive-clear").click();
    await awaitIt(
      async () => (await loadedCount()) === 48,
      "clear retains both loaded Rust pages",
    );
    await archiveSearch().fill("RESTORE TITLE");
    await archiveList().getByText(Arows[0].title, { exact: true }).waitFor();
    await by("settings-archive-restore").click();
    await awaitIt(
      async () =>
        !(await archived(f.repo).threads.some((r) => r.id === Arows[0].id)),
      "restored ID no longer archived",
    );
    assert(
      await rust({
        op: "list",
        repo: f.repo,
        archived: false,
        offset: 0,
        limit: 45,
      }).threads.some((r) => r.id === Arows[0].id),
    );
    assert.equal(await archiveSearch().inputValue(), "RESTORE TITLE");
    await by("settings-archive-clear").click();
    await awaitIt(
      async () => (await loadedCount()) === 47,
      "restore retains loaded paging depth instead of page-one collapse",
    );
    await archiveSearch().fill("late-needle");
    await archiveList().getByText(Arows[46].title, { exact: true }).waitFor();
    await picker.selectOption(B);
    assert.equal(await archiveSearch().inputValue(), "");
    await archiveList().getByText(Brows[0].title, { exact: true }).waitFor();
    assert.equal(await loadedCount(), 2);
    assert.equal(
      await archiveList().getByText(Arows[46].title, { exact: true }).count(),
      0,
    );
    await archiveSearch().fill("worktree-marker");
    await archiveList().getByText(Brows[0].title, { exact: true }).waitFor();
    await capture("03-wide-light-archive-project-filter");
    check(
      "Archive loaded titles only, explicit pagination, restore preserves filter and loaded depth, exact Rust ID, linked-project switch does not leak prior data",
      { archivedBefore: 48, archivedAfter: 47, restored: Arows[0].id },
    );

    await theme("dark");
    await section("shortcuts");
    await size(680, 700);
    const number = await page.evaluate(() => ({
      w: innerWidth,
      scroll: document.querySelector("[data-testid=settings-scroll]")
        .scrollWidth,
      available: document.querySelector("[data-testid=settings-scroll]")
        .clientWidth,
    }));
    assert(number.scroll <= number.available + 1, JSON.stringify(number));
    await by("settings-shortcut-search").fill("Cmd+K");
    await capture("04-narrow-dark-shortcut-search");
    await section("models");
    await by("model-management").waitFor();
    const modelGroup = settings().getByRole("group", {
      name: "模型与服务分类",
    });
    await modelGroup.getByRole("button", { name: "模型", exact: true }).click();
    await settings().getByRole("searchbox", { name: "搜索模型" }).waitFor();
    await modelGroup.getByRole("button", { name: "服务", exact: true }).click();
    await settings().getByTestId("model-management-add").waitFor();
    await section("display");
    await by("settings-diff-preview").waitFor();
    assert.equal(await settings().getByRole("tabpanel").count(), 1);
    await closeSettings();
    assert(!(await settings().isVisible()));
    check(
      "narrow dark no body overflow; Ariadne model and service routes and approved diff preview still usable",
    );
    assert.deepEqual(f.errors, []);
    assert.deepEqual(faults, []);
    assert.equal(await readFile(config, "utf8"), oldConfig);
    await writeFile(
      path.join(out, "results.json"),
      JSON.stringify(
        {
          checks,
          actualNpmDev: true,
          realRust: true,
          modelRequests: f.seen.length,
          sharedConfigUnchanged: true,
          physicalClipboardNotUsed: true,
        },
        null,
        2,
      ),
    );
    console.log(JSON.stringify({ checks: checks.length, out }));
  } catch (error) {
    console.error(error);
    if (page) await capture("failure").catch(() => {});
    throw error;
  } finally {
    if (app) await app.close().catch(() => {});
    await f.clean();
  }
}
await run();
