// Actual usage panel with a synthetic read-only bridge; no model requests.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const { outputFiles } = await build({
  stdin: {
    contents: `import { createRoot } from "react-dom/client";
import { UsagePanel } from "./src/renderer/UsagePanel";
createRoot(document.getElementById("root")).render(
  <UsagePanel projectId="fixture" threadId="thread" close={() => {}} />,
);`,
    resolveDir: desktop,
    loader: "tsx",
  },
  outdir: desktop,
  write: false,
  bundle: true,
  jsx: "automatic",
});
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL
    ? { executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL }
    : {}),
  args: ["--disable-background-networking"],
});
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/*", (route) =>
    route.request().url() === "http://clew-usage.fixture.localhost/"
      ? route.fulfill({
          contentType: "text/html",
          body: '<!doctype html><meta charset="utf-8"><div id="root"></div>',
        })
      : route.abort(),
  );
  await page.goto("http://clew-usage.fixture.localhost/");
  await page.evaluate(() => {
    window.testUsage = {
      input: "100",
      cached: "40",
      cacheWrite: "10",
      output: "5",
    };
    window.clew = {
      usage: async () => ({
        ...window.testUsage,
        requests: "2",
        last: { ...window.testUsage, model: "fixture" },
        historyIncomplete: false,
        partialTail: false,
        ...window.healthFixture,
      }),
    };
  });
  await page.addScriptTag({
    content: outputFiles.find((file) => file.path.endsWith(".js")).text,
  });
  const ratios = page.locator(".usage-metrics > div").filter({
    has: page.getByText("缓存命中率", { exact: true }),
  });
  for (const [sample, expected] of [
    [{ input: "100", cached: "40", cacheWrite: "10" }, "40.0%"],
    [{ input: "100", cached: null, cacheWrite: null }, "未报告"],
    [{ input: "100", cached: "0", cacheWrite: null }, "0.0%"],
    [{ input: "0", cached: "0", cacheWrite: null }, "—"],
    [{ input: "100", cached: "101", cacheWrite: null }, "数据异常"],
    [{ input: "100", cached: "80", cacheWrite: "30" }, "数据异常"],
    [
      {
        input: "18446744073709551615",
        cached: "9223372036854775808",
        cacheWrite: "0",
      },
      "50.0%",
    ],
    [{ input: "2000", cached: "1", cacheWrite: null }, "0.1%"],
  ]) {
    await page.evaluate((next) => {
      window.testUsage = { ...next, output: "5" };
    }, sample);
    await page.getByRole("button", { name: "刷新", exact: true }).click();
    await page.waitForFunction((expected) => {
      const fields = [
        ...document.querySelectorAll(".usage-metrics > div"),
      ].filter(
        (field) => field.querySelector("dt")?.textContent === "缓存命中率",
      );
      return (
        fields.length === 2 &&
        fields.every(
          (field) => field.querySelector("dd")?.textContent === expected,
        )
      );
    }, expected);
    assert.deepEqual(await ratios.locator("dd").allTextContents(), [
      expected,
      expected,
    ]);
  }
  await page.evaluate(() => {
    window.healthFixture = {
      recent: Array.from({ length: 32 }, (_, i) => ({
        input: "100",
        cached: i === 31 ? null : "50",
        cacheWrite: i === 0 ? null : "0",
        output: "5",
        changes: i === 0 ? null : i === 31 ? ["tools", "checkpoint"] : [],
      })),
      context: { rules: "10", tools: "20", images: "30", history: "40" },
    };
  });
  await page.getByRole("button", { name: "刷新", exact: true }).click();
  const trend = page.getByRole("region", { name: "逐轮缓存趋势" });
  await trend.locator("tbody tr").last().waitFor();
  assert.equal(await trend.locator("tbody tr").count(), 32);
  const latest = trend.locator("tbody tr").first();
  assert.equal(await latest.locator("td").first().textContent(), "32（最新）");
  assert.match(await latest.innerText(), /工具定义、压缩检查点/);
  assert.match(await latest.innerText(), /未报告/);
  const oldest = trend.locator("tbody tr").last();
  assert.equal(await oldest.locator("td").first().textContent(), "1");
  assert.match(await oldest.innerText(), /暂无对照/);
  assert.equal(await latest.locator("td").nth(2).textContent(), "未报告");
  assert.equal(await latest.locator("td").nth(3).textContent(), "0");
  assert.equal(await oldest.locator("td").nth(2).textContent(), "50");
  assert.equal(await oldest.locator("td").nth(3).textContent(), "—");
  const context = page.getByRole("region", { name: "上下文分项估算" });
  assert.match(await context.innerText(), /10.0%/);
  assert.match(await context.innerText(), /40.0%/);
  assert.equal(await page.getByRole("alert").count(), 0);
  if (process.env.CLEW_USAGE_SCREENSHOT) {
    await page.addStyleTag({ path: `${desktop}/dist/renderer/index.css` });
    const viewport = trend.locator("div").first();
    assert.equal(await viewport.evaluate((el) => el.scrollTop), 0);
    assert.ok(
      await latest.evaluate(
        (el) =>
          el.getBoundingClientRect().bottom <=
          el.closest("div").getBoundingClientRect().bottom,
      ),
    );
    await page.screenshot({ path: process.env.CLEW_USAGE_SCREENSHOT });
    await oldest.scrollIntoViewIfNeeded();
    assert.ok(await viewport.evaluate((el) => el.scrollTop > 0));
  }
  await page.evaluate(() => {
    window.healthFixture.recent = window.healthFixture.recent.map((sample) => ({
      ...sample,
      cacheWrite: null,
    }));
  });
  await page.getByRole("button", { name: "刷新", exact: true }).click();
  await trend.getByRole("columnheader", { name: "读", exact: true }).waitFor();
  assert.equal(
    await trend.getByRole("columnheader", { name: "写", exact: true }).count(),
    0,
  );
  assert.equal(await trend.locator("tbody tr").count(), 32);
  assert.equal(
    await trend.locator("tbody tr").last().locator("td").nth(2).textContent(),
    "50",
  );
  await page.evaluate(() => {
    window.healthFixture = {};
  });
  await page.getByRole("button", { name: "刷新", exact: true }).click();
  await page.getByText("暂无分项记录", { exact: true }).waitFor();
  await page.getByText("暂无普通样本", { exact: true }).waitFor();
  assert.deepEqual(errors, []);
  console.log(
    "Usage panel: cumulative/recent cache ratios and edge cases passed",
  );
} finally {
  await browser.close();
}
