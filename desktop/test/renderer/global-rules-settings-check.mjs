// Isolated acceptance against the built Clew settings page, with a fake bridge.
// Run after npm run build. CHROME_BIN may select an installed headless Chromium.
import assert from "node:assert/strict";
import { join } from "node:path";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN || undefined,
  headless: true,
  args: ["--disable-background-networking", "--disable-sync", "--no-first-run"],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1240, height: 820 },
    colorScheme: "light",
  });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(() => {
    let ui = { drafts: {}, theme: "system" };
    const unexpected = [];
    const rules = {
      ordinary: {
        path: "/fixture/.clew/AGENTS.md",
        content:
          "# 工程方式\n\n- 改动前核对现状。\n- 用真实结果确认行为。\n\n|规则|状态|\n|---|---|\n|**证据**|`ready`|\n",
        version: "1",
      },
      override: null,
      saveFailure: false,
      saves: [],
    };
    function currentRules() {
      const selected = rules.override?.content.trim()
        ? rules.override
        : rules.ordinary;
      return { ...selected, exists: true, active: !!selected.content.trim() };
    }
    window.settingsRouteFixture = { rules, unexpected };
    window.clew = {
      projects: async () => [],
      catalogRevision: async () => ({ catalog: "fixture", project: "fixture" }),
      readUI: async () => ui,
      saveUI: async (value) => {
        ui = value;
      },
      onBeforeClose: () => () => {},
      onBrowserPreview: () => () => {},
      peerInbox: async () => ({ items: [], hasMore: false }),
      onFrame: () => () => {},
      openSession: async () => {
        unexpected.push("openSession");
      },
      send: async () => {
        unexpected.push("send");
      },
      globalRules: async () => currentRules(),
      saveGlobalRules: async (version, content) => {
        rules.saves.push({ version, content });
        if (rules.saveFailure)
          throw Error(
            "Error invoking remote: Error: global_rules_write_failed",
          );
        if (currentRules().version !== version) throw Error("version_conflict");
        const selected = rules.override?.content.trim()
          ? rules.override
          : rules.ordinary;
        selected.content = content;
        selected.version = String(Number(selected.version) + 1);
        return currentRules();
      },
    };
  });
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  const settingsPage = page.getByTestId("settings-page");
  await page.getByTestId("settings").click();
  const category = (name) =>
    settingsPage.getByRole("tab", { name, exact: true });
  await page.setViewportSize({ width: 1240, height: 820 });
  await category("全局指令").click();
  const rules = settingsPage.locator(
    "#cba-settings-panel-rules .cba-global-rules",
  );
  const editor = rules.getByRole("textbox", { name: "全局规则正文" });
  const save = rules.getByRole("button", { name: "保存", exact: true });
  const badge = rules.locator(".cba-global-rules-badge");
  const status = rules.locator(".cba-global-rules-status");
  const mode = rules.getByTestId("global-rules-mode-toggle");
  const textValue = () =>
    editor
      .locator(".cm-line")
      .evaluateAll((lines) => lines.map((line) => line.textContent).join("\n"));
  const setText = async (text) => {
    await editor.focus();
    await editor.press("ControlOrMeta+a");
    if (text) await page.keyboard.insertText(text);
    else await editor.press("Backspace");
  };
  const screenshot = async (name) => {
    if (process.env.CLEW_GLOBAL_RULES_EVIDENCE) {
      await rules.screenshot({
        path: join(process.env.CLEW_GLOBAL_RULES_EVIDENCE, name + ".png"),
        animations: "disabled",
      });
    }
  };
  await rules.getByText("/fixture/.clew/AGENTS.md", { exact: true }).waitFor();
  assert.equal(
    await mode.getAttribute("aria-pressed"),
    "true",
    "default live preview",
  );
  await editor.locator(".cm-md-h1").waitFor();
  await editor.locator(".cm-md-table").waitFor();
  await screenshot("settings-rules-wide-light-preview");
  assert.equal(await save.count(), 0, "clean text cannot be saved again");
  await mode.click();
  assert.equal(await mode.getAttribute("aria-pressed"), "false");
  assert.equal(await editor.locator(".cm-md-table").count(), 0);
  const initial = await page.evaluate(
    () => window.settingsRouteFixture.rules.ordinary.content,
  );
  assert.equal(
    await textValue(),
    initial,
    "source view preserves every marker and line",
  );
  // The real selection toolbar applies Markdown and keeps the editor focused.
  await editor.focus();
  await editor.press("ControlOrMeta+a");
  const format = rules.getByRole("toolbar", { name: "Markdown 格式" });
  await format.getByRole("button", { name: "B", exact: true }).waitFor();
  await format.getByRole("button", { name: "B", exact: true }).click();
  assert.equal(await textValue(), "**" + initial + "**");
  assert(await editor.evaluate((node) => node === document.activeElement));
  await editor.press("ControlOrMeta+z");
  assert.equal(await textValue(), initial);
  const rulesDraft = initial + "- 保存后只由下一轮读取。\n";
  await setText(rulesDraft);
  await badge.getByText("未保存", { exact: true }).waitFor();
  await screenshot("settings-rules-wide-light-draft");
  await page.evaluate(() => {
    window.settingsRouteFixture.rules.saveFailure = true;
  });
  await save.click();
  await rules
    .getByRole("alert")
    .getByText(/未能保存/)
    .waitFor();
  assert.equal(await textValue(), rulesDraft);
  assert.equal(await save.isEnabled(), true);
  await screenshot("settings-rules-wide-light-write-failed");
  await page.evaluate(() => {
    const state = window.settingsRouteFixture.rules;
    state.saveFailure = false;
    state.ordinary.content = "# 磁盘上的新版本";
    state.ordinary.version = "2";
  });
  await save.click();
  await rules
    .getByRole("alert")
    .getByText(/在外部变更/)
    .waitFor();
  assert.equal(await textValue(), rulesDraft);
  assert.equal(await save.isDisabled(), true);
  await rules.getByRole("button", { name: "重新读取（保留草稿）" }).click();
  await rules.getByText("查看磁盘上的最新版", { exact: true }).click();
  await rules.getByText("# 磁盘上的新版本", { exact: true }).waitFor();
  assert.equal(await textValue(), rulesDraft);
  await save.click();
  await status.getByText("已保存，下轮生效。").waitFor();
  assert.equal(await save.count(), 0);
  assert.equal(
    await page.evaluate(
      () => window.settingsRouteFixture.rules.ordinary.content,
    ),
    rulesDraft,
  );
  await screenshot("settings-rules-wide-light-saved");

  await page.evaluate(() => {
    window.settingsRouteFixture.rules.override = {
      path: "/fixture/.clew/AGENTS.override.md",
      content: "# 覆盖文件",
      version: "9",
    };
  });
  await setText("保留草稿，不写入另一文件");
  await save.click();
  await rules
    .getByRole("alert")
    .getByText(/在外部变更/)
    .waitFor();
  await rules.getByRole("button", { name: "重新读取（保留草稿）" }).click();
  await rules
    .getByRole("alert")
    .getByText(/生效文件已切换/)
    .waitFor();
  assert.equal(await textValue(), "保留草稿，不写入另一文件");
  assert.equal(await save.isDisabled(), true);
  await rules.getByRole("button", { name: "丢弃草稿并载入当前文件" }).click();
  assert.equal(await textValue(), "# 覆盖文件");
  await setText("");
  await save.click();
  await status.getByText(/下轮按当前文件读取/).waitFor();
  await rules.getByText("/fixture/.clew/AGENTS.md", { exact: true }).waitFor();
  assert.equal(await textValue(), rulesDraft);

  await page.setViewportSize({ width: 680, height: 510 });
  await category("外观").click();
  await settingsPage.getByRole("button", { name: "深色", exact: true }).click();
  assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
  await category("全局指令").click();
  await rules.getByText("/fixture/.clew/AGENTS.md", { exact: true }).waitFor();
  await mode.click();
  assert.equal(await mode.getAttribute("aria-pressed"), "false");
  const longDraft =
    rulesDraft + "long-line-".repeat(65) + "\n" + "\n继续编辑。".repeat(25);
  await setText(longDraft);
  await badge.getByText("未保存", { exact: true }).waitFor();
  const layout = await editor.evaluate((node) => {
    const scroller = node.closest(".cm-scroller");
    const host = node.closest(".cba-md-editor-host");
    return {
      noLineOverflow: scroller.scrollWidth <= scroller.clientWidth + 1,
      hasBodyScroll: scroller.scrollHeight > scroller.clientHeight,
      fillsCard: scroller.clientWidth >= host.clientWidth - 36,
      monospaced: getComputedStyle(node).fontFamily.includes("monospace"),
    };
  });
  assert.deepEqual(layout, {
    noLineOverflow: true,
    hasBodyScroll: true,
    fillsCard: true,
    monospaced: true,
  });
  await editor.evaluate((node) => (node.closest(".cm-scroller").scrollTop = 0));
  await screenshot("settings-rules-narrow-dark-draft");
  await setText("x".repeat(32 * 1024 + 1));
  await rules
    .getByRole("alert")
    .getByText(/最多 32 KiB/)
    .waitFor();
  assert.equal(await save.isDisabled(), true);

  assert.equal(
    await rules.getByRole("button", { name: "取消", exact: true }).isEnabled(),
    true,
  );
  await rules.getByRole("button", { name: "取消", exact: true }).click();
  // CodeMirror virtualizes a huge invalid draft; the short restored document
  // is laid out again after the controlled value transaction.
  await page.waitForFunction(
    (expected) =>
      Array.from(
        document.querySelectorAll("#cba-global-rules-text .cm-line"),
        (line) => line.textContent,
      ).join("\n") === expected,
    rulesDraft,
  );
  assert.equal(await textValue(), rulesDraft);
  assert.equal(await save.count(), 0);
  assert.deepEqual(
    await page.evaluate(() => window.settingsRouteFixture.unexpected),
    [],
  );
  assert.deepEqual(errors, []);
  console.log(
    "PASS global rules editing, draft retention, source fallback, and wide/light + narrow/dark layout. No conversation requests.",
  );
} finally {
  await browser.close();
}
