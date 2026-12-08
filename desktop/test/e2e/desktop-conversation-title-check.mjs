// Native Electron against a loopback model and synthetic conversation only.
import { openThreadMenu } from "./thread-menu.mjs";
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { newFixture, receipt } from "./fixture.mjs";

const desktop =
  process.env.CLEW_QA_DESKTOP ??
  fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(path.join(desktop, "package.json"));
const { _electron } = require("playwright-core");
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const artifacts = process.env.CLEW_QA_ARTIFACTS;
if (artifacts) await mkdir(artifacts, { recursive: true });
const short = "短标题 e\u0301 👩🏽‍💻";
const long =
  "起首 👩🏽‍💻 项目说明 " +
  "Review 构建与诊断 e\u0301 🧪 ".repeat(4) +
  "运行报告 🇨🇳 末尾";
const boundary = [
  ...new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(long),
]
  .map(({ index }) => index)
  .concat(long.length);

const fixture = await newFixture();
let app;
try {
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [desktop, `--user-data-dir=${fixture.userData}`],
    cwd: fixture.repo,
    env: fixture.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  const by = (id) => page.getByTestId(id);
  const header = page.locator(".conversation .thread-head");
  const resize = async (width, zoom = 1) => {
    await app.evaluate(
      ({ BrowserWindow }, { width, zoom }) => {
        const window = BrowserWindow.getAllWindows()[0];
        window.setContentSize(width, 820);
        window.webContents.setZoomFactor(zoom);
      },
      { width, zoom },
    );
    await page.waitForFunction(
      (expected) => Math.abs(innerWidth - expected) <= 2,
      width / zoom,
    );
    await page.evaluate(
      () =>
        new Promise((done) =>
          requestAnimationFrame(() => requestAnimationFrame(done)),
        ),
    );
  };
  const rename = async (name) => {
    await openThreadMenu(page);
    await page.getByRole("menuitem", { name: "重命名" }).click();
    const dialog = page.getByRole("dialog", { name: "重命名会话" });
    await dialog.getByRole("textbox").fill(name);
    await dialog.getByRole("button", { name: "保存名称" }).click();
    await dialog.waitFor({ state: "hidden" });
    await header.getByRole("heading", { name, exact: true }).waitFor();
  };
  const snapshot = async (name, full) => {
    const h1 = header.getByRole("heading", { name: full, exact: true });
    assert.equal(await h1.getAttribute("title"), full);
    const state = await h1.evaluate((heading) => {
      const header = heading.closest("header");
      const visible =
        heading.querySelector(".conversation-title-label") ?? heading;
      const project = header.querySelector(".active-project");
      const toolbar = header.querySelector(".thread-actions");
      const width = (el) => el.getBoundingClientRect();
      const headingRect = width(heading);
      const titleHit = document.elementFromPoint(
        (headingRect.left + headingRect.right) / 2,
        (headingRect.top + headingRect.bottom) / 2,
      );
      const range = document.createRange();
      range.selectNodeContents(visible);
      return {
        display: visible.textContent,
        width: innerWidth,
        pixelRatio: devicePixelRatio,
        titleX: headingRect.left,
        titleRight: headingRect.right,
        unobscured: heading.contains(titleHit),
        projectWidth: width(project).width,
        projectText: project.textContent,
        toolbarX: width(toolbar).left,
        toolbarRight: width(toolbar).right,
        toolbarButtons: [...toolbar.querySelectorAll("button")].map(
          (button) => ({
            label: button.getAttribute("aria-label"),
            x: width(button).left,
            width: width(button).width,
          }),
        ),
        inkRight: range.getBoundingClientRect().right,
        headerRight: width(header).right,
      };
    });
    if (artifacts) {
      const pathFor = path.join(artifacts, name + ".png");
      // Playwright clips to its unzoomed emulated viewport. For the zoom
      // sample capture this isolated BrowserWindow's full contents natively.
      if (name === "long-125-percent") {
        const image = await app.evaluate(async ({ BrowserWindow }) =>
          (await BrowserWindow.getAllWindows()[0].capturePage())
            .toPNG()
            .toString("base64"),
        );
        await writeFile(pathFor, Buffer.from(image, "base64"));
      } else await header.screenshot({ path: pathFor });
    }
    console.log(name, JSON.stringify(state));
    assert(state.unobscured, "an overlay does not cover the title");
    assert(
      state.titleRight <= state.toolbarX + 1,
      "title does not overlap actions",
    );
    assert(
      state.toolbarRight <= state.headerRight + 1,
      "actions remain inside the header",
    );
    return state;
  };
  const assertMiddle = (state) => {
    const parts = state.display.split("…");
    assert.equal(parts.length, 2, "a long heading uses one middle ellipsis");
    const [a, b] = parts;
    assert(a && b && long.startsWith(a) && long.endsWith(b));
    assert(
      boundary.includes(a.length) && boundary.includes(long.length - b.length),
    );
    assert(
      state.inkRight <= state.titleRight + 1,
      "the preview fits in the heading",
    );
  };

  await app.evaluate(
    ({ app, BrowserWindow, dialog, nativeTheme }, { userData, repo }) => {
      if (app.getPath("userData") !== userData)
        throw Error("Requires isolated QA profile");
      BrowserWindow.getAllWindows()[0].showInactive();
      nativeTheme.themeSource = "light";
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [repo],
      });
    },
    { userData: fixture.userData, repo: fixture.repo },
  );
  await resize(1320);
  await by("project-open").click();
  await page
    .locator(".nav-project-row[aria-current=true]")
    .filter({ hasText: path.basename(fixture.repo) })
    .waitFor();
  await by("composer-input").fill("Synthetic title preview");
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await by("stop").waitFor({ state: "detached" });

  await rename(short);
  const normal = await snapshot("short-wide", short);
  assert.equal(normal.display, short);
  await rename(long);
  const wide = await snapshot("long-wide", long);
  assertMiddle(wide);
  assert.equal(wide.projectText, normal.projectText);
  assert.equal(wide.projectWidth, normal.projectWidth);
  assert.deepEqual(wide.toolbarButtons, normal.toolbarButtons);
  await resize(692);
  const drawer = page.locator('[data-nav-drawer="true"]');
  if (await drawer.count())
    await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await drawer.waitFor({ state: "detached" });
  const narrow = await snapshot("long-narrow", long);
  assertMiddle(narrow);
  // The slim toolbar may leave room for the ordinary title cap even here.
  assert(narrow.display.length <= wide.display.length);
  await resize(744, 1.25);
  const zoomed = await snapshot("long-125-percent", long);
  assertMiddle(zoomed);
  assert(zoomed.display.length < wide.display.length);
  assert(zoomed.pixelRatio > normal.pixelRatio);

  await resize(1320);
  const restored = await snapshot("long-wide-restored", long);
  assert.equal(restored.display, wide.display);
  await by("thread-find-toggle").click();
  await page.locator("#thread-find-bar").waitFor();
  assert.deepEqual(fixture.errors, []);
} finally {
  await app?.close();
  await fixture.clean();
}
