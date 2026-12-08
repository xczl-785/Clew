// Real desktop, synthetic empty projects and native directory selection override.
// Build and stage the sidecar normally, then:
// CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-project-switch-check.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const empty = "还没有可见会话";
let app;
try {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: f.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(9000);
  const faults = [];
  page.on("pageerror", (error) => faults.push(error.message));
  await app.evaluate(({ app, BrowserWindow }, profile) => {
    if (app.getPath("userData") !== profile) throw Error("Unexpected profile");
    const win = BrowserWindow.getAllWindows()[0];
    win.setContentSize(1264, 690);
  }, f.userData);

  const project = (root) =>
    page.getByRole("button", { name: path.basename(root), exact: true });
  async function register(root) {
    await app.evaluate(({ dialog }, filePath) => {
      dialog.showOpenDialog = async () => ({
        filePaths: [filePath],
        canceled: false,
      });
    }, root);
    await page.getByTestId("project-open").click();
    const button = project(root);
    await button.waitFor();
    const group = button.locator("xpath=ancestor::section[1]");
    await group
      .locator(".thread-list .sidebar-empty")
      .filter({ hasText: empty })
      .waitFor();
    await group
      .locator('.thread-list[aria-busy="true"]')
      .waitFor({ state: "hidden" });
    return {
      button,
      group,
      row: group.locator(".nav-project-wrap"),
      name: path.basename(root),
    };
  }

  const a = await register(f.repo);
  const b = await register(f.worktree);
  const menu = (target) =>
    target.row.getByRole("button", { name: "管理项目 " + target.name });
  const action = (name) => page.getByRole("menuitem", { name, exact: true });
  const expanded = (p) => p.button.getAttribute("aria-expanded");
  const composer = page.getByTestId("composer-input");
  const nameOf = (p) => p.button.getByText(p.name, { exact: true });
  const draft = "QA draft remains in the active project";
  await composer.fill(draft);

  async function checkRowDisclosure(target, active, width) {
    const before = await expanded(target);
    // Exercise the text first: the previous split control navigated immediately.
    await nameOf(target).click();
    assert.equal(
      await active.button.getAttribute("aria-current"),
      "true",
      "clicking the project name must fold/unfold, not navigate",
    );
    assert(before === "true" || before === "false");
    assert.equal(
      await target.button.getAttribute("aria-controls"),
      await target.group.locator(":scope > div[id]").getAttribute("id"),
    );
    const afterName = before === "true" ? "false" : "true";
    assert.equal(await expanded(target), afterName);
    assert.equal(
      await target.group.locator(".thread-list").isVisible(),
      afterName === "true",
    );

    await target.button.locator("svg").click();
    assert.equal(await expanded(target), before);
    const blank = await target.button.evaluate((button) => {
      const b = button.getBoundingClientRect();
      const label = [...button.querySelectorAll("span")].find(
        (s) => s.textContent === button.title,
      );
      const text = document.createRange();
      text.selectNodeContents(label);
      const x = b.right - 8;
      if (x <= text.getBoundingClientRect().right)
        throw Error("fixture requires blank space beyond the name");
      if (!button.contains(document.elementFromPoint(x, b.top + b.height / 2)))
        throw Error("blank hit point is outside the disclosure");
      return { x, y: b.top + b.height / 2 };
    });
    await page.mouse.click(blank.x, blank.y);
    assert.equal(await expanded(target), afterName);
    await target.button.focus();
    await page.keyboard.press("Space");
    assert.equal(await expanded(target), before);
    await page.keyboard.press("Enter");
    assert.equal(await expanded(target), afterName);

    // Menu and disclosure are sibling native buttons. Menu/refresh and
    // keyboard/context-menu dismissal must leave the expansion untouched.
    assert.equal(await target.button.locator("button").count(), 0);
    assert.equal(
      await menu(target)
        .locator("xpath=..")
        .evaluate((el) => el.querySelectorAll(":scope > button").length),
      2,
    );
    await menu(target).click();
    await action("刷新会话").waitFor();
    assert.equal(await expanded(target), afterName);
    await action("刷新会话").click();
    await action("刷新会话").waitFor({ state: "hidden" });
    assert.equal(await expanded(target), afterName);
    await nameOf(target).click({ button: "right" });
    await action("刷新会话").waitFor();
    assert.equal(await expanded(target), afterName);
    await page.keyboard.press("Escape");
    assert.equal(
      await target.button.evaluate((el) => el === document.activeElement),
      true,
    );
    await page.keyboard.press("Shift+F10");
    await action("刷新会话").waitFor();
    await page.keyboard.press("Escape");
    await page.keyboard.press("Tab");
    assert.equal(
      await menu(target).evaluate((el) => el === document.activeElement),
      true,
    );
    await page.keyboard.press("Enter");
    await action("打开项目").waitFor();
    await page.keyboard.press("Escape");
    assert.equal(await expanded(target), afterName);
    await target.button.focus();
    assert.equal(await active.button.getAttribute("aria-current"), "true");
    assert.equal(await composer.inputValue(), draft);
    assert.equal(await target.row.isVisible(), true);
    const artifactDir = process.env.CLEW_QA_SCREEN_DIR;
    if (artifactDir) {
      await mkdir(artifactDir, { recursive: true });
      await page.screenshot({
        path: path.join(artifactDir, `project-row-${width}.png`),
      });
    }
    console.log("PASS native project row", width, { before, afterName });
  }

  await checkRowDisclosure(a, b, "wide");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(660, 690),
  );
  if (!(await a.row.isVisible()))
    await page.getByRole("button", { name: "切换侧栏" }).click();
  await a.row.waitFor();
  await checkRowDisclosure(a, b, "narrow");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(1264, 690),
  );
  async function switchTo(target, platform) {
    await target.group.evaluate((group) => {
      const read = () => ({
        label: group.querySelector(".thread-list .sidebar-empty")?.textContent,
        busy:
          group.querySelector(".thread-list")?.getAttribute("aria-busy") ===
          "true",
      });
      const states = [read()];
      const frames = [];
      const snapshot = () => {
        const next = read(),
          last = states.at(-1);
        if (next.label !== last.label || next.busy !== last.busy)
          states.push(next);
      };
      const observer = new MutationObserver(snapshot);
      observer.observe(group, {
        childList: true,
        characterData: true,
        attributes: true,
        attributeFilter: ["aria-busy"],
        subtree: true,
      });
      let frameId;
      const frame = () => {
        const next = read();
        if (next.label !== frames.at(-1)) frames.push(next.label);
        frameId = requestAnimationFrame(frame);
      };
      frameId = requestAnimationFrame(frame);
      globalThis.projectSwitchProbe = {
        states,
        frames,
        stop: () => {
          observer.disconnect();
          cancelAnimationFrame(frameId);
        },
      };
    });
    await menu(target).click();
    await action("打开项目").click();
    // Be explicit about the activation and real directory re-read completing.
    await page.waitForFunction(() => {
      const { states } = globalThis.projectSwitchProbe;
      return states.some(({ busy }) => busy) && !states.at(-1).busy;
    });
    const trace = await page.evaluate(() => {
      const { states, frames, stop } = globalThis.projectSwitchProbe;
      stop();
      delete globalThis.projectSwitchProbe;
      return { states, frames };
    });
    assert.equal(await target.button.getAttribute("aria-current"), "true");
    console.log(platform, JSON.stringify(trace));
    assert(
      trace.states.every(({ label }) => label === empty),
      "Refreshing a known-empty catalog should not replace its label",
    );
  }

  await switchTo(a, "Native project switch");
  // Same renderer path with Windows geometry. This does not claim native
  // Windows controls or application behavior on a Windows host.
  await page.evaluate(() => {
    document.documentElement.dataset.cbaWindowChrome = "inline";
    document.documentElement.style.setProperty("--cba-caption-bottom", "32px");
    document.documentElement.style.setProperty("--cba-caption-right", "138px");
  });
  await switchTo(b, "Controlled Windows caption layout");
  assert.equal(
    await composer.inputValue(),
    draft,
    "project menu reopens the prior draft",
  );
  assert.deepEqual(faults, []);
  assert.deepEqual(f.errors, []);
  assert.equal(f.seen.length, 0);
} finally {
  if (app) await app.close();
  await f.clean();
}
