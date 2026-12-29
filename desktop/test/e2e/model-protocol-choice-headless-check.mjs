// Actual SDK model editor, synthetic settings bridge; no network or credential access.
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
  id: "sdk-fixture",
  label: "Fixture",
  displayName: "Fixture",
  backend: "deepseek_sdk",
  baseUrl: "https://api.deepseek.com/v1/",
  authKind: "environment",
  connected: true,
  probeAvailable: false,
  visible: true,
};
const profile = {
  id: "test-profile",
  model: "deepseek-v4-pro",
  service: "sdk-fixture",
  credentialStatus: "available",
  visible: true,
  protocol: "chat_completions",
  protocolChoice: "chat_completions",
};
let state = {
  status: "configured",
  version: "v1",
  defaultProfile: profile.id,
  providers: [
    {
      backend: service.backend,
      label: "DeepSeek",
      baseUrl: service.baseUrl,
      protocols: ["responses", "chat_completions"],
      protocolAutomatic: true,
    },
  ],
  services: [service],
  profiles: [profile],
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
    assert.deepEqual(draft.auth, { kind: "keep" });
    state = {
      ...state,
      version: "v2",
      profiles: [
        { ...profile, protocolChoice: draft.protocol, protocol: "responses" },
      ],
    };
    return { state: { ...state, savedProfileId: profile.id } };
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
  await page.getByRole("button", { name: "模型", exact: true }).click();
  const edit = page.getByRole("button", { name: /编辑模型：/ });
  await edit.click();
  const form = page.getByTestId("model-profile-form");
  const choice = form.getByRole("combobox", { name: "协议", exact: true });
  assert.equal(await choice.innerText(), "Chat Completions");
  await choice.focus();
  await choice.press("Space");
  await page
    .getByRole("option", { name: "自动（优先 Responses）", exact: true })
    .click();
  await form.locator("button[type=submit]").click();
  await form.waitFor({ state: "hidden" });
  assert.deepEqual(
    saves.map((x) => [x.draft.profileId, x.draft.protocol]),
    [[profile.id, "auto"]],
  );
  await edit.click();
  assert.equal(await choice.innerText(), "自动（优先 Responses）");
  await form.getByText("当前协议：Responses", { exact: true }).waitFor();
  assert.deepEqual(errors, []);
  console.log(
    "SDK model editor preserves old Chat, saves explicit Auto, and reopens showing the effective Responses protocol",
  );
} finally {
  await browser.close();
}
