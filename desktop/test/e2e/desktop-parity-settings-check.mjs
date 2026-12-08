// Actual isolated Electron + staged Rust. No real account or external model.
import assert from "node:assert/strict";
import { mkdir, readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { _electron } from "playwright-core";
import { newFixture, modelProbeQuestion } from "./fixture.mjs";
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const f = await newFixture(),
  require = createRequire(import.meta.url),
  desktop = fileURLToPath(new URL("../..", import.meta.url));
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
  page.setDefaultTimeout(20000);
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, f) => {
      if (app.getPath("userData") !== f.userData) throw Error("not fixture");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [f.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await by("composer-input").waitFor();
  const skills = page.getByRole("dialog", { name: "技能" });
  const openSkills = async () => {
    await by("composer-add").click();
    await by("composer-skills").click();
    await skills.waitFor();
  };
  await by("composer-input").fill("local draft $qa-");
  await page.getByRole("option").filter({ hasText: "qa-workflow" }).click();
  await openSkills();
  await skills
    .getByRole("button", { name: "清除草稿技能引用", exact: true })
    .click();
  await page.keyboard.press("Escape");
  assert.equal(
    (await by("composer-input").inputValue()).includes("$qa-workflow"),
    false,
  );
  await openSkills();
  const row = skills.locator("li").filter({ hasText: "qa-workflow" });
  await row.getByRole("switch").click();
  await row.getByRole("switch", { checked: false }).waitFor();
  let config = JSON.parse(
    await readFile(path.join(f.home, ".clew/config.json"), "utf8"),
  );
  assert(
    config.skills.disabled.some((p) => p.includes("/qa-workflow")),
    "exact disabled identity persisted",
  );
  await row.getByRole("switch").click();
  await row.getByRole("switch", { checked: true }).waitFor();
  await page.keyboard.press("Escape");
  await by("composer-input").fill(modelProbeQuestion);
  await by("send").click();
  await page.getByText("391", { exact: true }).waitFor();
  await openSkills();
  await skills
    .getByRole("button", { name: "刷新当前会话技能", exact: true })
    .click();
  await skills.getByText("当前会话技能已刷新。", { exact: true }).waitFor();
  const output = process.env.CLEW_RENDERER_OUTPUT;
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: output + "/mac-skills-native.png" });
  }
  await page.keyboard.press("Escape");
  await by("settings").click();
  await by("settings-page")
    .locator('[aria-controls="cba-settings-panel-models"]')
    .click();
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  await page.getByText(/当前账号登录通道仅支持 Windows/).waitFor();
  assert.equal(
    await page
      .getByRole("button", { name: "使用 ChatGPT 登录", exact: true })
      .count(),
    0,
  );
  if (output)
    await page.screenshot({ path: output + "/mac-account-native.png" });
  await by("settings-back").click();
  await by("settings").click();
  await by("settings-page")
    .locator('[aria-controls="cba-settings-panel-mcp"]')
    .click();
  await page
    .getByText("当前会话尚未发布 MCP 工具。", { exact: true })
    .waitFor();
  assert.equal(
    f.seen.filter((r) => r.user === modelProbeQuestion).length,
    1,
    "settings actions do not sample model",
  );
  assert.deepEqual(errors, []);
  console.log(
    "Actual Mac Electron + Rust: exact skill policy disk write/readback, bound reference clear, idle session refresh, unsupported-account guard, empty live MCP directory, no extra model calls passed.",
  );
} finally {
  if (app) await app.close();
  await f.clean();
}
