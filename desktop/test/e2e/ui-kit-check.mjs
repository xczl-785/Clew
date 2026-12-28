import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const desktop = fileURLToPath(new URL("../../", import.meta.url));
const base = new URL(process.env.CLEW_PREVIEW_URL || "http://localhost:4176");
assert.ok(["localhost", "127.0.0.1", "[::1]"].includes(base.hostname));
const evidence =
  process.env.CLEW_UI_EVIDENCE || path.join(desktop, "preview/evidence/ui-kit");
await mkdir(evidence, { recursive: true });
const sourceHtml = await readFile(
  path.join(desktop, "src/renderer/index.html"),
  "utf8",
);
const csp = sourceHtml.match(
  /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/,
)[1];
// Exercise the actual package CSP, not the preview server's relaxed style policy.
assert.match(csp, /script-src 'self'/);
assert.match(csp, /connect-src 'none'/);
const browser = await chromium.launch(
  process.env.CLEW_QA_BROWSER_EXECUTABLE
    ? { executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE, headless: true }
    : { channel: "msedge", headless: true },
);
const checks = [],
  errors = [];
try {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
  });
  await context.route("**/app/", async (route) => {
    const response = await route.fetch();
    const body = (await response.text())
      .replace('<script src="/build/host.js" defer></script>', "")
      .replace(
        /(http-equiv="Content-Security-Policy"\s+content=")[^"]*(")/,
        `$1${csp}$2`,
      );
    await route.fulfill({ response, body });
  });
  await context.addInitScript(() => {
    window.uiCspViolations = [];
    document.addEventListener("securitypolicyviolation", (e) =>
      window.uiCspViolations.push({
        directive: e.violatedDirective,
        blocked: e.blockedURI,
      }),
    );
  });
  const page = await context.newPage();
  page.setDefaultTimeout(7000);
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  async function check(name, run) {
    await run();
    checks.push(name);
    console.log("PASS", name);
  }
  async function visibleBox(locator) {
    await locator.waitFor({ state: "visible" });
    const box = await locator.boundingBox();
    assert.ok(
      box && box.width > 10 && box.height > 10,
      "visible nonzero panel",
    );
    assert.ok(
      box.x >= -1 &&
        box.y >= -1 &&
        box.x + box.width <= 1441 &&
        box.y + box.height <= 1001,
      `panel inside viewport: ${JSON.stringify(box)}`,
    );
    return box;
  }
  async function focusReturned(trigger) {
    await page.waitForFunction(
      (e) => e === document.activeElement,
      await trigger.elementHandle(),
    );
  }
  await page.goto(new URL("/app/#ui-kit", base).href);
  await page
    .getByRole("heading", { name: "标准件验收", exact: true })
    .waitFor();
  await check(
    "19 primitive groups, light/dark tokens, sizes and keyboard focus",
    async () => {
      assert.equal(await page.locator("[data-ui-group]").count(), 19);
      const button = page.getByRole("button", {
        name: "新建会话",
        exact: true,
      });
      assert.equal(Math.round((await button.boundingBox()).height), 32);
      await button.focus();
      await page.keyboard.press("Tab");
      const shadow = await page
        .locator(":focus")
        .evaluate((e) => getComputedStyle(e).boxShadow);
      assert.notEqual(shadow, "none");
      await page.screenshot({ path: path.join(evidence, "light.png") });
      const light = await button.evaluate(
        (e) => getComputedStyle(e).backgroundColor,
      );
      await page.getByRole("button", { name: "切换主题" }).click();
      assert.equal(
        await page.locator("html").getAttribute("data-theme"),
        "dark",
      );
      await page.waitForFunction(
        ({ selector, before }) =>
          getComputedStyle(document.querySelector(selector)).backgroundColor !==
          before,
        { selector: '[data-ui-group="01 · Button"] button', before: light },
      );
      await page.screenshot({ path: path.join(evidence, "dark.png") });
    },
  );
  for (const theme of ["light", "dark"]) {
    if ((await page.locator("html").getAttribute("data-theme")) !== theme)
      await page.getByRole("button", { name: "切换主题" }).click();
    await check(
      `${theme}: Dialog traps focus, Esc closes and restores focus`,
      async () => {
        const trigger = page.getByRole("button", {
          name: "打开对话框",
          exact: true,
        });
        await trigger.click();
        const content = page.locator('[data-ui="dialog-content"]');
        await visibleBox(content);
        for (let i = 0; i < 8; i++) {
          await page.keyboard.press("Tab");
          assert.equal(
            await content.evaluate((e) => e.contains(document.activeElement)),
            true,
          );
        }
        const nested = page.getByRole("combobox", { name: "对话框内选择" });
        await nested.click();
        const nestedPanel = page.locator('[data-ui="select-content"]');
        const nestedBox = await visibleBox(nestedPanel);
        assert.equal(
          await nestedPanel.evaluate((e) => getComputedStyle(e).zIndex),
          await content.evaluate((e) => getComputedStyle(e).zIndex),
        );
        assert.equal(
          await page.evaluate(
            ({ x, y }) =>
              !!document
                .elementFromPoint(x, y)
                ?.closest('[data-ui="select-content"]'),
            {
              x: nestedBox.x + nestedBox.width / 2,
              y: nestedBox.y + nestedBox.height / 2,
            },
          ),
          true,
          "nested select above modal",
        );
        await page.keyboard.press("Escape");
        await nestedPanel.waitFor({ state: "hidden" });
        await content.waitFor({ state: "visible" });
        await page.screenshot({
          path: path.join(evidence, `${theme}-dialog.png`),
        });
        await page.keyboard.press("Escape");
        await content.waitFor({ state: "hidden" });
        await focusReturned(trigger);
      },
    );
    await check(
      `${theme}: Popover anchors to trigger under package CSP`,
      async () => {
        const trigger = page.getByRole("button", {
          name: "打开浮层",
          exact: true,
        });
        await trigger.click();
        const panel = page.locator('[data-ui="popover-content"]');
        const box = await visibleBox(panel);
        const anchor = await trigger.boundingBox();
        assert.ok(
          Math.abs(box.x - anchor.x) < 20,
          "popover aligned with trigger",
        );
        const nested = page.getByRole("combobox", { name: "浮层内选择" });
        await nested.click();
        const nestedPanel = page.locator('[data-ui="select-content"]');
        await visibleBox(nestedPanel);
        assert.equal(
          await nestedPanel.evaluate((e) => getComputedStyle(e).zIndex),
          await panel.evaluate((e) => getComputedStyle(e).zIndex),
        );
        await page.screenshot({
          path: path.join(evidence, `${theme}-popover-select.png`),
        });
        await page.keyboard.press("Escape");
        await nestedPanel.waitFor({ state: "hidden" });
        await focusReturned(nested);
        await page.screenshot({
          path: path.join(evidence, `${theme}-popover.png`),
        });
        await page.keyboard.press("Escape");
        await panel.waitFor({ state: "hidden" });
        await focusReturned(trigger);
      },
    );
    await check(
      `${theme}: Select supports arrows and selection with positioned list`,
      async () => {
        const trigger = page.locator('[data-ui="select-trigger"]').first();
        await trigger.focus();
        await page.keyboard.press("Space");
        const panel = page.locator('[data-ui="select-content"]');
        await visibleBox(panel);
        await page.keyboard.press("ArrowDown");
        await page.keyboard.press("Enter");
        await panel.waitFor({ state: "hidden" });
        await focusReturned(trigger);
        await trigger.click();
        await visibleBox(panel);
        await page.keyboard.press("Escape");
        await panel.waitFor({ state: "hidden" });
        await focusReturned(trigger);
      },
    );
    await check(
      `${theme}: Dropdown skips disabled items and Esc restores focus`,
      async () => {
        const trigger = page.getByRole("button", {
          name: "更多操作",
          exact: true,
        });
        await trigger.focus();
        await page.keyboard.press("ArrowDown");
        const panel = page.locator('[data-ui="dropdown-content"]');
        await visibleBox(panel);
        await focusReturned(page.getByRole("menuitem", { name: "复制链接" }));
        await page.keyboard.press("ArrowDown");
        await focusReturned(
          page.getByRole("menuitemcheckbox", { name: "完成时通知" }),
        );
        await page.keyboard.press("Escape");
        await panel.waitFor({ state: "hidden" });
        await focusReturned(trigger);
      },
    );
    await check(
      `${theme}: Tooltip supports keyboard focus, hover and Esc`,
      async () => {
        const trigger = page.getByRole("button", {
          name: "提示示例",
          exact: true,
        });
        await trigger.scrollIntoViewIfNeeded();
        await trigger.focus();
        const panel = page.locator('[data-ui="tooltip-content"]');
        await visibleBox(panel);
        await page.keyboard.press("Escape");
        await panel.waitFor({ state: "hidden" });
        await trigger.blur();
        await page.mouse.move(0, 0);
        await trigger.hover();
        await visibleBox(panel);
        await page.keyboard.press("Escape");
      },
    );
  }
  await check(
    "Disclosure, Switch, Checkbox, Tabs and segmented keyboard behavior",
    async () => {
      const disclosure = page.getByRole("button", { name: "查看附加信息" });
      await disclosure.focus();
      await page.keyboard.press("Space");
      assert.equal(await disclosure.getAttribute("aria-expanded"), "true");
      await page.keyboard.press("Space");
      assert.equal(await disclosure.getAttribute("aria-expanded"), "false");
      const checkbox = page.locator('[data-ui="checkbox"]').first();
      const before = await checkbox.getAttribute("aria-checked");
      await checkbox.focus();
      await page.keyboard.press("Space");
      assert.notEqual(await checkbox.getAttribute("aria-checked"), before);
      const sw = page.locator('[data-ui="switch"]').first();
      const swBefore = await sw.getAttribute("aria-checked");
      await sw.focus();
      await page.keyboard.press("Space");
      assert.notEqual(await sw.getAttribute("aria-checked"), swBefore);
      const tabs = page.locator('[data-ui="tabs-trigger"]');
      await tabs.first().focus();
      await page.keyboard.press("ArrowRight");
      await page.waitForFunction(
        (e) => e.getAttribute("aria-selected") === "true",
        await tabs.nth(1).elementHandle(),
      );
      const group = page.locator('[data-ui="segmented-control"]').first();
      await group.getByRole("radio").first().focus();
      await page.keyboard.press("ArrowRight");
      assert.equal(
        await group.getByRole("radio").nth(1).getAttribute("aria-checked"),
        "true",
      );
      assert.equal(
        await page
          .getByRole("button", { name: "不可用", exact: true })
          .first()
          .isDisabled(),
        true,
      );
    },
  );
  await check("No console errors or CSP violations", async () => {
    assert.deepEqual(await page.evaluate(() => window.uiCspViolations), []);
    assert.deepEqual(errors, []);
  });
  await writeFile(
    path.join(evidence, "results.json"),
    JSON.stringify({ csp, checks, errors }, null, 2),
  );
} finally {
  await browser.close();
}
