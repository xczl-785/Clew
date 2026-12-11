// Focused interaction checks for the standalone prototype; no production bridge.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const evidence = fileURLToPath(new URL("./evidence/", import.meta.url));
await mkdir(evidence, { recursive: true });
const browser = await chromium.launch({ channel: "msedge", headless: true });
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 960 },
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    window.prototypeBridgeCalls = [];
    window.clew = new Proxy(
      {},
      {
        get:
          (_target, name) =>
          (...args) => {
            window.prototypeBridgeCalls.push({ name, args });
            return Promise.resolve();
          },
      },
    );
  });
  await page.goto("http://localhost:4175");
  const button = (name) => page.getByRole("button", { name, exact: true });
  const noteText = page.getByRole("textbox", { name: "批注正文", exact: true });
  assert.equal(await button("按住查看原始页面").count(), 0);
  const tools = await page.locator(".compose-tools").boundingBox();
  const config = await page.locator(".compose-config").boundingBox();
  const submit = await page.locator(".compose-submit").boundingBox();
  assert(
    tools.x < config.x && config.x < submit.x,
    "production toolbar keeps tools left, model and reasoning right",
  );
  assert.equal(
    await page.locator(".compose-tools .compose-permission-control").count(),
    1,
  );
  await page.getByTestId("composer-add").click();
  await page.getByTestId("composer-reference").click();
  assert.deepEqual(
    await page.evaluate(() => window.prototypeBridgeCalls),
    [],
    "prototype toolbar never invokes host file picker",
  );
  await page.keyboard.press("Escape");
  await button("批注").click();
  await page.locator('[data-pick="counter"]').click();
  await noteText.fill("新建时不保存的内容");
  await page.locator('[data-pick="heading"]').click();
  assert.equal(
    await noteText.count(),
    0,
    "outside click cancels new editor without selecting another element",
  );
  assert.equal(await page.locator(".composer .annotation-chip").count(), 0);
  await page.locator('[data-pick="counter"]').click();
  assert.equal(
    await page.getByTestId("counter-value").innerText(),
    "0",
    "picking must not activate the page button",
  );
  await noteText.fill("按钮增加圆角，突出主操作。");
  await page.screenshot({
    animations: "disabled",
    path: evidence + "editor.png",
  });
  await button("保存").click();
  assert.match(
    await page.locator(".composer .annotation-chip").innerText(),
    /1 条注释/,
  );
  assert.equal(
    await page.locator(".annotation-toolbar").count(),
    1,
    "saving shows chat draft while picking continues",
  );
  await page.locator(".composer .annotation-chip-wrap").hover();
  assert.equal(
    await page
      .locator(".composer .annotation-thumbnail img")
      .evaluate((img) => img.complete && img.naturalWidth > 0),
    true,
  );
  await page.screenshot({
    animations: "disabled",
    path: evidence + "live-draft.png",
  });
  await button("批注 1").hover();
  await page.screenshot({
    animations: "disabled",
    path: evidence + "preview.png",
  });
  await button("批注 1").click();
  await noteText.fill("不应保存的修改");
  await page.locator('[data-pick="counter"]').click();
  assert.equal(await noteText.count(), 0);
  assert.equal(
    await page.getByTestId("counter-value").innerText(),
    "0",
    "outside cancellation must not activate the page button",
  );
  await button("批注 1").click();
  assert.equal(await noteText.inputValue(), "按钮增加圆角，突出主操作。");
  await button("取消").click();
  await button("发送").click();
  assert.equal(
    await page.locator(".sent-message").count(),
    0,
    "toolbar send only prepares attachment",
  );
  await page
    .getByRole("textbox", { name: "聊天输入", exact: true })
    .fill("请按这些批注调整页面。");
  await page.locator(".composer .annotation-chip-wrap").hover();
  await page.screenshot({
    animations: "disabled",
    path: evidence + "attachment.png",
  });
  await button("编辑批注 1").click();
  await noteText.fill("从聊天进入后取消的修改");
  await page.locator('[data-pick="counter"]').click();
  assert.equal(await noteText.count(), 0);
  assert.equal(
    await page.locator(".annotation-toolbar").count(),
    0,
    "outside cancellation restores normal browsing for composer-origin editing",
  );
  assert.equal(await page.getByTestId("counter-value").innerText(), "0");
  await page.locator(".composer .annotation-chip-wrap").hover();
  await button("编辑批注 1").click();
  assert.equal(await noteText.inputValue(), "按钮增加圆角，突出主操作。");
  await noteText.fill("按钮增加圆角，使用蓝色主按钮。");
  await button("保存").click();
  assert.equal(
    await page.locator(".annotation-toolbar").count(),
    0,
    "composer edit should return to normal browsing",
  );
  await page.locator(".composer .annotation-chip-wrap").hover();
  assert.match(
    await page.locator(".composer .annotation-row-content p").innerText(),
    /使用蓝色/,
  );
  await button("移除批注附件，保留网页草稿").click();
  await button("批注").click();
  assert.equal(await button("批注 1").count(), 1, "detach preserves draft");
  await page.locator('[data-pick="nickname"]').click();
  await noteText.fill("增加输入提示。");
  await button("保存").click();
  await button("隐藏标记").click();
  assert.equal(await button("批注 1").count(), 0);
  await button("显示标记").click();
  await button("发送").click();
  await page.locator(".composer .annotation-chip-wrap").hover();
  await button("删除批注 2").click();
  assert.equal(await page.locator(".composer .annotation-row").count(), 1);
  await button("发送消息").click();
  assert.match(await page.locator(".sent-message").innerText(), /1 条注释/);
  const screenshot = page.locator(".sent-message .history-image-tile img");
  await screenshot.waitFor();
  assert.equal(
    await screenshot.evaluate((img) => img.complete && img.naturalWidth > 0),
    true,
  );
  assert(
    await page
      .locator(".sent-message")
      .evaluate(
        (el) =>
          el.querySelector(".history-image-tile").getBoundingClientRect()
            .bottom <=
          el.querySelector(".sent-chip-wrap").getBoundingClientRect().top,
      ),
    "webpage screenshot sits above annotation chip",
  );
  await page.screenshot({
    animations: "disabled",
    path: evidence + "sent-with-screenshot.png",
  });
  await button("查看批注网页截图").click();
  assert.equal(
    await page
      .getByRole("dialog", { name: "网页截图预览", exact: true })
      .isVisible(),
    true,
  );
  await button("关闭截图预览").click();
  assert.equal(
    await page.locator(".composer .annotation-chip-wrap").count(),
    0,
  );
  await page.locator(".sent-chip-wrap").hover();
  assert.equal(
    await page.locator(".sent-popover img, .sent-popover button").count(),
    0,
    "sent preview matches text-only read-only reference",
  );
  assert.match(
    await page.locator(".sent-popover .annotation-meta").innerText(),
    /button.*计数加一/s,
  );
  assert.equal(
    await page
      .locator(".sent-message")
      .evaluate((el) => getComputedStyle(el).backgroundColor),
    "rgba(0, 0, 0, 0)",
  );
  await page.screenshot({
    animations: "disabled",
    path: evidence + "sent.png",
  });
  await button("载入示例").click();
  await button("发送").click();
  await button("刷新网页").click();
  await page.locator(".composer .annotation-chip-wrap").hover();
  assert.equal(
    await page.locator(".composer .annotation-row small").count(),
    2,
  );
  await button("编辑批注 1").click();
  assert.equal(
    await noteText.count(),
    0,
    "invalid source must not bind to a refreshed element",
  );
  assert.match(await page.getByRole("status").innerText(), /无法原位编辑/);
  await button("发送消息").click();
  await button("载入示例").click();
  await page.locator(".demo-page").evaluate((el) => (el.scrollTop = 130));
  await page.waitForTimeout(100);
  const marker = await button("批注 1").boundingBox();
  const target = await page.locator('[data-pick="counter"]').boundingBox();
  assert(
    Math.abs(marker.y - (target.y - 10)) < 2,
    "marker follows real element after scroll",
  );
  await button("深色").click();
  await page.screenshot({
    animations: "disabled",
    path: evidence + "dark.png",
  });
  await page.setViewportSize({ width: 1100, height: 740 });
  await button("批注 1").click();
  const editor = await page
    .getByRole("dialog", { name: "编辑批注", exact: true })
    .boundingBox();
  assert(
    editor.x >= 0 &&
      editor.x + editor.width <= 1100 &&
      editor.y + editor.height <= 740,
    "editor fits reduced viewport",
  );
  await page.screenshot({
    animations: "disabled",
    path: evidence + "compact.png",
  });
  await button("取消").click();
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.getByRole("separator").focus();
  await page.keyboard.press("Home");
  const narrowViewport = await page
    .locator(".prototype-viewport")
    .boundingBox();
  const toolbar = await page.locator(".annotation-toolbar").boundingBox();
  assert(
    toolbar.x >= narrowViewport.x &&
      toolbar.x + toolbar.width <= narrowViewport.x + narrowViewport.width,
    "toolbar stays inside 250px split",
  );
  await page.screenshot({
    animations: "disabled",
    path: evidence + "narrow.png",
  });
  await button("展开网页").click();
  await button("恢复分栏").click();
  assert.deepEqual(errors, []);
  console.log(
    "PASS: production composer layout, original-page button removed, live saved-note attachments and images, pick interception, save/cancel, shared edits, detach/delete, hide, immutable send, refresh invalidation, scroll alignment, dark/compact layout; no browser errors.",
  );
} finally {
  await browser.close();
}
