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
  assert.deepEqual(errors, []);
  console.log(
    "Usage panel: cumulative/recent cache ratios and edge cases passed",
  );
} finally {
  await browser.close();
}
