// Real headless Chromium rendering; synthetic bridge only. No Google/credentials/native window.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { fileURLToPath } from "node:url";
import path from "node:path";
import fs from "node:fs/promises";
const here = path.dirname(fileURLToPath(import.meta.url));
const output = process.env.CBA_QA_OUTPUT;
const result = await build({
  stdin: {
    resolveDir: here,
    loader: "tsx",
    contents: `import React from 'react'; import {createRoot} from 'react-dom/client'; import {ModelManagement} from './ModelManagement'; import {applyLanguage} from './i18n'; import './style.css'; window.setLanguage=(locale)=>applyLanguage({preference:locale,locale,source:'configured',version:'1',writable:true}); const root=createRoot(document.getElementById('root')); window.renderFixture=(serviceId)=>root.render(<ModelManagement key={serviceId||'default'} embedded close={()=>{}} initialServiceId={serviceId} accepted={()=>{}}/>);`,
  },
  bundle: true,
  jsx: "automatic",
  outdir: "out",
  write: false,
});
const js = result.outputFiles.find((f) => f.path.endsWith(".js")).text;
const css = result.outputFiles.find((f) => f.path.endsWith(".css"))?.text ?? "";
const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1100, height: 850 },
  });
  page.setDefaultTimeout(7000);
  await page.route("**/*", (r) =>
    r.request().url() === "https://cba.fixture/"
      ? r.fulfill({
          status: 200,
          contentType: "text/html",
          body: '<div id="root"></div>',
        })
      : r.abort(),
  );
  const errors = [];
  page.on("pageerror", (e) => {
    errors.push(e.message);
    console.error("PAGE", e.message);
  });
  await page.goto("https://cba.fixture/");
  await page.addStyleTag({
    content:
      css +
      "body{overflow:auto}#root{max-width:850px;padding:20px;margin:auto}",
  });
  await page.evaluate(() => {
    let version = 1;
    const profiles = [],
      services = [];
    const calls = [];
    const providers = [
      {
        backend: "gemini_developer",
        label: "Gemini Developer API",
        baseUrl: "https://generativelanguage.googleapis.com/v1beta/",
        protocols: ["gemini_generate_content"],
        authKind: "key",
        catalogAvailable: true,
      },
      {
        backend: "google_vertex",
        label: "Google Cloud Vertex AI",
        baseUrl: "https://aiplatform.googleapis.com/v1/",
        protocols: ["gemini_generate_content"],
        authKind: "google_adc",
        catalogAvailable: false,
      },
    ];
    const snapshot = () => ({
      version: String(version),
      status: services.length ? "configured" : "empty",
      profiles,
      services,
      providers,
      protectedStorage: true,
      canRestore: false,
      defaultProfile: null,
      permission: "ask",
    });
    window.fixture = { calls, snapshot, keyPresent: true };
    window.cba = {
      modelSettings: async () => snapshot(),
      saveModelService: async (pid, v, d) => {
        calls.push({ op: "save", d });
        assertVersion(v);
        version++;
        const backend =
          d.backend ?? services.find((s) => s.id === d.serviceId).backend;
        const p = providers.find((p) => p.backend === backend);
        const authKind =
          d.auth.kind === "keep"
            ? services.find((s) => s.id === d.serviceId).authKind
            : d.auth.kind;
        const row = {
          id: d.serviceId ?? `service-${services.length}`,
          backend,
          displayName: d.serviceName || p.label,
          label: d.serviceName || p.label,
          baseUrl: p.baseUrl,
          authKind,
          credentialStatus:
            authKind === "google_adc"
              ? "adc_configured"
              : "protected_configured",
          connected: true,
          visible: true,
          probeAvailable: false,
          vertex: d.vertex,
          catalogAvailable: p.catalogAvailable,
        };
        const index = services.findIndex((s) => s.id === row.id);
        if (index < 0) {
          services.push(row);
          for (const [model, displayName] of [
            ["gemini-3.8-flash", "Gemini 3.8 Flash"],
            [
              backend === "gemini_developer"
                ? "gemini-3.6-flash"
                : "gemini-3.5-flash",
              backend === "gemini_developer"
                ? "Gemini 3.6 Flash"
                : "Gemini 3.5 Flash",
            ],
            ["gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite"],
          ]) {
            profiles.push({
              id: row.id + ":" + model,
              service: row.id,
              model,
              displayName,
              protocol: "gemini_generate_content",
              visible: true,
              reasoning: { mode: "service_default" },
              credentialStatus: row.credentialStatus,
            });
          }
        } else services[index] = row;
        return snapshot();
      },
      saveModelSetup: async (pid, v, d) => {
        calls.push({ op: "add", d });
        assertVersion(v);
        version++;
        profiles.push({
          id: `profile-${profiles.length}`,
          service: d.serviceId,
          model: d.model,
          displayName: d.displayName,
          backend: services.find((s) => s.id === d.serviceId).backend,
          protocol: d.protocol,
          credentialStatus: services.find((s) => s.id === d.serviceId)
            .credentialStatus,
          visible: true,
          contextWindowTokens: 64000,
          maxOutputTokens: 8192,
          reasoning: { mode: "service_default" },
        });
        return { ...snapshot(), savedProfileId: profiles.at(-1).id };
      },
      modelServiceAction: async (pid, v, d) => {
        calls.push({ op: d.action, d });
        assertVersion(v);
        if (d.action === "refresh") throw Error("google_catalog_unavailable");
        if (d.action === "disconnect") {
          version++;
          const i = services.findIndex((s) => s.id === d.serviceId);
          services.splice(i, 1);
          for (let i = profiles.length - 1; i >= 0; i--)
            if (profiles[i].service === d.serviceId) profiles.splice(i, 1);
        }
        return snapshot();
      },
      protectedKeyMount: async () => ({
        ready: true,
        hasValue: window.fixture.keyPresent,
      }),
      protectedKeyStatus: async () => ({
        ready: true,
        hasValue: window.fixture.keyPresent,
      }),
      protectedKeyUnmount: async () => {},
      protectedKeyPosition: async () => {},
      protectedKeyTheme: async () => {},
      protectedKeyFocus: async () => {},
      onProtectedKeyTab: () => () => {},
    };
    function assertVersion(v) {
      if (v !== String(version)) throw Error("version_conflict");
    }
  });
  await page.addScriptTag({ content: js });
  await page.evaluate(() => window.renderFixture());
  const section = page.locator(".model-section-switcher");
  await section.getByRole("button", { name: "服务", exact: true }).click();
  const developer = page.locator(
    '[data-testid="model-provider-row"][data-backend="gemini_developer"]',
  );
  await developer.getByRole("button", { name: "连接", exact: true }).click();
  await developer.getByLabel("接入名称").fill("Developer fixture");
  await developer.getByTestId("model-service-save").click();
  assert.equal(
    (await page.evaluate(() => window.fixture.calls)).length,
    1,
    "save performs no refresh/probe",
  );
  const saved = page.locator('[data-service="service-0"]');
  await saved.getByRole("button", { name: "查看模型" }).click();
  const group = page
    .locator(".model-visibility-group")
    .filter({ hasText: "Developer fixture" });
  await group.getByText("Gemini 3.8 Flash", { exact: true }).waitFor();
  assert.equal(await group.getByTestId("model-setup-row").count(), 3);
  assert.equal(await group.getByText(/不代表|无法验证/).count(), 0);
  const dialog = page.getByRole("dialog");
  await group
    .getByRole("button", { name: "刷新模型：Developer fixture" })
    .click();
  await page.getByText(/Google 模型目录暂不可用/).waitFor();
  assert.equal(
    (await page.evaluate(() => window.fixture.snapshot().profiles)).length,
    3,
  );
  await section.getByRole("button", { name: "服务", exact: true }).click();
  const vertex = page.locator(
    '[data-testid="model-provider-row"][data-backend="google_vertex"]',
  );
  await vertex.getByRole("button", { name: "连接", exact: true }).click();
  assert.equal(await vertex.getByLabel("认证方式").inputValue(), "google_adc");
  assert.equal(
    await vertex.getByLabel("位置", { exact: true }).inputValue(),
    "global",
  );
  assert.equal(
    await vertex.locator('[data-testid="protected-key-field"]').count(),
    0,
  );
  assert.equal(
    await vertex
      .getByText("gcloud auth application-default login", { exact: true })
      .count(),
    1,
  );
  assert.equal(
    await vertex.getByRole("textbox").count(),
    3,
    "name, resource project, and location only",
  );
  const beforeVertex = await page.evaluate(() => window.fixture.calls.length);
  await vertex.getByTestId("model-service-save").click();
  assert.equal(
    await page.evaluate(() => window.fixture.calls.length),
    beforeVertex,
    "resource project is required",
  );
  if (output) {
    await fs.mkdir(output, { recursive: true });
    await page.screenshot({
      path: path.join(output, "vertex-adc-form.png"),
      fullPage: true,
    });
  }
  await vertex.getByLabel("接入名称").fill("Vertex fixture");
  await vertex.getByLabel("资源项目 ID").fill("fixture-project");
  await vertex.getByTestId("model-service-save").click();
  const vs = (await page.evaluate(() => window.fixture.calls))
    .filter((c) => c.op === "save")
    .at(-1);
  assert.deepEqual(vs.d.vertex, {
    project: "fixture-project",
    location: "global",
  });
  assert.equal(vs.d.auth.kind, "google_adc");
  assert.equal(
    await page.evaluate(() => window.fixture.calls.length),
    beforeVertex + 1,
    "save does not read discovery or invoke generation",
  );
  const savedVertex = page.locator('[data-service="service-1"]');
  await savedVertex
    .getByText("资源项目 ID: fixture-project · 位置: global")
    .waitFor();
  await page
    .locator('[data-service="service-1"]')
    .getByRole("button", { name: "查看模型" })
    .click();
  const vg = page
    .locator(".model-visibility-group")
    .filter({ hasText: "Vertex fixture" });
  assert.equal(await vg.getByRole("button", { name: /刷新模型/ }).count(), 0);
  assert.equal(
    await vg.getByRole("button", { name: "添加模型", exact: true }).count(),
    1,
  );
  for (const locale of ["en", "zh-Hant", "zh-Hans"]) {
    await page.evaluate((l) => window.setLanguage(l), locale);
    await page.setViewportSize({ width: 680, height: 850 });
    assert.equal(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
      true,
      "no narrow overflow",
    );
  }
  if (output) {
    await fs.mkdir(output, { recursive: true });
    await page.screenshot({
      path: path.join(output, "google-working-models.png"),
      fullPage: true,
    });
  }
  await vg
    .getByRole("button", { name: "添加模型", exact: true })
    .first()
    .click();
  await dialog
    .getByLabel("模型 ID", { exact: true })
    .fill("exact-vertex-model-id");
  await dialog.getByRole("button", { name: "保存模型", exact: true }).click();
  await vg.getByText("exact-vertex-model-id", { exact: true }).waitFor();
  const va = (await page.evaluate(() => window.fixture.calls))
    .filter((c) => c.op === "add")
    .at(-1);
  assert.equal(va.d.serviceId, "service-1");
  assert.equal(va.d.model, "exact-vertex-model-id");
  assert.equal(va.d.makeDefault, false);
  await page.evaluate(() => window.renderFixture("service-1"));
  await savedVertex.getByLabel("资源项目 ID").waitFor();
  assert.equal(
    await savedVertex.getByLabel("位置", { exact: true }).inputValue(),
    "global",
  );
  assert.equal(
    await page
      .locator('[data-service="service-0"] [data-testid="model-service-form"]')
      .count(),
    0,
  );
  await savedVertex.getByLabel("位置", { exact: true }).fill("us-central1");
  await savedVertex.getByTestId("model-service-save").click();
  await savedVertex
    .getByText("资源项目 ID: fixture-project · 位置: us-central1")
    .waitFor();
  // ADC mode is fixed on saved connections. Create Key in the same Vertex entry.
  await savedVertex.getByRole("button", { name: "编辑", exact: true }).click();
  assert.equal(await savedVertex.getByLabel("认证方式").count(), 0);
  assert.equal(
    await savedVertex.locator("[data-protected-key-field]").count(),
    0,
  );
  await savedVertex.getByRole("button", { name: "取消", exact: true }).click();
  await vertex.getByRole("button", { name: "连接", exact: true }).click();
  await vertex.getByLabel("认证方式").selectOption("protected");
  await vertex.getByLabel("接入名称").fill("Vertex Key fixture");
  assert.equal(await vertex.getByLabel("资源项目 ID").count(), 0);
  assert.equal(await vertex.getByLabel("位置", { exact: true }).count(), 0);
  assert.equal(
    await vertex.getByText("gcloud auth application-default login").count(),
    0,
  );
  await vertex
    .locator("[data-protected-key-field]")
    .evaluate((el) => el.scrollIntoView({ block: "center" }));
  await page.waitForFunction(
    () =>
      !document.querySelector(
        '[data-testid="model-provider-row"][data-backend="google_vertex"] [data-testid="model-service-save"]',
      ).disabled,
  );
  if (output)
    await page.screenshot({
      path: path.join(output, "vertex-key-create.png"),
      fullPage: true,
    });
  const beforeKey = await page.evaluate(() => window.fixture.calls.length);
  await vertex.getByTestId("model-service-save").click();
  const keyCreate = (await page.evaluate(() => window.fixture.calls)).at(-1);
  assert.deepEqual(keyCreate, {
    op: "save",
    d: {
      backend: "google_vertex",
      serviceName: "Vertex Key fixture",
      auth: { kind: "protected" },
    },
  });
  assert.equal(
    await page.evaluate(() => window.fixture.calls.length),
    beforeKey + 1,
    "Key save causes no catalog/probe/default request",
  );
  const savedKey = page.locator('[data-service="service-2"]');
  await savedKey.getByText("API Key", { exact: true }).waitFor();
  await savedKey.getByRole("button", { name: "查看模型" }).click();
  const kg = page
    .locator(".model-visibility-group")
    .filter({ hasText: "Vertex Key fixture" });
  assert.equal(await kg.getByRole("button", { name: /刷新模型/ }).count(), 0);
  await kg
    .getByRole("button", { name: "添加模型", exact: true })
    .first()
    .click();
  await dialog.getByLabel("模型 ID", { exact: true }).fill("key-vertex-model");
  await dialog.getByRole("button", { name: "保存模型", exact: true }).click();
  const keyModel = (await page.evaluate(() => window.fixture.calls)).at(-1);
  assert.equal(keyModel.d.serviceId, "service-2");
  assert.equal(keyModel.d.model, "key-vertex-model");
  assert.equal(keyModel.d.makeDefault, false);
  await page.evaluate(() => window.renderFixture("service-2"));
  await savedKey.getByLabel("接入名称").waitFor();
  assert.equal(
    await savedKey.getByLabel("认证方式").count(),
    0,
    "saved Key cannot switch to ADC",
  );
  assert.equal(await savedKey.getByLabel("资源项目 ID").count(), 0);
  assert.equal(
    await savedKey.locator("[data-protected-key-field]").count(),
    0,
    "saved secret is never loaded into renderer",
  );
  await savedKey.getByTestId("model-service-save").click();
  const kept = (await page.evaluate(() => window.fixture.calls)).at(-1);
  assert.deepEqual(kept.d, {
    serviceId: "service-2",
    serviceName: "Vertex Key fixture",
    auth: { kind: "keep" },
  });
  await savedKey.getByRole("button", { name: "编辑", exact: true }).click();
  await page.evaluate(() => {
    window.fixture.keyPresent = false;
  });
  await savedKey.getByRole("button", { name: "更换密钥", exact: true }).click();
  await savedKey
    .locator("[data-protected-key-field]")
    .evaluate((el) => el.scrollIntoView({ block: "center" }));
  assert.equal(
    await savedKey.getByTestId("model-service-save").isDisabled(),
    true,
    "cleared replacement cannot discard saved credential",
  );
  await page.evaluate(() => {
    window.fixture.keyPresent = true;
  });
  await page.waitForFunction(
    () =>
      !document.querySelector(
        '[data-service="service-2"] [data-testid="model-service-save"]',
      ).disabled,
  );
  for (const [locale, help] of [
    ["en", "Use a Google Cloud Console API key bound to a service account"],
    ["zh-Hant", "使用 Google Cloud Console 中綁定服務帳號的 API Key"],
    ["zh-Hans", "使用 Google Cloud Console 中绑定服务账号的 API Key"],
  ]) {
    await page.evaluate((l) => window.setLanguage(l), locale);
    await page.setViewportSize({ width: 680, height: 850 });
    await savedKey.getByText(help, { exact: false }).waitFor();
    assert.equal(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
      true,
    );
  }
  if (output)
    await page.screenshot({
      path: path.join(output, "vertex-key-replace-narrow.png"),
      fullPage: true,
    });
  await savedKey.getByTestId("model-service-save").click();
  const replaced = (await page.evaluate(() => window.fixture.calls)).at(-1);
  assert.deepEqual(replaced.d, {
    serviceId: "service-2",
    serviceName: "Vertex Key fixture",
    auth: { kind: "protected" },
  });
  await savedKey.getByRole("button", { name: "断开", exact: true }).click();
  await savedKey.waitFor({ state: "detached" });
  assert.deepEqual(
    await page.evaluate(() =>
      window.fixture.snapshot().services.map((s) => s.id),
    ),
    ["service-0", "service-1"],
    "Key disconnect preserves ADC and Developer",
  );
  await savedVertex.getByRole("button", { name: "断开", exact: true }).click();
  await savedVertex.waitFor({ state: "detached" });
  assert.deepEqual(
    await page.evaluate(() => [
      ...new Set(window.fixture.snapshot().profiles.map((p) => p.service)),
    ]),
    ["service-0"],
    "disconnect preserves Developer profiles",
  );
  await page.evaluate(() => window.renderFixture("service-0"));
  await page
    .locator('[data-service="service-0"]')
    .getByLabel("接入名称")
    .waitFor();
  assert.equal(
    await page
      .locator('[data-service="service-1"] [data-testid="model-service-form"]')
      .count(),
    0,
    "repair targets only its exact service",
  );
  const beforeCancel = await page.evaluate(() => window.fixture.calls.length);
  await page
    .locator('[data-service="service-0"]')
    .getByRole("button", { name: "取消", exact: true })
    .click();
  assert.equal(
    await page.evaluate(() => window.fixture.calls.length),
    beforeCancel,
  );
  await page.evaluate(() => window.renderFixture("removed-service"));
  await page
    .getByText("原模型或接入已被移除。请选择现有接入，历史记录未改动。")
    .waitFor();
  assert.equal(
    await page.locator('[data-testid="model-service-form"]').count(),
    0,
  );
  assert.deepEqual(errors, []);
  console.log(
    "PASS: headless Google service/save/native model/reference/manual/directory failure/ADC+Key create/keep/replace/clear/mode identity/exact service disconnect/locales/narrow; bridge fixture, no vendor requests",
  );
} finally {
  await browser.close();
}
