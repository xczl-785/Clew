import assert from "node:assert/strict";
import { mkdir, symlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const dir = "product/module/src";
const nestedRequest = "Inspect " + dir + " for QA.";
const fileInFolder = "entry-in-folder.txt";
const listed = "QA: the referenced directory listed successfully.";
const f = await newFixture({
  scriptTurn({ user, toolReply, msgs, emit }) {
    if (user !== nestedRequest) return false;
    if (!toolReply) {
      // Validate the exact path the renderer submitted, then use the ordinary
      // read-only tool to prove it resolves in the bound repository.
      emit(
        {
          role: "assistant",
          tool_calls: [
            {
              index: 0,
              id: "qa-directory",
              type: "function",
              function: {
                name: "list_files",
                arguments: JSON.stringify({ path: user.slice(8, -8) }),
              },
            },
          ],
        },
        "tool_calls",
      );
    } else {
      assert.match(msgs.at(-1).content, new RegExp(fileInFolder));
      emit({ role: "assistant", content: listed }, "stop");
    }
    return true;
  },
});
const out = process.env.CBA_RENDERER_OUTPUT;
let app, page;
const picker = () => page.locator(".ext-candidate-card");
const paths = () => page.getByRole("listbox", { name: "项目路径候选" });
const skills = () => page.getByRole("listbox", { name: "技能候选" });
const input = () => page.getByTestId("composer-input");
const rects = () =>
  page
    .locator(".composer.composer-surface")
    .evaluate((form) =>
      [
        form,
        form.querySelector("textarea"),
        form.querySelector(".compose-bar"),
      ].map((el) => el.getBoundingClientRect().toJSON()),
    );
const chooseAt = async (text, position = text.length) => {
  await input().focus();
  await input().fill(text);
  await input().evaluate((textarea, offset) => {
    textarea.setSelectionRange(offset, offset);
    textarea.dispatchEvent(new Event("select"));
  }, position);
};
async function shot(name) {
  if (!out) return;
  await mkdir(out, { recursive: true });
  await page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
  });
}
async function placed() {
  const viewport = await page.evaluate(() => [innerWidth, innerHeight]);
  const [form] = await rects();
  const r = await picker().boundingBox();
  const header = await page.locator(".conversation .thread-head").boundingBox();
  assert(
    r && r.y >= (header ? header.y + header.height : 0) && r.x >= 0,
    "popup clipped or covers the conversation header",
  );
  assert(r.x + r.width <= viewport[0], "popup overflows horizontally");
  assert(
    r.y + r.height <= form.top - 4,
    "popup must be above, never inside the composer",
  );
  return rects();
}
async function size(width, height, scheme) {
  await app.evaluate(
    ({ BrowserWindow }, [w, h]) =>
      BrowserWindow.getAllWindows()[0].setContentSize(w, h),
    [width, height],
  );
  await page.emulateMedia({ colorScheme: scheme });
  await page.waitForFunction(
    ([w, h]) => innerWidth === w && innerHeight === h,
    [width, height],
  );
}
try {
  await mkdir(path.join(f.repo, dir), { recursive: true });
  await writeFile(path.join(f.repo, dir, fileInFolder), "");
  await mkdir(path.join(f.repo, "CodebaseAgent"));
  await mkdir(path.join(f.repo, "codebaseagent-cache"));
  await writeFile(path.join(f.repo, ".gitignore"), "codebaseagent-cache/\n");
  await mkdir(path.join(f.repo, "docs", "dev"), { recursive: true });
  await writeFile(
    path.join(f.repo, "docs", "dev", "codebase-agent-integration.md"),
    "",
  );
  for (let n = 0; n < 14; n++) {
    const name = "qa-test-case-" + n;
    const folder = path.join(f.repo, ".agents", "skills", name);
    await mkdir(folder, { recursive: true });
    await writeFile(
      path.join(folder, "SKILL.md"),
      "---\nname: " +
        name +
        "\ndescription: An additional synthetic result.\n---\nQA test only.\n",
    );
  }
  // More matches than the 8-item limit; the nested exact folder must not be
  // lost behind short, unrelated filenames.
  for (let n = 0; n < 12; n++)
    await writeFile(path.join(f.repo, "src" + n), "");
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      fileURLToPath(new URL("../..", import.meta.url)),
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(7000);
  const pageErrors = [];
  page.on("pageerror", (e) => pageErrors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, data) => {
      if (app.getPath("userData") !== data.userData)
        throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [data.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  await size(1320, 840, "light");
  await page.getByTestId("project-open").click();

  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  const visible = await placed();
  await shot("01-at-folder-wide-light");
  await input().press("Escape");
  await picker().waitFor({ state: "hidden" });
  assert.deepEqual(await rects(), visible);
  assert.equal(await input().inputValue(), "@codebaseagent");
  assert.equal(await f.seen.length, 0);

  await chooseAt("Inspect @SRC for QA.", "Inspect @SRC".length);
  await paths().getByRole("option").first().waitFor();
  assert.equal(
    await paths().getByRole("option").first().getAttribute("aria-label"),
    dir,
  );
  assert(
    (await paths()
      .getByRole("option", { name: /^src\d+$/ })
      .count()) > 0,
  );
  await input().press("Tab");
  assert.equal(await input().inputValue(), nestedRequest);
  assert.equal(f.seen.length, 0);
  await page.getByTestId("send").click();
  await page.getByText(listed, { exact: true }).waitFor();
  assert(
    f.seen.some((record) => record.user === nestedRequest && record.toolReply),
  );
  console.log(
    "PASS exact folders survive the result cap; normal submit and read-only listing use selected path",
  );

  // Attached-session worker also ranks an exact path, with trailing slash.
  await chooseAt("@PRODUCT/MODULE/SRC/");
  await paths().getByRole("option").first().waitFor();
  assert.equal(
    await paths().getByRole("option").first().getAttribute("aria-label"),
    dir,
  );
  const seen = f.seen.length;
  await input().press("Enter");
  assert.equal(await input().inputValue(), dir + " ");
  assert.equal(f.seen.length, seen);

  if (process.platform !== "win32")
    await symlink(f.root, path.join(f.repo, "codebaseagent-link"), "dir");
  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-cache", exact: true })
      .count(),
    0,
  );
  await input().press("F9");
  await paths()
    .getByRole("option", { name: "codebaseagent-cache", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-link", exact: true })
      .count(),
    0,
  );
  await input().press("Escape");
  await chooseAt("@");
  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-cache", exact: true })
      .count(),
    0,
  );
  await input().press("Escape");

  await size(690, 530, "dark");
  const navMask = page.getByRole("button", { name: "关闭侧栏", exact: true });
  if (await navMask.isVisible()) await navMask.click();
  const multiline =
    Array.from({ length: 20 }, (_, i) => "Unsent draft line " + i).join("\n") +
    "\n$qa";
  await chooseAt(multiline);
  await skills().getByRole("option").first().waitFor();
  await size(680, 510, "dark");
  const narrow = await placed();
  assert(await skills().evaluate((box) => box.scrollHeight > box.clientHeight));
  await input().press("ArrowUp");
  assert(await skills().evaluate((box) => box.scrollTop > 0));
  await shot("02-skill-narrow-dark");
  await input().press("Escape");
  await picker().waitFor({ state: "hidden" });
  assert.deepEqual(await rects(), narrow);
  assert.equal(await input().inputValue(), multiline);
  await chooseAt("$qa-w");
  await skills().getByRole("option").first().waitFor();
  await input().evaluate((el) => {
    el.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    el.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        isComposing: true,
        bubbles: true,
      }),
    );
  });
  await picker().waitFor({ state: "hidden" });
  assert.equal(await input().inputValue(), "$qa-w");
  assert.equal(f.seen.length, seen);
  await input().evaluate((el) =>
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
  );
  await skills().getByRole("option").first().waitFor();
  await input().press("Enter");
  assert.equal(await input().inputValue(), "$qa-workflow ");
  assert.equal(f.seen.length, seen);
  assert.equal(
    await input().evaluate((el) => el === document.activeElement),
    true,
  );
  console.log(
    "PASS picker is outside composer; no reflow, scope or keyboard regression",
  );
  assert.deepEqual(pageErrors, []);
  assert.deepEqual(f.errors, []);
} catch (error) {
  if (page) await shot("failure").catch(() => {});
  throw error;
} finally {
  if (app) await app.close();
  await f.clean();
}
