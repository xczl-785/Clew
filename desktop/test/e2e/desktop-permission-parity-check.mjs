// Uses actual Electron, Rust and persisted Thread permissions with an isolated model fixture.
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile, readdir } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { longQuestion, modelProbeQuestion, newFixture } from "./fixture.mjs";

const require = createRequire(import.meta.url);
const desktop = path.resolve(fileURLToPath(new URL("../..", import.meta.url)));
const fixture = await newFixture();
const config = path.join(fixture.home, ".clew", "config.json");
const threads = path.join(fixture.home, ".clew", "threads");
const originalConfig = await readFile(config, "utf8");
let app;

const savedModes = async () => {
  if (!existsSync(threads)) return new Map();
  const files = (
    await readdir(threads, { withFileTypes: true, recursive: true })
  ).filter((file) => file.isFile() && file.name.endsWith(".permissions.json"));
  const modes = await Promise.all(
    files.map(async (file) => {
      const saved = JSON.parse(
        await readFile(path.join(file.parentPath, file.name), "utf8"),
      );
      return [saved.thread_id, saved.mode];
    }),
  );
  return new Map(modes);
};

try {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [desktop, "--user-data-dir=" + fixture.userData],
    cwd: fixture.repo,
    env: fixture.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.profile)
        throw Error("unexpected profile");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { profile: fixture.userData, repo: fixture.repo },
  );
  const by = (testId) => page.getByTestId(testId);
  const label = (text) =>
    by("composer-permission").getByText(text, { exact: true }).waitFor();
  const choose = async (mode) => {
    await by("composer-permission").click();
    await by("composer-permission-option")
      .and(page.locator(`[data-value="${mode}"]`))
      .click();
  };
  const chooseFullAccess = async (accept) => {
    const opening = app.waitForEvent("window", { timeout: 5000 });
    await choose("full_access");
    const dialog = await opening;
    await dialog.waitForURL("**/confirmation.html");
    const button = dialog.locator(
      accept ? "#confirmation-accept" : "#confirmation-cancel",
    );
    await button.click().catch((error) => {
      if (!dialog.isClosed()) throw error;
    });
  };
  const send = async (text) => {
    await by("composer-input").fill(text);
    await by("send").click();
  };
  const reply = () => page.getByText("391", { exact: true }).waitFor();

  await by("project-open").click();
  await label("需要时询问");
  await chooseFullAccess(false);
  await label("需要时询问");
  assert.equal((await savedModes()).size, 0);

  await page.keyboard.press("Escape");
  await chooseFullAccess(true);
  await label("完全访问");
  assert.equal((await savedModes()).size, 0);
  assert.equal(await readFile(config, "utf8"), originalConfig);
  await send(modelProbeQuestion);
  await reply();
  const [[first, firstMode]] = await savedModes();
  assert.equal(firstMode, "full_access");

  await by("new-thread").click();
  await label("完全访问");
  await by("composer-model").click();
  await by("composer-profile-option")
    .and(page.locator('[data-value="qa-alternate"]'))
    .click();
  await by("composer-start-profile").waitFor({ state: "hidden" });
  await choose("ask");
  await label("需要时询问");
  await send(modelProbeQuestion);
  await reply();
  const both = await savedModes();
  assert.equal(both.size, 2);
  assert.equal(both.get(first), "full_access");
  const second = [...both.keys()].find((id) => id !== first);
  assert.equal(both.get(second), "ask");

  await by(`thread-${first}`).click();
  await label("完全访问");
  await send(longQuestion);
  await by("stop").waitFor();
  await choose("ask");
  await label("需要时询问");
  assert(
    await by("stop").isVisible(),
    "changing policy must leave the turn running",
  );
  fixture.releaseStream();
  await by("stop").waitFor({ state: "hidden" });
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  await label("需要时询问");
  assert.deepEqual(
    await savedModes(),
    new Map([
      [first, "ask"],
      [second, "ask"],
    ]),
  );
  assert.equal(await readFile(config, "utf8"), originalConfig);
  assert.deepEqual(fixture.errors, []);
  console.log("Desktop permission parity passed with the real Rust sidecar.");
} finally {
  await app?.close();
  await fixture.clean();
}
