// Real Clew settings renderer in a headless Chromium shell. The Electron
// window, native dialogs and OS credential store are deliberately not loaded.
import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const { outputFiles } = await build({
  stdin: {
    contents: `import { createRoot } from "react-dom/client";
import { ModelManagement } from "./src/renderer/ModelManagement";
import "./src/renderer/styles/index.css";
createRoot(document.getElementById("root")).render(
  <ModelManagement embedded close={() => {}} accepted={() => {}} />,
);`,
    resolveDir: desktop,
    loader: "tsx",
    sourcefile: "model-intake-check.tsx",
  },
  outdir: path.join(desktop, "dist"),
  write: false,
  bundle: true,
  jsx: "automatic",
  plugins: [rendererStyles()],
  logLevel: "silent",
});

const saved = {
  id: "custom-proof",
  label: "Local test connection",
  displayName: "Local test connection",
  backend: "custom",
  baseUrl: "http://127.0.0.1:9010/v1",
  authKind: "none",
  connected: true,
  probeAvailable: true,
};
let state = {
  status: "ready",
  version: "fixture-v1",
  defaultProfile: null,
  providers: [],
  services: [saved],
  profiles: [],
};
const calls = [];
let refreshCount = 0;
const catalogFailures = [
  ["model_access_http_401", /HTTP 401.*认证失败/],
  ["model_access_http_403", /HTTP 403.*访问被拒绝/],
  ["model_access_http_404", /HTTP 404.*不代表模型调用不可用/],
  ["model_access_timeout", /请求超时.*检查网络和服务状态/],
];
assert.equal(outputFiles.length, 2);
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL
    ? { executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL }
    : {}),
  args: ["--disable-background-networking"],
});
try {
  const page = await browser.newPage({ locale: "zh-CN" });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const origin = "http://model-intake.fixture";
  const assets = {
    "model-intake-check.js": outputFiles.find((file) =>
      file.path.endsWith(".js"),
    )?.text,
    "model-intake-check.css": outputFiles.find((file) =>
      file.path.endsWith(".css"),
    )?.text,
  };
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== origin) return route.abort();
    if (url.pathname === "/") {
      return route.fulfill({
        contentType: "text/html; charset=utf-8",
        body: `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<link rel="stylesheet" href="/model-intake-check.css"></head>
<body><div id="root"></div><script src="/model-intake-check.js"></script></body></html>`,
      });
    }
    const file = url.pathname.slice(1);
    return assets[file] === undefined
      ? route.abort()
      : route.fulfill({
          contentType: file.endsWith(".css")
            ? "text/css; charset=utf-8"
            : "application/javascript; charset=utf-8",
          body: assets[file],
        });
  });
  await page.exposeFunction("testSettings", () => state);
  await page.exposeFunction("testAction", (version, params) => {
    calls.push({ version, ...params });
    assert.equal(version, state.version);
    assert.equal(params.serviceId, saved.id);
    if (params.action === "refresh") {
      const failure = catalogFailures[refreshCount++];
      if (failure)
        return {
          ...state,
          services: [
            {
              ...saved,
              catalogErrorCode: failure[0],
              catalogError: "fixture-upstream-text-must-not-be-rendered",
            },
          ],
        };
      return {
        ...state,
        services: [
          {
            ...saved,
            catalogAt: 1800000000,
            catalogModels: [{ id: "member", label: "Catalog member" }],
          },
        ],
      };
    }
    assert.equal(params.action, "disconnect");
    state = { ...state, version: "fixture-v3", services: [], profiles: [] };
    return state;
  });
  await page.exposeFunction("testSaveProfile", (version, draft) => {
    calls.push({ version, draft });
    assert.equal(version, state.version);
    assert.equal(draft.serviceId, saved.id);
    assert.equal(draft.model, "member");
    assert.equal(draft.makeDefault, false);
    state = {
      ...state,
      version: "fixture-v2",
      profiles: [
        {
          id: "saved-profile",
          model: draft.model,
          service: saved.id,
          displayName: draft.displayName,
          protocol: draft.protocol,
        },
      ],
    };
    return state;
  });
  await page.addInitScript(() => {
    window.clew = {
      desktopSources: async () => [],
      modelSettings: () => window.testSettings(),
      modelServiceAction: (_project, version, params) =>
        window.testAction(version, params),
      saveModelSetup: (_project, version, draft) =>
        window.testSaveProfile(version, draft),
    };
  });

  await page.goto(origin);
  try {
    await page.getByRole("button", { name: "服务", exact: true }).click();
  } catch (error) {
    throw new Error(
      `Could not render settings: ${await page.locator("body").innerText()}; ${errors.join("; ")}`,
      { cause: error },
    );
  }
  const service = page.getByTestId("model-service-row");
  await service.getByRole("button", { name: "编辑", exact: true }).click();
  const editor = page.getByTestId("model-service-dialog");
  await editor
    .getByRole("heading", { name: new RegExp(saved.displayName) })
    .waitFor();
  assert.equal(await editor.getByLabel("接入名称", { exact: true }).count(), 0);
  const query = editor.getByRole("button", { name: "查询模型", exact: true });
  const endpoint = editor.getByTestId("model-setup-endpoint");
  await endpoint.fill("http://127.0.0.1:9080/v1");
  assert(await query.isDisabled());
  await editor.getByRole("button", { name: "取消", exact: true }).click();
  assert.deepEqual(calls, []);
  await service.getByRole("button", { name: "编辑", exact: true }).click();
  assert.equal(await endpoint.inputValue(), saved.baseUrl);
  for (const [index, [, message]] of catalogFailures.entries()) {
    await query.click();
    await service.getByText(message).waitFor({ state: "attached" });
    assert.equal(await page.getByText(/fixture-upstream-text/).count(), 0);
    assert.equal(
      await editor.getByText("Catalog member", { exact: true }).count(),
      0,
    );
    assert.equal(calls.length, index + 1);
    assert.equal(state.profiles.length, 0);
  }
  await query.click();
  await editor.getByText("Catalog member", { exact: true }).waitFor();
  assert.equal(await service.getByText(catalogFailures.at(-1)[1]).count(), 0);
  const catalogCalls = catalogFailures.length + 1;
  assert.equal(calls.length, catalogCalls);
  assert.equal(state.profiles.length, 0);
  const add = editor.getByRole("button", { name: "添加", exact: true });
  const dialog = page.getByRole("dialog", { name: "添加模型", exact: true });
  await add.click();
  assert.equal(
    await dialog.getByLabel("模型 ID", { exact: true }).inputValue(),
    "member",
  );
  assert.equal(
    await dialog
      .getByRole("checkbox", { name: "设为共享默认模型" })
      .isChecked(),
    false,
  );
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(calls.length, catalogCalls);
  await page.waitForFunction(
    () => document.activeElement?.textContent?.trim() === "添加",
  );
  await add.click();
  await dialog.locator("button[type=submit]").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(state.defaultProfile, null);
  await editor.getByRole("button", { name: "取消", exact: true }).click();
  await editor.waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "模型", exact: true }).click();
  await page.getByText("Catalog member", { exact: true }).waitFor();
  await page.getByRole("button", { name: "服务", exact: true }).click();
  await service.getByRole("button", { name: "断开", exact: true }).click();
  await service.waitFor({ state: "hidden" });
  assert.equal(state.profiles.length, 0);
  assert.deepEqual(errors, []);
  assert.equal(calls.length, catalogCalls + 2);
  console.log(
    "PASS Custom edit, safe directory failure/retry, candidate cancel/focus, explicit add without default and exact disconnect IPC",
  );
} finally {
  await browser.close();
}
