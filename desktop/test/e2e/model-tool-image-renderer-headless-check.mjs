// Actual settings renderer; verify independent image roles using a synthetic settings bridge.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const desktop = fileURLToPath(new URL("../..", import.meta.url));
const { outputFiles } = await build({
  stdin: {
    contents: `import { createRoot } from "react-dom/client";
import { ModelManagement } from "./src/renderer/ModelManagement";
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
          body: '<!doctype html><meta charset="utf-8"><div id="root"></div>',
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
  const checkbox = dialog.getByRole("checkbox", { name: "允许工具回图" });
  const open = async () => {
    await create.click();
    await dialog
      .getByTestId("model-setup-service-name")
      .fill("Tool image fixture");
    await dialog
      .getByTestId("model-setup-endpoint")
      .fill("http://127.0.0.1:9051/v1");
    await dialog
      .getByTestId("model-setup-model-id")
      .fill("local-responses-model");
  };
  const submit = async () => {
    await dialog.locator("button[type=submit]").click();
    await dialog.waitFor({ state: "hidden" });
    return saves.at(-1).draft;
  };

  await open();
  assert.equal(await checkbox.isChecked(), false);
  await dialog.getByText(/与用户图片输入分开/).waitFor();
  assert.equal((await submit()).toolImageInput, undefined);

  await open();
  await checkbox.check();
  const saved = await submit();
  assert.equal(saved.toolImageInput, true);
  assert.equal(saved.imageInput, "auto");
  assert.equal(saved.additionalTools, false);

  await open();
  await checkbox.check();
  await dialog.getByTestId("model-setup-model-id").fill("another-model");
  assert.equal(await checkbox.isChecked(), false);
  await checkbox.check();
  await dialog
    .getByTestId("model-setup-protocol")
    .selectOption("chat_completions");
  await checkbox.waitFor({ state: "hidden" });
  const chat = await submit();
  assert.equal(chat.protocol, "chat_completions");
  assert.equal(chat.toolImageInput, undefined);
  assert.deepEqual(errors, []);
  console.log(
    "Responses tool images default off, save only explicit opt-in, reset on target change; Chat omits it; user images and incremental tools unchanged",
  );
} finally {
  await browser.close();
}
