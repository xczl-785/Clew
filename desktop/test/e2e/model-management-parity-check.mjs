// Isolated renderer semantics/layout check. The native key field is replaced
// with an explicit test double; native credential isolation has separate tests.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const desktop = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../..",
);
assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Set CLEW_QA_TMPDIR to an isolated approved temporary directory",
);
const qaRoot = process.env.CLEW_QA_TMPDIR;
await mkdir(qaRoot, { recursive: true });
process.env.TMPDIR = qaRoot;
process.env.TMP = qaRoot;
process.env.TEMP = qaRoot;
const temporary = await mkdtemp(path.join(qaRoot, "cba-renderer-parity-"));
const outputAt = process.argv.indexOf("--artifacts");
const artifacts =
  outputAt < 0 ? temporary : path.resolve(process.argv[outputAt + 1]);
await mkdir(artifacts, { recursive: true });
const fixture = `
import React from 'react';
import {createRoot} from 'react-dom/client';
import {ModelManagement} from ${JSON.stringify(path.join(desktop, "src/renderer/ModelManagement.tsx"))};
const initial = { version:'v1', permission:'ask', status:'empty', canRestore:false, protectedStorage:true, defaultProfile:null,
 providers:[{backend:'openai',label:'OpenAI API SDK',baseUrl:'https://api.example.test/v1',protocols:['responses']},{backend:'deepseek',label:'DeepSeek SDK',baseUrl:'https://deep.example.test/v1',protocols:['chat_completions','responses']},{backend:'custom',label:'Custom',baseUrl:null,protocols:['responses','chat_completions']}], services:[], profiles:[] };
let state = structuredClone(initial), rev=1, conflict=false, failCatalog=true, refreshException, remoteRevoked=false;
const calls=[];
function result() { return structuredClone(state); }
function bump() { state.version='v'+(++rev); state.status='configured'; return result(); }
function check(version) { if(conflict){conflict=false; bump();throw Error('version_conflict');} if(version!==state.version)throw Error('version_conflict'); }
window.clew={
 modelSettings: async()=>{calls.push(['read']); return result();},
 openWebLink: async(url)=>{calls.push(['openWebLink',url]);},
 setProfile: async(project,id,version)=>{calls.push(['setProfile',id]);check(version);state.defaultProfile=id;const value=bump();delete value.services;return value;},
 saveModelService: async(project,version,draft)=>{ calls.push(['saveService',structuredClone(draft)]);check(version);
 let service=state.services.find(s=>s.id===draft.serviceId);
 if(!service){service={id:'service-'+draft.backend,backend:draft.backend,displayName:null,baseUrl:state.providers.find(p=>p.backend===draft.backend).baseUrl,authKind:'protected',probeAvailable:true,visible:true,reasoningDialect:null,reasoningLevels:[],connected:true,credentialStatus:'protected_configured'};state.services.push(service);}
 if(draft.baseUrl && draft.baseUrl!==service.baseUrl && draft.auth.kind==='keep')throw Error('credential_scope_changed');
 if(draft.baseUrl)service.baseUrl=draft.baseUrl;
 if(draft.auth.kind==='protected'){service.authKind='protected';service.connected=true;service.credentialStatus='protected_configured';}
 return {...bump(),savedServiceId:service.id}; },
 modelServiceAction: async(project,version,action)=>{calls.push(['serviceAction',structuredClone(action)]);check(version); const s=state.services.find(s=>s.id===action.serviceId);
 if(action.action==='refresh'){if(refreshException){const code=refreshException;refreshException=undefined;throw Error(code);}for(const other of state.services){if(other!==s)delete other.catalogAt;}if(failCatalog){failCatalog=false;s.catalogError='Synthetic catalog unavailable';}else{delete s.catalogError;delete s.catalogErrorCode;s.catalogAt='2026-11-30T10:00:00Z';if(!state.profiles.some(p=>p.service===s.id))state.profiles.push({id:'fetched-'+s.id,service:s.id,model:'fixture-model',displayName:'Fixture Model',visible:true,protocol:'responses',contextWindowTokens:32000,maxOutputTokens:4000,reasoningChoices:[{value:'service_default',mode:'service_default'},{value:'high',mode:'enabled',effort:'high'},{value:'max',mode:'enabled',effort:'max'}]});}}
 if(action.action==='disconnect'){
   s.connected=false;
   if(s.authKind==='account'){s.credentialStatus='siwc_signed_out';return {...result(),accountRemoteRevoked:remoteRevoked};}
   s.authKind='none';s.credentialStatus='unknown';
 }
 if(action.action==='visibility')s.visible=action.visible;
 if(action.action==='delete'){state.services=state.services.filter(x=>x.id!==s.id);state.profiles=state.profiles.filter(p=>p.service!==s.id);}
 return bump(); },
 modelProfileAction: async(project,version,action)=>{calls.push(['profileAction',structuredClone(action)]);check(version);state.profiles.find(p=>p.id===action.profileId).visible=action.visible;return bump();},
 saveModelSetup: async(project,version,draft)=>{calls.push(['saveModel',structuredClone(draft)]);check(version);
 if(draft.serviceId){let profile=state.profiles.find(p=>p.id===draft.profileId);if(!profile){profile={id:'manual-'+state.profiles.length,service:draft.serviceId,visible:true,contextWindowTokens:32000,maxOutputTokens:4000};state.profiles.push(profile);}Object.assign(profile,{model:draft.model,displayName:draft.displayName||draft.model,protocol:draft.protocol});return {...bump(),savedProfileId:profile.id};}
 const id='custom-'+state.services.length;state.services.push({id,backend:'custom',displayName:draft.serviceName,baseUrl:draft.baseUrl,authKind:draft.auth.kind==='protected'?'protected':'none',connected:true,credentialStatus:draft.auth.kind==='protected'?'protected_configured':'not_required',visible:true,probeAvailable:true,reasoningDialect:draft.reasoningDialect??null,reasoningLevels:draft.reasoningLevels??[]});state.profiles.push({id:'profile-'+id,service:id,model:draft.model,displayName:draft.model,visible:true,protocol:draft.protocol,contextWindowTokens:draft.contextWindowTokens??32000,maxOutputTokens:draft.maxOutputTokens??4000});return {...bump(),savedProfileId:'profile-'+id};},
 probeModel: async(project,id,version)=>{calls.push(['probeSaved',id]);check(version);return {status:'passed',profileId:id};},
 probeModelSetup: async(project,version,draft)=>{calls.push(['probe',structuredClone(draft)]);check(version);return {status:'passed'};}
};
const root=createRoot(document.getElementById('root'));
let epoch=0;
const render=()=>root.render(<ModelManagement key={epoch} embedded close={()=>{}} accepted={()=>{}}/>);
window.__fixture={calls,state:()=>result(),refreshException:code=>{refreshException=code},conflict:()=>{conflict=true},remount:()=>{epoch++;render()}, addLegacy:()=>{state.services.push({id:'legacy',backend:'custom',displayName:'Legacy Custom',baseUrl:'https://legacy.example.test/v1',authKind:'environment',credentialStatus:'unverified',connected:true,visible:true,probeAvailable:true,reasoningDialect:null,reasoningLevels:[]});bump();epoch++;render();}};
window.__fixture.setCatalogFailure=(code)=>{const s=state.services.find(s=>s.backend==='deepseek');s.catalogError='PRIVATE-UPSTREAM-KEY';s.catalogErrorCode=code;epoch++;render();};
window.__fixture.seedManualSdk=()=>{state.profiles.push({id:'historical-sdk',service:'service-deepseek',model:'legacy-fixture-model',displayName:'Previously configured SDK model',visible:true,protocol:'responses',credentialStatus:'protected_configured'});bump();epoch++;render();};
window.__fixture.connectTwoSdks=()=>{const deep=state.services.find(s=>s.backend==='deepseek');Object.assign(deep,{authKind:'protected',connected:true,credentialStatus:'protected_configured',catalogAt:null});state.services.push({...deep,id:'service-openai',backend:'openai',baseUrl:state.providers[0].baseUrl});bump();epoch++;render();};
window.__fixture.connectAccount=(revoked)=>{remoteRevoked=revoked;state.services=state.services.filter(s=>s.id!=='account');state.services.push({id:'account',backend:'chatgpt_siwc',displayName:'ChatGPT fixture',authKind:'account',credentialStatus:'siwc_ready',connected:true,visible:true});epoch++;render();};
render();`;
await build({
  stdin: { contents: fixture, loader: "tsx", resolveDir: desktop },
  bundle: true,
  outfile: path.join(temporary, "app.js"),
  format: "iife",
  platform: "browser",
  jsx: "automatic",
  plugins: [
    {
      name: "synthetic-protected-field",
      setup(build) {
        build.onResolve({ filter: /^\.\/ProtectedKeyField$/ }, () => ({
          path: "fixture-key",
          namespace: "fixture",
        }));
        build.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
          loader: "tsx",
          resolveDir: desktop,
          contents: `import React,{useEffect,useState} from 'react';export function ProtectedKeyField({onChange,disabled,version,draft}){const [value,setValue]=useState('');const scope=JSON.stringify([version,draft]);useEffect(()=>{setValue('');onChange?.(false)},[scope]);return <input aria-label="API Key" data-testid="synthetic-key-field" type="password" autoComplete="new-password" disabled={disabled} value={value} onChange={e=>{setValue(e.target.value);onChange?.(!!e.target.value)}}/>}`,
        }));
      },
    },
  ],
});
await writeFile(
  path.join(temporary, "index.html"),
  `<!doctype html><meta charset="utf-8"><title>Synthetic renderer parity fixture</title><link rel="stylesheet" href="/app.css"><style>*{box-sizing:border-box}body{margin:0;font:14px system-ui,sans-serif;background:#f7f6f3;color:#272925;--canvas:#f7f6f3;--canvas-raised:#fff;--border-subtle:#dedbd4;--border-control:#d6d2cb;--text-primary:#272925;--text-muted:#75756d;--accent-text:#487060;--surface-active:#e5eee7;--intent-danger:#9b4e42}#root{max-width:820px;margin:auto;padding:24px}button,input,select{font:inherit}</style><div id="root"></div><script src="/app.js"></script>`,
);
const server = createServer(async (request, response) => {
  const name = request.url === "/" ? "index.html" : request.url?.slice(1);
  if (!["index.html", "app.js", "app.css"].includes(name)) {
    response.writeHead(404).end();
    return;
  }
  response.setHeader(
    "Content-Type",
    name.endsWith("css")
      ? "text/css"
      : name.endsWith("js")
        ? "text/javascript"
        : "text/html",
  );
  response.end(await readFile(path.join(temporary, name)));
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
let browser;
const checks = [];
try {
  browser = await chromium.launch({
    executablePath:
      process.env.CLEW_QA_BROWSER ??
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    headless: true,
  });
  const page = await browser.newPage({ viewport: { width: 960, height: 800 } });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/*", (route) =>
    route
      .request()
      .url()
      .startsWith(`http://127.0.0.1:${server.address().port}/`)
      ? route.continue()
      : route.abort(),
  );
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const switcher = page.getByRole("group", { name: "模型与服务分类" });
  const services = () =>
    switcher.getByRole("button", { name: "服务", exact: true }).click();
  const models = () =>
    switcher.getByRole("button", { name: "模型", exact: true }).click();
  const read = () => page.evaluate(() => window.__fixture.state());
  const calls = () => page.evaluate(() => window.__fixture.calls);
  const settled = () =>
    page.waitForFunction(
      () =>
        document
          .querySelector('[data-testid="model-management"]')
          ?.getAttribute("aria-busy") !== "true",
    );
  await settled();
  await services();
  const deep = page.locator('[data-backend="deepseek"]');
  await deep.getByRole("button", { name: "连接", exact: true }).click();
  const form = deep.getByTestId("model-service-form");
  assert.equal(await form.locator("input").count(), 1);
  assert.equal(await form.locator("input").getAttribute("type"), "password");
  assert.equal(await form.locator("select").count(), 0);
  assert(!(await form.innerText()).includes("模型 ID"));
  assert(!(await form.innerText()).includes("端点"));
  await form.getByLabel("API Key").fill("SYNTHETIC-NOT-A-SECRET");
  await form.getByRole("button", { name: "连接服务" }).click();
  await settled();
  assert.equal((await read()).services.length, 1);
  assert.equal((await read()).profiles.length, 0);
  assert.equal(
    (await calls()).filter((c) => c[0] === "serviceAction").length,
    0,
  );
  assert.equal((await calls()).filter((c) => c[0] === "saveModel").length, 0);
  const deepRefresh = page.getByRole("button", {
    name: "刷新模型：DeepSeek",
    exact: true,
  });
  assert.equal(
    await deep.getByRole("button", { name: "刷新模型", exact: true }).count(),
    0,
  );
  checks.push(
    "fixed service is password-only; save creates a real zero-model service and no network request",
  );
  await page.screenshot({
    path: path.join(artifacts, "services-zero-model.png"),
  });
  await deep.getByRole("button", { name: "查看模型", exact: true }).click();
  assert(await deepRefresh.isVisible());
  assert(await deepRefresh.evaluate((node) => node === document.activeElement));
  assert.equal(
    (await calls()).filter((c) => c[0] === "serviceAction").length,
    0,
    "navigation alone does not request the catalog",
  );
  await deepRefresh.click();
  await settled();
  await services();
  assert(
    await deep
      .getByText(
        "上次模型列表读取失败：已保存的服务和模型未改动，可直接重试。",
        { exact: true },
      )
      .isVisible(),
  );
  assert.equal((await read()).profiles.length, 0);
  assert.equal(
    await page
      .getByText("Synthetic catalog unavailable", { exact: false })
      .count(),
    0,
  );
  const pageNotice = page.locator(
    '[data-testid="model-management"] > [data-testid="model-setup-notice"]',
  );
  assert.equal(await pageNotice.count(), 0);
  await models();
  assert(
    await page
      .locator(".model-catalog-message")
      .filter({ hasText: "上次模型列表读取失败：" })
      .isVisible(),
  );
  assert.equal(await pageNotice.count(), 0);
  await services();
  await page.evaluate(() =>
    window.__fixture.refreshException("confirmation_cancelled"),
  );
  await deep.getByRole("button", { name: "重试", exact: true }).click();
  await settled();
  assert.equal(await pageNotice.textContent(), "已取消，未提交更改。");
  await page.evaluate(() => window.__fixture.conflict());
  await deep.getByRole("button", { name: "重试", exact: true }).click();
  await settled();
  assert.match(await pageNotice.textContent(), /配置已在其他客户端更新/);
  await deep.getByRole("button", { name: "重试", exact: true }).click();
  await settled();
  assert.equal((await read()).profiles.length, 1);
  assert.equal((await calls()).filter((c) => c[0] === "saveService").length, 1);
  assert.equal(await pageNotice.textContent(), "模型列表已刷新。");
  await models();
  await page.evaluate(() =>
    window.__fixture.refreshException("catalog_timeout"),
  );
  await deepRefresh.click();
  await settled();
  assert(
    await page
      .locator(".model-catalog-message")
      .filter({ hasText: "模型列表读取超时" })
      .isVisible(),
  );
  assert.equal(await pageNotice.count(), 0);
  assert.equal(
    (await read()).profiles.length,
    1,
    "failed refresh keeps existing models",
  );
  await deepRefresh.click();
  await settled();
  assert.equal(await page.locator(".model-catalog-message").count(), 0);
  checks.push(
    "catalog failures stay inline, retry never re-asks for the key, and cancellation/conflict remain global",
  );
  for (const [code, expected] of [
    ["http_401", /HTTP 401/],
    ["http_403", /HTTP 403.*权限/],
    ["http_404", /HTTP 404.*模型目录/],
    ["timeout", /超时/],
  ]) {
    await page.evaluate((code) => {
      const state = window.__fixture.state();
      window.__fixture.setCatalogFailure(code);
    }, "model_access_" + code);
    await models();
    await page
      .locator(".model-catalog-message")
      .filter({ hasText: expected })
      .waitFor();
    assert.equal(
      await page.getByText("PRIVATE-UPSTREAM-KEY", { exact: false }).count(),
      0,
    );
    if (code === "http_403")
      await page.screenshot({ path: path.join(artifacts, "catalog-403.png") });
    await deepRefresh.click();
    await settled();
    assert.equal(await page.locator(".model-catalog-message").count(), 0);
  }
  checks.push(
    "bounded 401/403/404/timeout are visible and actionable; raw error bodies stay hidden; success clears the last failure",
  );
  const visibility = page.getByRole("switch", {
    name: "在模型选择中显示 Fixture Model",
  });
  assert.equal(await page.locator(".model-visibility-effort").count(), 0);
  assert.equal(
    await page.getByText("思考选项", { exact: false }).count(),
    0,
  );
  await visibility.click();
  await settled();
  assert.equal(await visibility.getAttribute("aria-checked"), "false");
  await visibility.click();
  await settled();
  assert.equal(await visibility.getAttribute("aria-checked"), "true");
  await page.getByLabel("搜索模型", { exact: true }).fill("DeepSeek Fixture");
  assert(await visibility.isVisible());
  await page.getByLabel("搜索模型", { exact: true }).fill("unmatched");
  assert(await page.getByText("没有匹配的模型。").isVisible());
  await page.getByLabel("搜索模型", { exact: true }).fill("");
  checks.push(
    "model visibility toggles both ways and grouped search is source-aligned",
  );
  await page.screenshot({ path: path.join(artifacts, "models-catalog.png") });
  await page.evaluate(() => window.__fixture.seedManualSdk());
  await settled();
  const sdk = page.getByRole("region", { name: "DeepSeek", exact: true });
  const legacySdk = sdk
    .getByTestId("model-setup-row")
    .filter({ hasText: "Previously configured SDK model" });
  assert(await legacySdk.isVisible());
  assert(await deepRefresh.isVisible());
  assert.equal(await sdk.getByText("手动管理模型", { exact: true }).count(), 0);
  assert.equal(
    await sdk.getByRole("button", { name: /^(添加|编辑|测试)模型/ }).count(),
    0,
  );
  await deepRefresh.click();
  await settled();
  assert(await legacySdk.isVisible());
  assert.equal((await read()).profiles.length, 2);
  assert.equal(
    await page.getByRole("combobox", { name: "默认模型", exact: true }).count(),
    0,
  );
  checks.push(
    "built-in catalog, displayed legacy SDK models and visibility remain; manual controls are absent",
  );
  await services();
  await page.getByTestId("model-management-add").click();
  const dialog = page.getByRole("dialog", { name: "添加自定义服务" });
  const labels = await dialog
    .locator(".model-field")
    .evaluateAll((nodes) => nodes.map((n) => n.firstChild.textContent));
  assert.deepEqual(labels.slice(0, 5), [
    "名称",
    "API 端点",
    "协议",
    "模型 ID",
    "API Key",
  ]);
  assert(!(await dialog.innerText()).includes("第一个模型"));
  assert.equal(await dialog.locator('option[value="environment"]').count(), 0);
  await dialog.getByTestId("model-setup-service-name").fill("Synthetic Custom");
  await dialog
    .getByTestId("model-setup-endpoint")
    .fill("https://custom.example.test/v1");
  await dialog.getByTestId("model-setup-model-id").fill("custom-model");
  await dialog
    .getByTestId("model-setup-protocol")
    .selectOption("chat_completions");
  await dialog.getByLabel(/^方言/).selectOption("deepseek");
  await dialog.getByRole("checkbox", { name: "high", exact: true }).check();
  await dialog
    .getByLabel("API Key", { exact: true })
    .fill("SYNTHETIC-CUSTOM-KEY");
  await dialog
    .getByTestId("model-setup-endpoint")
    .fill("https://new-custom.example.test/v1");
  assert(
    await dialog
      .getByRole("button", { name: "添加服务", exact: true })
      .isDisabled(),
  );
  assert(await dialog.getByText(/原草稿密钥已清除/).isVisible());
  await dialog
    .getByRole("button", { name: "不使用 API Key", exact: true })
    .click();
  checks.push(
    "changing a keyed custom destination blocks silent auth:none until explicit re-key or no-key choice",
  );
  await dialog.getByRole("button", { name: "检查草稿连接" }).click();
  await settled();
  assert(await dialog.getByText("草稿连接检查通过，尚未保存。").isVisible());
  assert.equal((await read()).services.length, 1);
  await page.screenshot({ path: path.join(artifacts, "custom-modal.png") });
  await page.evaluate(() => window.__fixture.conflict());
  await dialog.getByRole("button", { name: "添加服务", exact: true }).click();
  await settled();
  assert.equal(
    await dialog.getByTestId("model-setup-model-id").inputValue(),
    "custom-model",
  );
  await dialog.getByRole("button", { name: "读取最新配置并保留草稿" }).click();
  await settled();
  await dialog.getByRole("button", { name: "添加服务", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  const saved = (await calls()).filter((c) => c[0] === "saveModel").at(-1)[1];
  assert.equal(saved.auth.kind, "none");
  assert.equal(saved.protocol, "chat_completions");
  assert.deepEqual(saved.reasoningLevels, ["high"]);
  assert.equal(saved.serviceName, "Synthetic Custom");
  checks.push(
    "custom dialog has source field order/dialect/reasoning; explicit draft probe is unsaved; CAS conflict keeps ordinary fields",
  );
  await models();
  const customModels = page.getByRole("region", {
    name: "Synthetic Custom",
    exact: true,
  });
  assert.equal(
    await customModels.getByRole("button", { name: /^刷新模型/ }).count(),
    0,
  );
  const addProfile = customModels.getByRole("button", {
    name: "添加模型",
    exact: true,
  });
  await addProfile.click();
  const manual = page.getByRole("dialog", { name: "添加模型", exact: true });
  await manual
    .getByLabel("模型 ID", { exact: true })
    .fill("manual-fixture-model");
  await manual.getByRole("button", { name: "保存模型", exact: true }).click();
  await manual.waitFor({ state: "hidden" });
  assert(await addProfile.evaluate((node) => node === document.activeElement));
  const manualSaved = (await calls())
    .filter((c) => c[0] === "saveModel")
    .at(-1)[1];
  assert.equal(manualSaved.serviceId, "custom-1");
  assert.equal(manualSaved.auth.kind, "keep");
  const manualRow = customModels
    .getByTestId("model-setup-row")
    .filter({ hasText: "manual-fixture-model" });
  await manualRow
    .getByRole("button", { name: "编辑模型：manual-fixture-model" })
    .click();
  const edit = page.getByRole("dialog", { name: "编辑模型", exact: true });
  await edit
    .getByLabel("显示名称（可选）", { exact: true })
    .fill("Manually Edited");
  await edit.getByRole("button", { name: "保存模型", exact: true }).click();
  await edit.waitFor({ state: "hidden" });
  const editedRow = customModels
    .getByTestId("model-setup-row")
    .filter({ hasText: "Manually Edited" });
  const probeEdited = editedRow.getByRole("button", {
    name: "测试模型：Manually Edited",
  });
  await probeEdited.click();
  await settled();
  assert.deepEqual(
    (await calls()).filter((c) => c[0] === "probeSaved"),
    [["probeSaved", "manual-3"]],
  );
  await deepRefresh.click();
  await settled();
  assert(await probeEdited.isVisible());
  await page.setViewportSize({ width: 430, height: 720 });
  const probeBox = await probeEdited.boundingBox();
  assert(probeBox.x >= 0 && probeBox.x + probeBox.width <= 430);
  await page.setViewportSize({ width: 960, height: 800 });
  checks.push(
    "Custom add/edit/test targets its individual model and remains available in a narrow window",
  );
  await services();
  const custom = page
    .locator('[data-backend="custom"]')
    .filter({ hasText: "Synthetic Custom" });
  await custom.getByRole("button", { name: "编辑", exact: true }).click();
  assert.equal(await custom.locator("select option").count(), 2);
  await custom.getByRole("button", { name: "隐藏此服务", exact: true }).click();
  await settled();
  assert(await custom.getByText("已隐藏", { exact: true }).isVisible());
  await custom.getByRole("button", { name: "编辑", exact: true }).click();
  await custom.getByRole("button", { name: "显示此服务", exact: true }).click();
  await settled();
  await custom.getByRole("button", { name: "编辑", exact: true }).click();
  await custom.locator("summary").click();
  await custom.getByRole("button", { name: "确认移除服务" }).click();
  await settled();
  assert.equal((await read()).services.length, 1);
  await deep.getByRole("button", { name: "断开", exact: true }).click();
  assert(
    await deep
      .getByText("有 2 项模型配置将暂时不可用。重新连接后可继续使用。")
      .isVisible(),
  );
  await deep.getByRole("button", { name: "确认断开", exact: true }).click();
  await settled();
  assert.equal((await read()).services[0].connected, false);
  assert.equal((await read()).profiles.length, 2);
  checks.push(
    "custom hide/show/remove are real mutations; disconnect retains profiles",
  );
  await page.evaluate(() => window.__fixture.addLegacy());
  await settled();
  await services();
  const legacy = page.locator('[data-service="legacy"]');
  await legacy.getByRole("button", { name: "编辑", exact: true }).click();
  assert.equal(
    await legacy.locator('select option[value="environment"]').count(),
    0,
  );
  await legacy.getByRole("button", { name: "保存连接设置" }).click();
  await settled();
  assert.equal(
    (await calls()).filter((c) => c[0] === "saveService").at(-1)[1].auth.kind,
    "keep",
  );
  await legacy.getByRole("button", { name: "编辑", exact: true }).click();
  await legacy
    .getByTestId("model-setup-endpoint")
    .fill("https://replacement.example.test/v1");
  await legacy.getByRole("button", { name: "保存连接设置" }).click();
  await settled();
  assert(await legacy.getByText(/API 端点已改变/).isVisible());
  await legacy.getByLabel(/^凭据/).selectOption("key");
  await legacy
    .getByLabel("API Key", { exact: true })
    .fill("SYNTHETIC-REPLACEMENT");
  await legacy.getByRole("button", { name: "保存连接设置" }).click();
  await settled();
  assert.equal(
    (await read()).services.find((s) => s.id === "legacy").authKind,
    "protected",
  );
  checks.push(
    "legacy environment bindings can be retained or explicitly replaced with a key, never newly bound/rebound",
  );
  await page.setViewportSize({ width: 430, height: 720 });
  await page.getByTestId("model-management-add").click();
  assert(await dialog.isVisible());
  const box = await dialog.boundingBox();
  assert(box.x >= 0 && box.x + box.width <= 430);
  assert(box.y >= 0 && box.y + box.height <= 720);
  const footer = dialog.locator("footer");
  assert(await footer.isVisible());
  await page.screenshot({
    path: path.join(artifacts, "custom-modal-narrow.png"),
  });
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  assert(
    await page
      .getByTestId("model-management-add")
      .evaluate((node) => node === document.activeElement),
  );
  checks.push(
    "narrow dialog remains within viewport, footer visible, close restores focus",
  );
  await page.evaluate(() => window.__fixture.connectTwoSdks());
  await settled();
  await services();
  const refreshService = (title) =>
    page.getByRole("button", { name: `刷新模型：${title}`, exact: true });
  const deepService = page.locator('[data-backend="deepseek"]');
  const openaiService = page.locator('[data-backend="openai"]');
  const deepJump = deepService.getByRole("button", {
    name: "查看模型",
    exact: true,
  });
  const openaiJump = openaiService.getByRole("button", {
    name: "查看模型",
    exact: true,
  });
  assert.equal(
    await deepJump.count(),
    0,
    "known model needs no repeated action",
  );
  assert(await openaiJump.isVisible());
  await openaiJump.click();
  assert(
    await refreshService("OpenAI API").evaluate(
      (node) => node === document.activeElement,
    ),
  );
  for (const title of ["DeepSeek", "OpenAI API"]) {
    await refreshService(title).click();
    await settled();
  }
  assert(await refreshService("DeepSeek").isVisible());
  assert(await refreshService("OpenAI API").isVisible());
  await services();
  assert.equal(await deepJump.count(), 0);
  assert.equal(await openaiJump.count(), 0);
  assert.equal(
    await page.getByRole("button", { name: "刷新模型", exact: true }).count(),
    0,
  );
  checks.push(
    "one explicit catalog location, first-time jump focuses the right group, both groups remain refreshable",
  );
  for (const revoked of [false, true]) {
    await page.evaluate(
      (value) => window.__fixture.connectAccount(value),
      revoked,
    );
    await settled();
    await services();
    const account = page.locator('[data-service="account"]');
    await account.getByRole("button", { name: "断开", exact: true }).click();
    assert.equal(
      (await read()).services.find((s) => s.id === "account").connected,
      true,
    );
    await account
      .getByRole("button", { name: "确认断开", exact: true })
      .click();
    await settled();
    assert.equal(
      await account.getByRole("button", { name: "断开", exact: true }).count(),
      0,
    );
    const usage = page.getByRole("button", { name: "管理用量", exact: true });
    assert.equal(await usage.count(), revoked ? 0 : 1);
    await page
      .getByText(revoked ? "账号已断开。" : /远端撤销尚未确认/)
      .waitFor();
    if (!revoked) {
      await usage.click();
      assert.deepEqual((await calls()).at(-1), [
        "openWebLink",
        "https://chatgpt.com/settings/usage",
      ]);
    }
  }
  checks.push(
    "account disconnect distinguishes confirmed and unconfirmed remote revocation",
  );
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(artifacts, "renderer-parity-results.json"),
    JSON.stringify(
      {
        checks,
        limitations: [
          "Renderer-only synthetic protected field. Native key isolation and real IPC persistence require companion tests.",
        ],
        errors,
      },
      null,
      2,
    ),
  );
  console.log(
    JSON.stringify({ passed: checks.length, checks, artifacts }, null, 2),
  );
} catch (error) {
  const failed = browser?.contexts()[0]?.pages()[0];
  if (failed) {
    console.error(await failed.locator("body").ariaSnapshot());
    await failed.screenshot({ path: path.join(artifacts, "failure.png") });
  }
  throw error;
} finally {
  await browser?.close();
  await new Promise((resolve) => server.close(resolve));
  if (outputAt >= 0) await rm(temporary, { recursive: true, force: true });
}
