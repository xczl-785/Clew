// Actual settings renderer in headless Chromium; bridge and configuration are synthetic.
import assert from "node:assert/strict";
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
  },
  outdir: desktop,
  write: false,
  bundle: true,
  jsx: "automatic",
  plugins: [rendererStyles()],
});
const service = {
  id: "existing-custom",
  label: "Existing fixture",
  displayName: "Existing fixture",
  backend: "custom",
  baseUrl: "http://127.0.0.1:9010/v1",
  authKind: "none",
  connected: true,
  probeAvailable: false,
  additionalTools: true,
};
let state = {
  status: "ready",
  version: "v1",
  providers: [],
  services: [service],
  profiles: [],
};
const saves = [];
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL
    ? { executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL }
    : {}),
  args: ["--disable-background-networking"],
});
try {
  const page = await browser.newPage({ locale: "zh-CN" });
  const origin = "http://clew-custom.fixture.localhost";
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/*", (route) =>
    route.request().url() === origin + "/"
      ? route.fulfill({
          contentType: "text/html",
          body: '<!doctype html><meta charset="utf-8"><style>html,body,#root{min-height:100vh;margin:0}*{box-sizing:border-box}</style><div id="root"></div>',
        })
      : route.abort(),
  );
  page.setDefaultTimeout(5000);
  await page.exposeFunction("testSettings", () => state);
  await page.exposeFunction("testSave", (kind, version, draft) => {
    if (version !== state.version) return { error: "version_conflict" };
    saves.push({ kind, version, draft });
    if (draft.serviceId) {
      const current = state.services.find(
        (service) => service.id === draft.serviceId,
      );
      if (draft.additionalTools !== undefined)
        current.additionalTools = draft.additionalTools;
    }
    return { state };
  });
  await page.goto(origin);
  await page.evaluate(() => {
    const save = async (...args) => {
      const result = await window.testSave(...args);
      if (result.error) throw Error(result.error);
      return result.state;
    };
    window.clew = {
      desktopSources: async () => [],
      protectedKeyMount: async () => ({ ready: true, hasValue: false }),
      protectedKeyStatus: async () => ({ ready: true, hasValue: false }),
      protectedKeyPosition: async () => {},
      protectedKeyUnmount: async () => {},
      modelSettings: () => window.testSettings(),
      saveModelSetup: (_project, version, draft) =>
        save("profile", version, draft),
      saveModelService: (_project, version, draft) =>
        save("service", version, draft),
    };
  });
  await page.addStyleTag({
    content: outputFiles.find((file) => file.path.endsWith(".css")).text,
  });
  await page.addScriptTag({
    content: outputFiles.find((file) => file.path.endsWith(".js")).text,
  });
  await page.getByRole("button", { name: "服务", exact: true }).click();
  const create = page.getByRole("button", {
    name: "添加自定义服务",
    exact: true,
  });
  const dialog = page.getByRole("dialog", {
    name: "添加自定义服务",
    exact: true,
  });
  const checkbox = (root) =>
    root.getByRole("checkbox", { name: "启用增量工具声明" });
  for (const kind of ["service", "profile"]) {
    await create.click();
    assert.equal(await checkbox(dialog).isChecked(), false);
    await dialog.getByText(/仅确认端点支持 Responses/).waitFor();
    assert(
      await checkbox(dialog).evaluate(
        (e) => e.getBoundingClientRect().width < 32,
      ),
    );
    await dialog.getByTestId("model-setup-service-name").fill("New fixture");
    await dialog
      .getByTestId("model-setup-endpoint")
      .fill("http://127.0.0.1:9050/v1");
    await checkbox(dialog).check();
    if (kind === "profile") {
      await dialog.getByTestId("model-setup-model-id").fill("synthetic");
      await dialog.getByTestId("model-setup-protocol").click();
      await page
        .getByRole("option", { name: "Responses", exact: true })
        .click();
    }
    await dialog.locator("button[type=submit]").click();
    await dialog.waitFor({ state: "hidden" });
    assert.equal(saves.at(-1).kind, kind);
    assert.equal(saves.at(-1).draft.additionalTools, true);
  }

  const row = page.getByTestId("model-service-row");
  const editor = page.getByTestId("model-service-form");
  const open = () =>
    row.getByRole("button", { name: "编辑", exact: true }).click();
  const submit = () => editor.getByTestId("model-service-save").click();
  await open();
  assert.equal(await checkbox(editor).isChecked(), true);
  state = {
    ...state,
    version: "v2",
    services: [{ ...service, additionalTools: false }],
  };
  await submit();
  await editor.getByRole("button", { name: "读取最新配置并保留草稿" }).click();
  await editor.getByText("已读取最新配置，请核对草稿后再次保存。").waitFor();
  assert.equal(await checkbox(editor).isChecked(), false);
  await submit();
  await editor.waitFor({ state: "hidden" });
  assert.equal(saves.at(-1).version, "v2");
  assert.equal(saves.at(-1).draft.additionalTools, undefined);
  await open();
  await checkbox(editor).check();
  await submit();
  await editor.waitFor({ state: "hidden" });
  await open();
  assert.equal(await checkbox(editor).isChecked(), true);
  await editor
    .getByTestId("model-setup-endpoint")
    .fill("http://127.0.0.1:9060/v1");
  assert.equal(await checkbox(editor).isChecked(), false);
  await editor.getByRole("button", { name: "取消", exact: true }).click();
  assert.deepEqual(errors, []);
  console.log(
    "PASS GUI Custom creation both paths, hint, persistence projection, configuration conflict, and endpoint change",
  );
} finally {
  await browser.close();
}
