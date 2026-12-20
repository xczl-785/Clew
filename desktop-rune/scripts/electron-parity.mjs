// Run against an isolated BUILT Electron checkout at the spike's original
// renderer revision, with the same staged Clew CLI as the Rune fixture.
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

const [deskArg, outArg, scheme = "light"] = process.argv.slice(2);
if (!deskArg || !outArg) throw Error("Usage: node electron-parity.mjs BUILT_DESKTOP OUT light|dark");
const desktop = path.resolve(deskArg), out = path.resolve(outArg);
const requireDesktop = createRequire(path.join(desktop, "package.json"));
const { _electron } = requireDesktop("playwright-core");
const { newFixture } = await import(pathToFileURL(path.join(desktop, "test/e2e/fixture.mjs")));
import {question, answer, longQuestion, longAnswer} from "./parity-fixture.mjs";
const f = await newFixture({
  scriptTurn({user, emit}) {
    if (user !== question && user !== longQuestion) return false;
    emit({role: "assistant", content: user === longQuestion ? longAnswer : answer}, "stop");
    return true;
  },
  scriptTitle({emit}) {
    emit({role: "assistant", content: "Workspace file review"}, "stop");
    return true;
  }
});
let app;
try {
  await mkdir(out, {recursive:true});
  await writeFile(path.join(f.home, ".clew", "settings.json"), JSON.stringify({schema_version: 1, ui: {language: "en"}}));
  await mkdir(path.join(f.repo, "src"));
  await writeFile(path.join(f.repo, "src/main.rs"), "fn old() {}\n");
  await writeFile(path.join(f.repo, "README.md"), "# Fixture\n");
  f.git("add", "src/main.rs", "README.md");
  f.git("-c", "user.name=Clew QA", "-c", "user.email=qa@example.invalid", "commit", "-m", "Fixture sources");
  await writeFile(path.join(f.repo, "src/main.rs"), "fn main() {}\n");
  const userdata = path.join(f.root, "electron-parity");
  app = await _electron.launch({
    executablePath: requireDesktop("electron"), args: [desktop, "--user-data-dir=" + userdata],
    cwd: f.repo, env: f.env,
  });
  const page = await app.firstWindow();
  const by = id => page.getByTestId(id);
  page.setDefaultTimeout(20000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  await by("project-open").waitFor();
  await app.evaluate(({app, BrowserWindow, dialog}, {userdata, repo}) => {
    if (app.getPath("userData") !== userdata) throw Error("Fixture is not isolated");
    BrowserWindow.getAllWindows()[0].setContentSize(1200, 800);
    dialog.showOpenDialog = async () => ({ filePaths: [repo], canceled: false });
  }, { userdata, repo: f.repo });
  await page.emulateMedia({colorScheme: scheme});
  await page.waitForFunction(() => innerWidth === 1200 && innerHeight === 800);
  const send = async text => {
    await by("composer-input").fill(text);
    await by("send").click();
  };
  const renderedAnswer = () => page.getByText("The project is ready to review.", {exact:true}).last().waitFor();
  const shot = async name => {
    // Move away from stateful controls unless the scene deliberately tests them.
    await page.mouse.move(1, 400);
    await page.screenshot({path: path.join(out, `electron-${name}.png`), scale: "device", animations: "disabled"});
  };
  await by("project-open").click();
  await send(question);
  await renderedAnswer();
  await by("right-workspace-toggle").click();
  await by("right-workspace").getByRole("button", {name: "Files", exact: true}).click();
  await by("workspace-tree").waitFor();
  await shot("three-panes");
  const geometry = await page.evaluate(() => {
    const selectors = ["nav", ".conversation", ".right-workspace", ".thread-head", ".composer-surface", ".code-block", ".message.user", ".nav-primary", ".project-list", ".workspace-tree-heading", ".workspace-tree-filter", ".workspace-tree-scroll", ".workspace-directory button"];
    return {
      viewport: [innerWidth, innerHeight, devicePixelRatio],
      nodes: selectors.map(selector => {
        const node = document.querySelector(selector);
        if (!node) return {selector, absent: true};
        const rect = node.getBoundingClientRect(), css = getComputedStyle(node);
        return {selector, rect: [rect.x, rect.y, rect.width, rect.height], fill: css.backgroundColor,
          color: css.color, border: css.borderTopColor, radius: css.borderRadius, font: css.font,
          padding: css.padding, gap: css.gap };
      })
    };
  });
  const files = by("workspace-tree");
  await files.getByRole("button", {name: "src", exact: true}).click();
  await files.getByRole("button", {name: "main.rs", exact: true}).waitFor();
  await shot("files-expanded");
  await files.getByRole("button", {name: "src", exact: true}).click();
  const filter = files.getByRole("searchbox", {name: "Find files"});
  await filter.fill("src/main.rs");
  await files.getByRole("button", {name: /main.rs/}).first().waitFor();
  await shot("files-search");
  await filter.fill("");
  await filter.blur();
  await page.getByRole("button", {name: "Edit sent message", exact: true}).click();
  await by("sent-message-edit-input").waitFor();
  await shot("inline-edit");
  await page.getByRole("button", {name: "Cancel edit", exact: true}).click();
  await page.getByRole("button", {name: /Find conversations/}).click();
  await page.getByRole("textbox", {name: "Title or original question"}).fill("Review this workspace.");
  await by("session-search-results").getByRole("button", {name: /Review this workspace/}).first().waitFor();
  await shot("session-search");
  await page.keyboard.press("Escape");
  const toggleFind = by("thread-find-toggle");
  if (await toggleFind.count()) {
    await toggleFind.click();
    await page.locator(".thread-find input").fill("println!");
    await by("thread-find-count").getByText("1 / 1").waitFor();
    await shot("thread-find");
    await page.keyboard.press("Escape");
  }
  await by("review-toggle").click();
  await by("review-file").filter({hasText: "main.rs"}).first().click();
  await by("right-workspace").getByLabel("File diff", {exact: true}).waitFor();
  await shot("changes");
  geometry.changes = await page.evaluate(() => [".review-bar",".review-scope",".review-file-list",".review-file-option",".review-diff-header",".review-code",".review-line"].map(selector => {
    const node = document.querySelector(selector);
    const rect = node.getBoundingClientRect();
    const css = getComputedStyle(node);
    return {selector,rect:[rect.x,rect.y,rect.width,rect.height],font:css.font,fill:css.backgroundColor,padding:css.padding,gap:css.gap};
  }));
  await writeFile(path.join(out, "electron-geometry.json"), JSON.stringify(geometry, null, 2) + "\n");
  await page.getByRole("button", {name: "New conversation", exact: true}).first().click();
  await send("QA: patch the review fixture.");
  await by("approve-once").waitFor();
  await shot("approval");
  await by("approve-once").click();
  await by("approve-once").waitFor({state:"hidden"});
  await page.getByRole("button", {name: "New conversation", exact: true}).first().click();
  await send(longQuestion);
  await renderedAnswer();
  await shot("long");
  assert.deepEqual(errors, []);
} finally {
  if (app) await app.close();
  await f.clean();
}
