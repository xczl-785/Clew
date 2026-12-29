// Production renderer, with synthetic catalog and no backend calls or native window.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: ["--disable-background-networking", "--no-first-run"],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1600, height: 850 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (error) => {
    errors.push(String(error));
    console.error("RENDERER", error.message);
  });
  await page.addInitScript(() => {
    const projects = [
      { id: "alpha", name: "Alpha", path: "/fixture/alpha" },
      { id: "beta", name: "Beta", path: "/fixture/beta" },
    ];
    window.fixture = {
      opens: [],
      sends: [],
      saved: { drafts: {}, theme: "light" },
    };
    window.clew = {
      projects: async () => projects,
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async () => ({ catalog: "fixed", project: "fixed" }),
      readUI: async () => window.fixture.saved,
      saveUI: async (value) => {
        window.fixture.saved = value;
      },
      onFrame: () => () => {},
      onBrowserPreview: () => () => {},
      onBeforeClose: () => () => {},
      settings: async () => ({
        profiles: [
          { id: "fixture", model: "fixture", credentialStatus: "not_required" },
        ],
        defaultProfile: "fixture",
        permission: "ask",
        version: "test",
      }),
      workspaceFilesList: async () => ({ items: [], limited: false }),
      fileCandidates: async () => ({ status: "empty", items: [] }),
      reviewFiles: async () => ({
        kind: "not-repo",
        files: [],
        truncated: false,
      }),
      openSession: async (id) => {
        window.fixture.opens.push(id);
        throw Error("unexpected open");
      },
      send: async (id) => {
        window.fixture.sends.push(id);
        throw Error("unexpected send");
      },
    };
  });
  await page.goto(
    process.env.CLEW_FIXTURE_RENDERER ??
      new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const by = (name) => page.getByTestId(name);
  const editor = by("composer-input");
  const test = process.argv[2] ?? "all";
  if (test !== "resize") {
    const beta = by("project-beta");
    const more = by("project-menu-beta");
    const create = by("project-new-beta");
    const top = by("new-thread");
    await editor.fill("Alpha existing draft");
    assert.equal(
      await by("project-alpha").getAttribute("aria-current"),
      "true",
    );
    const opacity = (el) =>
      el.evaluate((node) => getComputedStyle(node).opacity);
    assert.equal(await beta.getAttribute("aria-expanded"), "false");
    assert.equal(await opacity(more), "0");
    assert.equal(await opacity(create), "0");
    await beta.hover();
    assert.equal(await opacity(more), "1");
    assert.equal(await opacity(create), "1");
    assert.ok((await create.boundingBox()).x > (await more.boundingBox()).x);
    await more.click();
    await page.getByRole("menu", { name: "项目操作" }).waitFor();
    assert.equal(await beta.getAttribute("aria-expanded"), "false");
    await page.keyboard.press("Escape");
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("data-testid") ===
        "project-menu-beta",
    );
    await page.mouse.move(1000, 300);
    await page.keyboard.press("Tab");
    assert.equal(
      await create.evaluate((el) => document.activeElement === el),
      true,
    );
    assert.equal(await opacity(create), "1");
    assert.equal(await opacity(more), "1");
    await page.keyboard.press("Enter");
    await page.waitForFunction(() =>
      document.querySelector('[data-testid="project-beta"][aria-current=true]'),
    );
    assert.equal(await editor.inputValue(), "");
    assert.equal(
      await editor.evaluate((el) => document.activeElement === el),
      true,
    );
    await editor.fill("Beta draft");
    await top.click();
    assert.equal(await beta.getAttribute("aria-current"), "true");
    assert.equal(await editor.inputValue(), "Beta draft");
    await page.waitForFunction(
      () =>
        Object.values(window.fixture.saved.drafts).includes(
          "Alpha existing draft",
        ) && Object.values(window.fixture.saved.drafts).includes("Beta draft"),
    );
    await by("project-alpha").hover();
    await by("project-new-alpha").click();
    assert.equal(
      await by("project-alpha").getAttribute("aria-current"),
      "true",
    );
    assert.equal(await editor.inputValue(), "Alpha existing draft");
    assert.deepEqual(
      await page.evaluate(() => [window.fixture.opens, window.fixture.sends]),
      [[], []],
    );
    console.log(
      "PASS row action follows menu hover and focus, mouse/keyboard use the target project, top stays current, no early session/send or draft loss",
    );
  }
  if (test !== "row") {
    await by("right-workspace-toggle").click();
    const panel = by("right-workspace");
    const divider = page.getByRole("separator", { name: "审阅面板宽度" });
    const exit = panel.getByRole("button", { name: "退出全屏视图" });
    const panelWidth = async () => (await panel.boundingBox()).width;
    const nav = page.locator(".sidebar");
    const sidebar = await nav.boundingBox();
    const tab = () =>
      panel
        .getByRole("tab", { selected: true })
        .getAttribute("data-workspace-tab-id");
    const initial = await panelWidth();
    const selected = await tab();
    const dragTo = async (x) => {
      const start = await divider.boundingBox();
      const y = 300;
      await page.mouse.move(start.x + start.width / 2, y);
      await page.mouse.down();
      await page.mouse.move(x, y, { steps: 16 });
      await page.mouse.up();
    };
    await dragTo(730);
    const split = await panelWidth();
    assert.ok(
      split > 800 && split < 900,
      `right split must exceed the old 660px cap; actual ${split}`,
    );
    assert.ok(split > initial + 300);
    assert.equal(await exit.count(), 0);
    assert.equal(await tab(), selected);
    const conversation = page.locator(".conversation");
    assert.ok((await conversation.boundingBox()).width > 280);
    await dragTo(sidebar.width + 235);
    await exit.waitFor();
    assert.equal(await conversation.isVisible(), false);
    assert.equal(
      Math.round(await panelWidth()),
      Math.round(1600 - sidebar.width),
    );
    assert.deepEqual(await nav.boundingBox(), sidebar);
    assert.equal(await tab(), selected);
    await exit.click();
    assert.ok(Math.abs((await panelWidth()) - split) < 2);
    await dragTo(sidebar.width + 235);
    await exit.waitFor();
    await page.keyboard.press("Escape");
    assert.ok(Math.abs((await panelWidth()) - split) < 2);
    await divider.focus();
    await page.keyboard.press("ArrowLeft");
    assert.ok((await panelWidth()) > split);
    await page.keyboard.press("ArrowRight");
    assert.ok(Math.abs((await panelWidth()) - split) < 2);
    await page.setViewportSize({ width: 720, height: 850 });
    await panel.waitFor({ state: "hidden" });
    assert.equal(await divider.isVisible(), false);
    await page.setViewportSize({ width: 1600, height: 850 });
    await panel.waitFor();
    assert.equal(await tab(), selected);
    assert.ok(Math.abs((await panelWidth()) - split) < 2);
    console.log(
      JSON.stringify({
        passed:
          "drag past old cap, real full layout, exit and Escape restore original split, narrow auto-hide and restore",
        initial,
        split,
        full: 1600 - sidebar.width,
      }),
    );
  }
  // Actual App drawer focus containment must yield to portaled Radix surfaces.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  const toggle = page.locator(".sidebar-toggle");
  if (!(await page.locator("[data-nav-drawer]").count())) await toggle.click();
  await by("project-menu-beta").click();
  await page.getByRole("menu", { name: "项目操作" }).waitFor();
  await page.keyboard.press("ArrowDown");
  assert.equal(
    await page.evaluate(() => document.activeElement?.getAttribute("role")),
    "menuitem",
  );
  await page.keyboard.press("Escape");
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("data-testid") ===
      "project-menu-beta",
  );
  const find = page.getByRole("button", { name: /查找会话/ });
  await find.click();
  const search = page.getByRole("dialog", { name: "查找会话" });
  await search.waitFor();
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("aria-label") === "标题或最初提问",
  );
  await page.keyboard.press("Tab");
  assert.equal(
    await search.evaluate((el) => el.contains(document.activeElement)),
    true,
  );
  await page.keyboard.press("Escape");
  await search.waitFor({ state: "hidden" });
  await page.waitForFunction(() =>
    document.activeElement?.textContent?.includes("查找会话"),
  );
  assert.equal(await page.locator("[data-nav-drawer]").count(), 1);
  await toggle.click();
  assert.equal(await page.locator("[data-nav-drawer]").count(), 0);
  console.log(
    "PASS real App 390px drawer yields focus to portaled menu/dialog and restores drawer on Escape",
  );
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
