// Actual packaged Electron renderer/host and isolated protected input. Only the
// sidecar is replaced in a disposable COPY to avoid the user's default Keychain.
// This proves UI/private IPC wiring, not the production credential backend.
import assert from "node:assert/strict";
import {
  mkdtemp,
  mkdir,
  writeFile,
  readFile,
  chmod,
  rm,
} from "node:fs/promises";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { _electron } from "playwright-core";

const arg = (name) => {
  const i = process.argv.indexOf(name);
  assert(i >= 0);
  return path.resolve(process.argv[i + 1]);
};
const original = arg("--packaged"),
  artifacts = arg("--artifacts");
assert(process.env.CBA_QA_TMPDIR, "explicit disposable scratch required");
const root = await mkdtemp(
  path.join(process.env.CBA_QA_TMPDIR, "packaged-parity-"),
);
const fixtureApp = path.join(root, "CBA Parity Fixture.app"),
  home = path.join(root, "home"),
  tmp = path.join(root, "tmp"),
  appData = path.join(root, "app-data");
for (const p of [home, tmp, appData, artifacts])
  await mkdir(p, { recursive: true });
const copy = spawnSync("/bin/cp", ["-cR", original, fixtureApp], {
  encoding: "utf8",
});
assert.equal(copy.status, 0, copy.stderr);
const sidecar = path.join(fixtureApp, "Contents/Resources/bin/codebase-agent");
const fixtureState = path.join(home, "fixture-service-state.json");
const fake = `#!${process.execPath}
const fs=require('fs'),path=require('path');
const file=path.join(process.env.HOME,'fixture-service-state.json');
let state;try{state=JSON.parse(fs.readFileSync(file,'utf8'))}catch{state={version:'v1',status:'empty',profiles:[],services:[],providers:[{backend:'openai_sdk',label:'OpenAI API',baseUrl:'https://api.openai.com/v1',protocols:['responses']},{backend:'custom',label:'Custom',baseUrl:null,protocols:['responses','chat_completions']}],protectedStorage:true,canRestore:false,permission:'ask',defaultProfile:null}}
let raw='';process.stdin.on('data',b=>raw+=b);process.stdin.on('end',()=>{try{
 const q=JSON.parse(raw);raw='';let out;
 if(q.op==='projects')out={projects:[]};
 else if(q.op==='catalogRevision')out={catalog:'fixture',project:null};
 else if(q.op==='modelSettings'||q.op==='settings')out=state;
 else if(q.op==='saveModelService'){
  if(q.version!==state.version)throw Error('version_conflict');
  if(q.draft.auth.kind!=='protected'||!q.draft.auth.secret?.startsWith('FAKE-'))throw Error('fixture_rejects_real_credentials');
  q.draft.auth.secret=undefined;
  state={...state,version:'v2',services:[{id:'openai-fixture',backend:'openai_sdk',displayName:null,baseUrl:'https://api.openai.com/v1',authKind:'protected',credentialStatus:'protected_configured',connected:true,probeAvailable:true,visible:true,reasoningDialect:null,reasoningLevels:[]}]};
  out={...state,savedServiceId:'openai-fixture'};
 }else if(q.op==='modelServiceAction'){
  if(q.version!==state.version)throw Error('version_conflict');
  if(q.action==='refresh'){
   state.refreshCount=(state.refreshCount||0)+1;
   if(state.refreshCount===1)out={...state,services:state.services.map(s=>({...s,catalogError:'Fixture catalog is temporarily unavailable',catalogErrorCode:'catalog_failed'}))};
   else{state={...state,version:'v3',status:'configured',defaultProfile:'fixture-model',profiles:[{id:'fixture-model',service:'openai-fixture',model:'fixture-model',displayName:'Fixture Model',backend:'openai_sdk',visible:true,protocol:'responses',reasoning:{mode:'service_default'},reasoningLevels:[],contextWindowTokens:262144,maxOutputTokens:4096,credentialStatus:'protected_configured'}]};out={...state,services:state.services.map(s=>({...s,catalogError:null,catalogAt:'2026-11-30T12:00:00Z'}))}}
  }else if(q.action==='disconnect'){state={...state,version:'v4',services:state.services.map(s=>({...s,connected:false,authKind:'none',credentialStatus:'unknown'}))};out=state}else out=state;
 }else if(q.op==='setModelVisibility'){state={...state,version:'v5',profiles:state.profiles.map(p=>p.id===q.profileId?{...p,visible:q.visible}:p)};out=state}
 else throw Error('unsupported_fixture_operation');
 fs.writeFileSync(file,JSON.stringify(state));process.stdout.write(JSON.stringify(out));
 }catch(e){process.stdout.write(JSON.stringify({error:{code:e.message}}));process.exitCode=1}});
`;
await writeFile(sidecar, fake);
await chmod(sidecar, 0o755);
let app, page;
const failures = [],
  checks = [],
  captures = [];
