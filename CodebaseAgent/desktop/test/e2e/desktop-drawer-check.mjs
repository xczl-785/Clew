// Deterministic native keyboard behavior. Only the native folder selection
// result is prefilled; all focus/input/keyboard/resize goes to the real app.
import assert from "node:assert/strict";
import { mkdir, readdir, readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import path from "node:path";

function option(name) {
  const at = process.argv.indexOf(name);
  return at < 0 ? undefined : process.argv[at + 1];
}
const executablePath = option("--packaged"),
  fixtureDir = option("--fixtures");
const artifacts = option("--artifacts");
assert.equal(process.platform, "darwin", "repeat on the native graphical Mac");
assert(
  path.isAbsolute(executablePath ?? "") && path.isAbsolute(fixtureDir ?? ""),
);
assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
assert(!artifacts || path.isAbsolute(artifacts));
const req = createRequire(path.resolve(fixtureDir, "../../package.json"));
const { _electron } = req("playwright-core");
const { newFixture, receipt } = await import(
  pathToFileURL(path.join(fixtureDir, "fixture.mjs"))
);
const f = await newFixture();
const events = [];
let app, page;
const errors = [];
const by = (id) => page.getByTestId(id);
const toggle = () =>
  page.getByRole("button", { name: "切换侧栏", exact: true });
const drawer = () => page.getByRole("navigation", { name: "项目与会话" });
const composer = () => by("composer-input");
const timeline = () => page.getByLabel("会话记录", { exact: true });
const report = (label, details = {}) => {
  events.push(label);
  console.log("PASS", label, JSON.stringify(details));
};
const readDraft = () => composer().inputValue();
const seen = (input) => f.seen.filter((e) => e.user === input).length;
async function screenshot(label) {
  if (!artifacts) return;
  await mkdir(artifacts, { recursive: true });
  await page.screenshot({
    path: path.join(artifacts, label + ".png"),
    animations: "disabled",
  });
}
async function contentSize(w, h = 760) {
  await app.evaluate(
    ({ BrowserWindow }, [width, height]) =>
      BrowserWindow.getAllWindows()[0].setContentSize(width, height),
    [w, h],
  );
  await page.waitForFunction((width) => window.innerWidth === width, w);
}
async function waitFocus(label, includeToggle = true, includeComposer = true) {
  try {
    await page.waitForFunction(
      ({ includeToggle, includeComposer }) => {
        const el = document.activeElement;
        return (
          !!el &&
          ((includeToggle && el.matches(".sidebar-toggle")) ||
            (includeComposer && el.matches('[data-testid="composer-input"]')) ||
            el.matches(
              '[aria-label="对话"][tabindex="-1"], [data-testid="conversation-title"][tabindex="-1"]',
            ))
        );
      },
      { includeToggle, includeComposer },
      { timeout: 2500 },
    );
  } catch (e) {
    const focus = await page.evaluate(() =>
      (document.activeElement?.outerHTML ?? "").slice(0, 340),
    );
    throw Error(label + " lost focus to " + focus, { cause: e });
  }
}
async function focusInsideDrawer(label) {
  await page
    .waitForFunction(
      () => {
        const el = document.activeElement;
        if (!el) return false;
        const nav = document.querySelector('[aria-label="项目与会话"]');
        const modal = nav?.closest("[aria-modal=true]");
        return !!(
          nav?.contains(el) ||
          modal?.contains(el) ||
          el.matches(".sidebar-toggle")
        );
      },
      null,
      { timeout: 2500 },
    )
    .catch(async (e) => {
      const active = await page.evaluate(() =>
        (document.activeElement?.outerHTML ?? "").slice(0, 420),
      );
      throw Error(label + " left focus outside the side panel: " + active, {
        cause: e,
      });
    });
}
async function submit(input) {
  await composer().fill(input);
  await page.keyboard.press("Enter");
  await timeline().getByText(input, { exact: true }).waitFor();
  await timeline().getByText(receipt, { exact: true }).last().waitFor();
  const release = by("release-session");
  await release.waitFor();
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="release-session"]');
    return el && !el.disabled;
  });
}
async function durableId(input) {
  const threads = path.join(f.home, ".cba", "threads");
  for (const shard of await readdir(threads, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    const matching = await readdir(path.join(threads, shard.name));
    for (const item of matching) {
      if (!item.endsWith(".jsonl")) continue;
      const raw = await readFile(path.join(threads, shard.name, item), "utf8");
      if (raw.trim().includes(input))
        return JSON.parse(raw.split("\n")[0]).thread_id;
    }
  }
  throw Error("missing durable isolated history: " + input);
}
async function openNarrowFromComposer() {
  if ((await toggle().getAttribute("aria-expanded")) === "true")
    await toggle().click();
  await composer().click();
  await page.keyboard.press("Meta+b");
  await drawer().waitFor();
  assert.equal(await toggle().getAttribute("aria-expanded"), "true");
  await page.locator('[data-nav-drawer="true"]').waitFor();
  await drawer().evaluate(async (el) => {
    for (let i = 0; i < 20 && el !== document.activeElement; i++)
      await new Promise(requestAnimationFrame);
    if (el !== document.activeElement)
      throw Error(
        "open narrow Drawer should focus its noninteractive nav landmark",
      );
  });
}
async function closeDrawerViaEscape() {
  await page.keyboard.press("Escape");
  await drawer().waitFor({ state: "hidden" });
  await waitFocus(
    "Escape should give focus back to the invoking composer or nav toggle",
  );
}

try {
  app = await _electron.launch({
    executablePath,
    args: ["--user-data-dir=" + f.userData],
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
    cwd: f.repo,
    timeout: 22000,
  });
  page = await app.firstWindow({ timeout: 15000 });
  page.setDefaultTimeout(7500);
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      filePaths: [repo],
      canceled: false,
    });
  }, f.repo);
  await by("project-open").click();
  const firstInput = "QA drawer target thread.";
  const currentInput = "QA composer thread before opening drawer.";
  await submit(firstInput);
  const firstId = await durableId(firstInput);
  await by("release-session").click();
  await by("new-thread").first().click();
  await submit(currentInput);
  const currentId = await durableId(currentInput);
  assert.notEqual(currentId, firstId);
  await by("release-session").click();
  await contentSize(710);
  if ((await toggle().getAttribute("aria-expanded")) === "true")
    await toggle().click();

  const kept = "QA original draft for blocked background Enter.";
  await composer().fill(kept);
  // Same narrow width: Review is a dock and does not make the conversation inert.
  await by("review-toggle").click();
  const review = page.getByRole("complementary", { name: "改动审阅" });
  await review.waitFor();
  assert(await composer().isEnabled());
  await composer().click();
  await page.keyboard.type("!");
  assert.equal(await readDraft(), kept + "!");
  await composer().fill(kept);
  report(
    "narrow review remains a normal dock: the composer is still keyboard-editable",
  );

  await openNarrowFromComposer();
  await screenshot("01-710-modal-sidebar-with-review");
  const requestsBefore = f.seen.length;
  // There is no valid reason for a shortcut or a script to send focus through
  // a modal background; check the write target remains unreachable as well.
  await composer().evaluate((el) => el.focus());
  await focusInsideDrawer("background textarea focus is refused");
  await page.keyboard.press("Meta+f");
  assert(
    !(await by("thread-find-input").isVisible()),
    "find opened in workspace hidden by drawer",
  );
  assert.equal(await toggle().getAttribute("aria-expanded"), "true");
  // The initially focused drawer landmark is noninteractive; keyboard Enter
  // from here is not intended to activate a foreground button.
  assert(await drawer().evaluate((el) => el === document.activeElement));
  await page.keyboard.type("QA blocked typing");
  await page.keyboard.press("Enter");
  assert.equal(await readDraft(), kept, "typing leaked into background draft");
  assert.equal(
    f.seen.length,
    requestsBefore,
    "hidden composer issued a real provider request",
  );
  assert.equal(seen(kept), 0);
  // Traverse the whole ring in each direction, not just the first safe link.
  const cycle =
    3 +
    (await drawer().evaluate(
      (el) =>
        [
          ...el.querySelectorAll(
            "button, input, textarea, a[href], [tabindex]",
          ),
        ].filter(
          (node) =>
            node.tabIndex >= 0 &&
            !node.disabled &&
            node.getClientRects().length,
        ).length,
    ));
  for (const key of [
    ...Array(cycle).fill("Tab"),
    ...Array(cycle).fill("Shift+Tab"),
  ]) {
    await page.keyboard.press(key);
    await focusInsideDrawer(key);
  }
  report(
    "while Drawer is open at 710 px, Tab wraps and typing/Enter/Meta+F cannot enter the background",
  );

  const projectMenu = drawer().getByRole("button", { name: /^管理项目 / });
  await projectMenu.click();
  const rowMenu = drawer().getByRole("menu");
  await rowMenu.waitFor();
  await page.keyboard.press("Escape");
  await rowMenu.waitFor({ state: "hidden" });
  assert(
    await drawer().isVisible(),
    "Esc should close the foreground row menu first",
  );
  await closeDrawerViaEscape();
  assert(
    await review.isVisible(),
    "Escape closed the review before the active drawer",
  );
  assert.equal(await readDraft(), kept);
  assert.equal(seen(kept), 0);
  await composer().click();
  await page.keyboard.press("Enter");
  await timeline().getByText(kept, { exact: true }).waitFor();
  await composer().evaluate((el) => el.blur());
  await by("release-session").waitFor();
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="release-session"]');
    return el && !el.disabled;
  });
  assert.equal(
    seen(kept),
    1,
    "one ordinary submission after Esc needs one provider request",
  );
  report(
    "Escape closes only the Drawer, restores usable focus and retains a draft that submits once",
  );
  await by("release-session").click();

  await openNarrowFromComposer();
  await by("thread-" + firstId).click();
  await drawer().waitFor({ state: "hidden" });
  await timeline().getByText(firstInput, { exact: true }).waitFor();
  await waitFocus(
    "narrow thread selection should close Drawer and restore meaningful focus",
  );
  assert.equal(seen(firstInput), 1, "navigation restarted the thread");
  report(
    "selecting an existing conversation closes the narrow Drawer and doesn't reopen a writer",
  );

  const wideDraft = "QA draft while returning to the full-width rail.";
  await composer().fill(wideDraft);
  await openNarrowFromComposer();
  await contentSize(820);
  assert(
    await drawer().isVisible(),
    "a width change should not discard the Desktop rail preference",
  );
  await composer().click();
  assert(await composer().evaluate((el) => el === document.activeElement));
  await composer().evaluate((el) =>
    el.setSelectionRange(el.value.length, el.value.length),
  );
  await page.keyboard.type("!");
  assert.equal(await readDraft(), wideDraft + "!");
  await screenshot("02-820-docked-sidebar-restores-compose");
  assert.equal(seen(wideDraft), 0);
  report(
    "crossing 750 px returns the modal rail to a normal dock and restores keyboard interaction",
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(JSON.stringify({ mode: "packaged-native", events }));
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
    await screenshot("failure").catch(() => {});
  }
  throw e;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
