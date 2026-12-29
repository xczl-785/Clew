// Actual settings renderer; verify independent image roles using a synthetic settings bridge.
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
const official = {
  backend: "anthropic_sdk",
  label: "Anthropic SDK",
  baseUrl: "https://api.anthropic.com/v1/",
  protocols: ["anthropic_messages"],
  protocolAutomatic: false,
  authKind: "key",
  catalogAvailable: true,
};
const catalogs = [];
const keyMounts = [];
let state = {
  status: "configured",
  version: "v1",
  providers: [official],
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
    if (kind === "service" && draft.backend === official.backend) {
      assert.deepEqual(draft, {
        backend: official.backend,
        serviceName: "Official fixture",
        auth: { kind: "protected" },
      });
      state = {
        ...state,
        version: "v2",
        services: [
          ...state.services,
          {
            ...service,
            backend: official.backend,
            id: "official-fixture",
            label: draft.serviceName,
            displayName: draft.serviceName,
            baseUrl: official.baseUrl,
            authKind: "protected",
            credentialStatus: "available",
            catalogAvailable: true,
          },
        ],
      };
      return { state: { ...state, savedServiceId: "official-fixture" } };
    }
    if (
      kind === "profile" &&
      draft.protocol === "anthropic_messages" &&
      (draft.backend === "custom" || draft.serviceId === service.id)
    ) {
      const profile = {
        id: "custom-anthropic-fixture",
        service: service.id,
        model: draft.model,
        protocol: draft.protocol,
        imageInput: draft.imageInput,
        toolImageInput: draft.toolImageInput ?? false,
        credentialStatus: "not_required",
        visible: true,
      };
      state = {
        ...state,
        profiles: [
          ...state.profiles.filter((item) => item.id !== profile.id),
          profile,
        ],
      };
      return { state: { ...state, savedProfileId: profile.id } };
    }
    if (draft.serviceId) {
      const current = state.services.find(
        (service) => service.id === draft.serviceId,
      );
      if (draft.additionalTools !== undefined)
        current.additionalTools = draft.additionalTools;
    }
    return { state };
  });
  await page.exposeFunction("testMount", (draft) => {
    keyMounts.push(draft);
    return { ready: true, hasValue: draft.backend === official.backend };
  });
  await page.exposeFunction("testCatalog", (version, command) => {
    assert.equal(version, state.version);
    assert.deepEqual(command, {
      serviceId: "official-fixture",
      action: "refresh",
    });
    catalogs.push(command);
    const catalogErrorCode =
      catalogs.length === 1 ? "model_access_http_401" : null;
    state = {
      ...state,
      services: state.services.map((entry) =>
        entry.id === command.serviceId ? { ...entry, catalogErrorCode } : entry,
      ),
    };
    if (catalogErrorCode) return state;
    state = {
      ...state,
      profiles: [
        ...state.profiles,
        {
          id: "official-anthropic-fixture",
          service: command.serviceId,
          model: "claude-catalog-fixture",
          protocol: "anthropic_messages",
          credentialStatus: "available",
          visible: true,
        },
      ],
    };
    return state;
  });
  await page.goto(origin);
  await page.evaluate(() => {
    const save = async (...args) => {
      const result = await window.testSave(...args);
      if (result.error) throw Error(result.error);
      return result.state;
    };
    let lastKeyStatus = { ready: true, hasValue: false };
    window.keyPositions = [];
    window.fieldId = "";
    window.focusedField = "";

    window.clew = {
      desktopSources: async () => [],
      protectedKeyMount: async (_project, _version, draft, fieldId) => {
        window.fieldId = fieldId;
        const status = await window.testMount(draft);
        lastKeyStatus = status;
        return status;
      },
      protectedKeyStatus: async () => lastKeyStatus,
      protectedKeyPosition: async (_fieldId, bounds) => {
        window.keyPositions.push(bounds);
      },
      protectedKeyFocus: async (fieldId) => {
        window.focusedField = fieldId;
      },
      onProtectedKeyTab: (listener) => {
        window.keyTab = listener;
        return () => {
          if (window.keyTab === listener) window.keyTab = undefined;
        };
      },

      protectedKeyUnmount: async () => {},
      modelSettings: () => window.testSettings(),
      modelServiceAction: (_project, version, action) =>
        window.testCatalog(version, action),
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
  const keySlot = dialog.locator("[data-protected-key-field]");
  await keySlot.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await keySlot.filter({ hasText: "sk-..." }).waitFor();
  assert.equal(await dialog.locator('input[type="password"]').count(), 0);
  await page.waitForFunction(() => window.keyPositions.at(-1)?.width > 0);
  const protocolTrigger = dialog.getByTestId("model-setup-protocol");
  await protocolTrigger.click();
  await page.getByRole("option", { name: "Responses", exact: true }).waitFor();
  await page.waitForFunction(() => window.keyPositions.at(-1) === null);
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => window.keyPositions.at(-1)?.width > 0);
  await keySlot.focus();
  await page.waitForFunction(() => window.focusedField === window.fieldId);
  await page.evaluate(() =>
    window.keyTab({ fieldId: window.fieldId, backward: true }),
  );
  assert(await checkbox.evaluate((el) => el === document.activeElement));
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
  await dialog.getByTestId("model-setup-protocol").click();
  await page
    .getByRole("option", { name: "Chat Completions", exact: true })
    .click();
  await checkbox.waitFor({ state: "hidden" });
  const chat = await submit();
  assert.equal(chat.protocol, "chat_completions");
  assert.equal(chat.toolImageInput, undefined);
  await open();
  const protocol = dialog.getByTestId("model-setup-protocol");
  await protocol.click();
  await page
    .getByRole("option", { name: "Anthropic Messages", exact: true })
    .click();
  await checkbox.waitFor({ state: "visible" });
  assert.equal(await checkbox.isChecked(), false);
  assert.equal(
    await dialog.getByRole("checkbox", { name: "启用增量工具声明" }).count(),
    0,
  );
  await checkbox.check();
  const anthropic = await submit();
  assert.equal(anthropic.protocol, "anthropic_messages");
  assert.equal(anthropic.toolImageInput, true);
  assert.equal(anthropic.imageInput, "auto");
  assert.equal(Object.hasOwn(anthropic, "additionalTools"), false);

  await page.getByRole("button", { name: "模型", exact: true }).click();
  await page
    .getByRole("button", { name: /编辑模型：local-responses-model/ })
    .click();
  const customProfile = page.getByTestId("model-profile-form");
  assert.equal(
    await customProfile
      .getByRole("combobox", { name: "协议", exact: true })
      .innerText(),
    "Anthropic Messages",
  );
  const reopenedImages = customProfile.getByRole("checkbox", {
    name: "允许工具回图",
  });
  assert.equal(await reopenedImages.isChecked(), true);
  await reopenedImages.uncheck();
  await customProfile.locator("button[type=submit]").click();
  await customProfile.waitFor({ state: "hidden" });
  assert.equal(saves.at(-1).draft.toolImageInput, false);

  await page.getByRole("button", { name: "服务", exact: true }).click();
  const officialRow = page.locator(
    '[data-testid="model-provider-row"][data-backend="anthropic_sdk"]',
  );
  await officialRow.getByRole("button", { name: "连接", exact: true }).click();
  const connect = page.getByRole("dialog", { name: "连接 Anthropic" });
  await connect
    .getByRole("textbox", { name: "接入名称" })
    .fill("Official fixture");
  assert.equal(await connect.getByTestId("model-setup-endpoint").count(), 0);

  await connect.getByTestId("model-service-save").click();
  await connect.waitFor({ state: "hidden" });
  assert.deepEqual(keyMounts.at(-1), { backend: "anthropic_sdk" });
  const savedService = page.locator(
    '[data-testid="model-service-row"][data-service="official-fixture"]',
  );
  await savedService.getByText(/上次模型列表读取失败/).waitFor();
  await savedService.getByRole("button", { name: "重试", exact: true }).click();
  await savedService
    .getByText(/上次模型列表读取失败/)
    .waitFor({ state: "hidden" });

  await page.getByRole("button", { name: "模型", exact: true }).click();
  await page
    .getByRole("button", { name: /编辑模型：claude-catalog-fixture/ })
    .click();
  const fixed = page.getByTestId("model-profile-form");
  const fixedProtocol = fixed.getByRole("combobox", {
    name: "协议",
    exact: true,
  });
  assert.equal(await fixedProtocol.innerText(), "Anthropic Messages");
  await fixedProtocol.click();
  assert.deepEqual(await page.getByRole("option").allTextContents(), [
    "Anthropic Messages",
  ]);
  await page.keyboard.press("Escape");
  assert.equal(
    await fixed.getByRole("checkbox", { name: "允许工具回图" }).count(),
    0,
  );
  assert.deepEqual(catalogs, [
    { serviceId: "official-fixture", action: "refresh" },
    { serviceId: "official-fixture", action: "refresh" },
  ]);
  assert.deepEqual(errors, []);
  console.log(
    "Custom Responses, Chat, and Anthropic retain independent image roles; Anthropic Custom edits round-trip and official Anthropic attaches its protected key to a fixed backend, refreshes catalog separately, and reads back its only protocol",
  );
} finally {
  await browser.close();
}