const env = {
  HOME: home,
  PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
  TMPDIR: tmp,
  USER: "fixture-isolated",
  LANG: "en_US.UTF-8",
  SHELL: "/bin/zsh",
};
try {
  app = await _electron.launch({
    executablePath: path.join(fixtureApp, "Contents/MacOS/CBA Desktop"),
    args: ["--user-data-dir=" + appData],
    env,
    cwd: root,
    timeout: 25000,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(12000);
  page.on("pageerror", (e) => failures.push(e.message));
  await app.evaluate(({ dialog, nativeTheme, BrowserWindow }) => {
    nativeTheme.themeSource = "light";
    dialog.showMessageBox = async (_parent, opts) => ({
      response: opts.buttons.findIndex((_b, i) => i !== opts.cancelId),
      checkboxChecked: false,
    });
    BrowserWindow.getAllWindows()[0].setContentSize(1280, 900);
  });
  await page.waitForFunction(() => !!window.cba);
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await page.getByRole("tab", { name: "模型与接入", exact: true }).click();
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  const provider = () =>
    page.locator(
      '[data-testid="model-provider-row"][data-backend="openai_sdk"]',
    );
  const service = () =>
    page.locator(
      '[data-testid="model-service-row"][data-backend="openai_sdk"]',
    );
  async function shot(name) {
    await page.screenshot({ path: path.join(artifacts, name + "-main.png") });
    const privateFields = await app.evaluate(async ({ BrowserWindow }) => {
      const owner = BrowserWindow.getAllWindows().find((w) =>
        w.webContents.getURL().includes("index.html"),
      );
      const rows = [];
      for (const v of owner.contentView.children) {
        if (
          v.webContents &&
          v.webContents !== owner.webContents &&
          !v.webContents.isDestroyed() &&
          v.webContents.getURL().includes("credential.html")
        )
          rows.push({
            bounds: v.getBounds(),
            png: (await v.webContents.capturePage()).toPNG().toString("base64"),
          });
      }
      return rows;
    });
    for (let i = 0; i < privateFields.length; i++)
      await writeFile(
        path.join(artifacts, name + "-private-" + i + ".png"),
        Buffer.from(privateFields[i].png, "base64"),
      );
    captures.push({
      name,
      viewport: await page.evaluate(() => ({
        w: innerWidth,
        h: innerHeight,
        dpr: devicePixelRatio,
      })),
      fields: privateFields.map(({ bounds }) => ({ bounds })),
      method:
        "main WebContents screenshot plus separate same-state native input screenshot; not falsely represented as one compositor capture",
    });
  }
  await provider().getByRole("button", { name: "连接", exact: true }).click();
  await page.locator('.protected-key-field[data-state="ready"]').waitFor();
  assert.equal(
    await provider().locator("input,select").count(),
    0,
    "main renderer has no credential or extra data field",
  );
  const privateDetail = await app.evaluate(async ({ BrowserWindow }) => {
    const owner = BrowserWindow.getAllWindows().find((w) =>
      w.webContents.getURL().includes("index.html"),
    );
    const input = owner.contentView.children.find(
      (v) =>
        v.webContents && v.webContents.getURL().includes("credential.html"),
    ).webContents;
    await input.executeJavaScript(
      'document.querySelector("#api-key").value="FAKE-PACKAGED-ISOLATED-KEY";document.querySelector("#api-key").dispatchEvent(new Event("input"))',
    );
    return await input.executeJavaScript(
      '({type:document.querySelector("#api-key").type,bridge:typeof window.cba})',
    );
  });
  assert.deepEqual(privateDetail, { type: "password", bridge: "undefined" });
  await page.waitForTimeout(400);
  await shot("01-fixed-key-only");
  checks.push("fixed key-only native masked field, no main DOM secret");
  assert.equal(
    await page.evaluate(() =>
      document.documentElement.innerHTML.includes("FAKE-PACKAGED"),
    ),
    false,
  );
  await provider().getByTestId("model-service-save").click();
  await service().waitFor();
  assert.equal(
    JSON.parse(await readFile(fixtureState, "utf8")).profiles.length,
    0,
  );
  await shot("02-connected-zero-model");
  checks.push(
    "actual packaged host saved protected service through private pipe; no fake profile",
  );
  assert.equal(
    await service()
      .getByRole("button", { name: "刷新模型", exact: true })
      .count(),
    0,
  );
  await service()
    .getByRole("button", { name: "查看模型", exact: true })
    .click();
  const refresh = page.getByRole("button", { name: /^刷新模型：OpenAI/ });
  assert(await refresh.evaluate((node) => node === document.activeElement));
  assert.equal(
    JSON.parse(await readFile(fixtureState, "utf8")).refreshCount,
    undefined,
  );
  await refresh.click();
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  await service().getByRole("button", { name: "重试", exact: true }).waitFor();
  await shot("03-catalog-failure");
  checks.push("saved Key remains connected on catalog failure");
  await service().getByRole("button", { name: "重试", exact: true }).click();
  await page.waitForFunction(
    () => !document.body.innerText.includes("模型列表读取失败"),
  );
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "模型", exact: true })
    .click();
  await page
    .getByTestId("model-setup-row")
    .filter({ hasText: "Fixture Model" })
    .waitFor();
  await shot("04-model-added-by-catalog");
  checks.push("catalog retry adds returned model without re-entering Key");
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  assert.equal(
    await service()
      .getByRole("button", { name: "查看模型", exact: true })
      .count(),
    0,
  );
  assert.equal(
    await service()
      .getByRole("button", { name: "刷新模型", exact: true })
      .count(),
    0,
  );
  await page.getByTestId("model-management-add").click();
  const modal = page.getByRole("dialog", {
    name: "添加自定义服务",
    exact: true,
  });
  await modal.waitFor();
  await shot("05-custom-form");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(640, 800),
  );
  await page.waitForTimeout(250);
  await shot("06-custom-narrow");
  checks.push("custom original field order and narrow viewport captured");
  await modal.getByRole("button", { name: "取消", exact: true }).click();
  await page
    .getByRole("group", { name: "模型与服务分类" })
    .getByRole("button", { name: "服务", exact: true })
    .click();
  await service()
    .getByRole("button", { name: "更换密钥", exact: true })
    .click();
  await page.locator('.protected-key-field[data-state="ready"]').waitFor();
  await shot("07-fixed-narrow");
  assert.equal(failures.length, 0, JSON.stringify(failures));
  await writeFile(
    path.join(artifacts, "manifest.json"),
    JSON.stringify(
      {
        originalPackage: original,
        fixtureCopy: fixtureApp,
        scope:
          "actual packaged renderer/main/private-WebContents; deterministic sidecar fixture replaces credential storage and provider only in disposable copy",
        notVerified: [
          "production default macOS Keychain store/read",
          "real provider API/catalog",
          "Windows",
        ],
        checks,
        captures,
        rendererErrors: failures,
      },
      null,
      2,
    ),
  );
  console.log(
    JSON.stringify({ ok: true, checks, artifacts, realCredentials: false }),
  );
} catch (error) {
  console.error(error);
  throw error;
} finally {
  if (app) {
    await Promise.race([
      app.close().catch(() => {}),
      new Promise((resolve) => setTimeout(resolve, 3000)),
    ]);
    app.process().kill("SIGTERM");
  }
  await rm(root, { recursive: true, force: true });
}
