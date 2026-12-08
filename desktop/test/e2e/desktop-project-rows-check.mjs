import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createRequire } from "node:module";
import { mkdir } from "node:fs/promises";
import { promisify } from "node:util";
import { pathToFileURL } from "node:url";
import path from "node:path";

const get = (name) =>
  process.argv.includes(name)
    ? process.argv[process.argv.indexOf(name) + 1]
    : "";
const fixtures = get("--fixtures"),
  appPath = get("--packaged"),
  bin = get("--cli"),
  artifacts = get("--artifacts");
assert.equal(process.platform, "darwin");
assert(
  [
    fixtures,
    bin,
    process.env.CLEW_QA_TMPDIR,
    ...(appPath ? [appPath] : []),
  ].every((v) => v && path.isAbsolute(v)),
);
const desktop = path.resolve(fixtures, "../..");
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
const { newFixture } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs"))
);
const f = await newFixture();
const run = promisify(execFile);
const evidence = [];
const errors = [];
let app, page;
const by = (id) => page.getByTestId(id);
const nav = () => page.getByRole("navigation", { name: "项目与会话" });
const composer = () => by("composer-input");
const thread = (id) => nav().getByTestId("thread-" + id);
const history = () => page.getByLabel("会话记录", { exact: true });
const show = (text, extra = {}) => {
  evidence.push(text);
  console.log("PASS", text, JSON.stringify(extra));
};
async function cli(repo, text) {
  const { stdout } = await run(
    "python3",
    [path.join(fixtures, "cli-lifecycle-pty.py"), bin, repo, text],
    { cwd: repo, env: f.env, timeout: 23000 },
  );
  const result = JSON.parse(stdout);
  assert(
    result.realTui && result.exitCode === 0 && result.recordsCreated === 1,
  );
  return result.threadId;
}
async function book(repo) {
  const b = nav().getByRole("button", {
    name: path.basename(repo),
    exact: true,
  });
  await b.waitFor();
  const id = (await b.getAttribute("data-testid")).slice("project-".length);
  return { button: b, menu: by("project-menu-" + id) };
}
const expanded = (p) =>
  p.button.getAttribute("aria-expanded").then((x) => x === "true");
async function ensureOpen(p) {
  if (!(await expanded(p))) await p.button.click();
}
const draft = () => composer().inputValue();
async function shot(name) {
  if (!artifacts) return;
  await mkdir(artifacts, { recursive: true });
  await page.screenshot({
    path: path.join(artifacts, name + ".png"),
    animations: "disabled",
  });
}
const aInput = "QA independent existing conversation A.";
const bInput = "QA independent existing conversation B.";
const aDraft = "QA unsent draft in project A.";
const bDraft = "QA unsent draft in project B.";
try {
  const a = await cli(f.repo, aInput),
    b = await cli(f.worktree, bInput);
  app = await _electron.launch({
    executablePath: appPath || require("electron"),
    args: [...(appPath ? [] : [desktop]), "--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(8500);
  page.on("pageerror", (e) => errors.push(e.message));
  const A = await book(f.repo),
    B = await book(f.worktree);
  await ensureOpen(A);
  await thread(a).click();
  await history().getByText(aInput, { exact: true }).waitFor();
  await composer().fill(aDraft);
  assert(await expanded(A));
  // An arrow operates only on the nearby section, including from keyboard.
  if (await expanded(B)) await B.button.click();
  await B.button.focus();
  await page.keyboard.press("Space");
  await thread(b).waitFor();
  assert((await expanded(A)) && (await expanded(B)));
  assert.equal(await A.button.getAttribute("aria-current"), "true");
  assert.equal(await thread(a).getAttribute("aria-current"), "page");
  assert.equal(await draft(), aDraft);
  await A.button.click();
  await thread(a).waitFor({ state: "hidden" });
  assert(await expanded(B));
  assert(await history().getByText(aInput, { exact: true }).isVisible());
  assert.equal(await draft(), aDraft);
  await ensureOpen(A);
  await thread(b).click();
  await history().getByText(bInput, { exact: true }).waitFor();
  assert((await expanded(A)) && (await expanded(B)));
  assert.equal(await B.button.getAttribute("aria-current"), "true");
  await composer().fill(bDraft);
  await thread(a).click();
  await history().getByText(aInput, { exact: true }).waitFor();
  assert.equal(await draft(), aDraft);
  await B.menu.click();
  await page.getByRole("menuitem", { name: "打开项目", exact: true }).click();
  await history().getByText(bInput, { exact: true }).waitFor();
  assert.equal(await draft(), bDraft);
  assert((await expanded(A)) && (await expanded(B)));
  show(
    "real projects both expand independently; toggles never switch active thread or mutate either draft",
  );

  const cText = "QA third conversation saved by independent ordinary CLI.";
  const c = await cli(f.worktree, cText);
  const watch = performance.now();
  await thread(c).waitFor({ timeout: 13000 });
  assert.equal(await thread(c).count(), 1);
  assert((await expanded(A)) && (await expanded(B)));
  assert.equal(await thread(b).getAttribute("aria-current"), "page");
  assert.equal(await draft(), bDraft);
  show(
    "external CLI append of a new conversation refreshes the current project, preserving both open rows and draft",
    { visibleMs: Math.round(performance.now() - watch) },
  );
  const later = await cli(
    f.repo,
    "QA external new thread in another expanded project",
  );
  await A.button.click();
  await thread(a).waitFor({ state: "hidden" });
  await A.button.click();
  await thread(later).waitFor();
  assert((await expanded(A)) && (await expanded(B)));
  assert.equal(await thread(b).getAttribute("aria-current"), "page");
  assert.equal(await draft(), bDraft);
  show(
    "reopening a noncurrent project reloads its real CLI history but does not change the selected thread or draft",
  );
  await shot("01-two-projects-open-with-current-history");
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    JSON.stringify({
      mode: appPath ? "packaged-native" : "source-native",
      evidence,
    }),
  );
} catch (e) {
  if (page) {
    console.error(
      "UI:",
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-4500),
    );
    await shot("failure").catch(() => {});
  }
  throw e;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
