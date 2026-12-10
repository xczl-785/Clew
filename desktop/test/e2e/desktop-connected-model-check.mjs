// Actual compiled Electron + Rust sidecar with a disposable loopback provider.
// CLEW_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-connected-model-check.mjs
import { releaseSession, releaseState } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import {
  navStreamQuestion,
  newFixture,
  receipt,
  usageQuestion,
} from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const require = createRequire(import.meta.url);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const packaged = process.env.CLEW_QA_PACKAGED;
const f = await newFixture();
const name = "Fixture Connected Alpha";
const updated = "Fixture Connected Beta";
const resumeInput = "QA: resume with the reported model.";
let app, page;
try {
  const configPath = path.join(f.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  const service = config.models.services.qa;
  service.reasoning = { dialect: "glm", supported_levels: ["high"] };
  const profile = config.models.profiles.qa;
  profile.display_name = name;
  profile.reasoning = { mode: "enabled", effort: "high" };
  await writeFile(configPath, JSON.stringify(config));
  app = await _electron.launch({
    executablePath: packaged || require("electron"),
    args: [
      ...(packaged ? [] : [desktop]),
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
    ],
    cwd: f.repo,
    env: f.env,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(9000);
  const problems = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.profile)
        throw Error("Unexpected user profile");
      const win = BrowserWindow.getAllWindows()[0];
      win.hide();
      win.setContentSize(1264, 720);
      dialog.showOpenDialog = async () => ({
        filePaths: [fixture.repo],
        canceled: false,
      });
    },
    { profile: f.userData, repo: f.repo },
  );
  const by = (id) => page.getByTestId(id);
  const model = by("composer-model");
  const effort = by("composer-reasoning");
  await by("project-open").click();
  const send = async (text) => {
    await by("composer-input").fill(text);
    await by("send").click();
  };
  await send(navStreamQuestion);
  await by("stop").waitFor();
  assert.match(await model.getAttribute("title"), new RegExp(name));
  assert.match(await effort.innerText(), /思考\s*高/);
  await model.click();
  assert.equal(
    await page
      .getByRole("dialog", { name: "模型配置" })
      .getByText(name, { exact: true })
      .count(),
    1,
  );
  assert.equal(await by("composer-start-profile").count(), 0);
  await page.keyboard.press("Escape");
  await effort.click();
  await page.getByText("最近采用：高", { exact: true }).waitFor();
  await page.keyboard.press("Escape");

  // Shared edits can refresh the display label next turn, not the root
  // conversation's already chosen reasoning level.
  profile.display_name = updated;
  profile.reasoning = { mode: "service_default" };
  await writeFile(configPath, JSON.stringify(config));
  assert.match(await model.getAttribute("title"), new RegExp(name));
  assert.match(await effort.innerText(), /思考\s*高/);
  f.advanceNavigationStream();
  f.finishNavigationStream();
  await by("stop").waitFor({ state: "hidden" });
  await page.getByText("NAVSTREAMFINISHED.", { exact: true }).waitFor();
  assert.match(await model.getAttribute("title"), new RegExp(name));

  await send(usageQuestion);
  await page
    .getByText("QA metered response complete.", { exact: true })
    .waitFor();
  assert.match(await model.getAttribute("title"), new RegExp(updated));
  assert.match(await effort.innerText(), /思考\s*高/);
  await effort.click();
  await page
    .getByText("最近采用：高", { exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  await releaseSession(page);
  await releaseState(page).waitFor({ state: "hidden" });
  assert.doesNotMatch(await model.getAttribute("title"), /最近采用/);
  await model.click();
  await page.getByRole("listbox", { name: "选择模型" }).waitFor();
  await page.keyboard.press("Escape");
  await send(resumeInput);
  await page.getByText(receipt, { exact: true }).waitFor();
  assert.match(await model.getAttribute("title"), new RegExp(updated));
  assert.match(await effort.innerText(), /思考\s*高/);
  for (const text of [navStreamQuestion, usageQuestion, resumeInput]) {
    assert.equal(f.seen.filter(({ user }) => user === text).length, 1);
  }
  assert.deepEqual(f.errors, []);
  assert.deepEqual(problems, []);
  console.log(
    "PASS connected applied model and effort, pending config isolation, next-turn label adoption, thread-owned effort after release and resume",
  );
} catch (error) {
  if (page) {
    console.error(
      JSON.stringify({
        seen: f.seen,
        providerErrors: f.errors,
        visibleEnd: (await page.locator("body").innerText()).slice(-600),
      }),
    );
  }
  throw error;
} finally {
  try {
    if (app) await app.close();
  } finally {
    await f.clean();
  }
}
