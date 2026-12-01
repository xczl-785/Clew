// Real desktop, synthetic empty projects and native directory selection override.
// Build and stage the sidecar normally, then:
// CBA_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-project-switch-check.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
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
    win.hide();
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
    return { button, group };
  }

  const a = await register(f.repo);
  const b = await register(f.worktree);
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
    await target.button.click();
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
  assert.deepEqual(faults, []);
  assert.deepEqual(f.errors, []);
  assert.equal(f.seen.length, 0);
} finally {
  if (app) await app.close();
  await f.clean();
}
