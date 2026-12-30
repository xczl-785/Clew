// Isolated actual-component browser check. No legacy business CSS, user profile,
// model calls, real history or sidecar. Set CLEW_QA_TMPDIR and browser explicitly.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../../", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR || ""));
assert(process.env.CLEW_QA_BROWSER_EXECUTABLE);
const work = path.join(
  process.env.CLEW_QA_TMPDIR,
  "external-surfaces-ui-build",
);
await mkdir(work, { recursive: true });
const fixture = `
import React,{useState} from 'react';
import {createRoot} from 'react-dom/client';
import {InstallExternal} from './src/renderer/ExternalPluginSettings';
import {ExternalDetails} from './src/renderer/ExternalPluginDetails';
import {PluginActionMenu} from './src/renderer/PluginActionMenu';
import {PluginMarketplace} from './src/renderer/PluginMarketplace';
import {Skills} from './src/renderer/SkillsPanel';
import {GoogleWorkspaceSetup} from './src/renderer/GoogleWorkspaceSetup';
import {Button} from './src/renderer/ui';
import './src/renderer/styles/index.css';
const candidate={id:'fixture',name:'Fixture plugin',description:'Synthetic package',source:{kind:'local',path:'/fixture/docs/example'},digest:'a'.repeat(64),version:'1.0',services:[{id:'docs',transport:'streamable-http',endpoint:'https://example.invalid/mcp',auth:'not_applicable',enabledTools:[]},{id:'blocked',transport:'stdio',blockedReason:'unsupported',auth:'not_applicable',enabledTools:[]}],skills:[]};
const registry={kind:'registry',ticket:'index',entries:[{id:'a',name:'Alpha'},{id:'b',name:'Beta'},{id:'c',name:'Gamma'}]};
const marketplace={version:'1',catalogs:[{id:'catalog',name:'Test Market',entries:[{id:'one',name:'One fixture'},{id:'two',name:'Two fixture'}]}]};
const guided={callback:"http://127.0.0.1:42863/api/handoff/google/callback",hasClient:false,gmail:false,drive:false,writeState:{gmail:"needsAuthorization",drive:"needsAuthorization"}};
function App(){
 const [mode,setMode]=useState('menu'),[preview,setPreview]=useState(undefined),[enabled,setEnabled]=useState(true);
 const event=(...args)=>window.events.push(args);
 const back=()=>setMode('menu');
 return <main className="min-h-screen bg-canvas p-3 font-sans text-primary" style={{boxSizing:'border-box'}}>
 <div className="flex flex-wrap gap-1"><Button onClick={()=>{setPreview(undefined);setMode('install')}}>安装</Button><Button onClick={()=>{setPreview(registry);setMode('install')}}>索引</Button><Button onClick={()=>setMode('market')}>市场</Button><Button onClick={()=>setMode('details')}>详情</Button><Button onClick={()=>setMode('skills')}>技能</Button><Button onClick={()=>setMode('guide')}>向导</Button><Button onClick={back}>菜单</Button></div>
 {mode==='menu'&&<div style={{position:'fixed',bottom:12,right:12}}><PluginActionMenu label="插件菜单" disabled={false} actions={[{label:'打开',icon:'folder-open',run:origin=>event('open',origin?.tagName)},{label:'不可用',disabled:true,run:()=>event('unexpected')},{label:'删除',danger:true,icon:'trash',run:()=>event('delete')}]} testId="action"/></div>}
 {mode==='install'&&<InstallExternal preview={preview} pending={false} back={back} inspect={(kind,url)=>{event('inspect',kind,url);setPreview({kind:'package',ticket:'preview',package:candidate})}} choose={id=>{event('choose',id);setPreview({kind:'package',ticket:'preview',package:candidate})}} apply={()=>event('apply')}/>}
 {mode==='market'&&<PluginMarketplace snapshot={marketplace} pending={false} back={back} retry={()=>{}} add={(kind,url)=>event('add',kind,url)} refresh={id=>event('refresh',id)} remove={id=>event('remove',id)} install={(id,entry)=>event('install',id,entry)}/>}
 {mode==='details'&&<ExternalDetails item={{...candidate,recoveryDigest:'b'.repeat(64)}} pending={false} version="1" pluginStatus="ready" installed enabled={enabled} action={async value=>{event('action',value);if(value==='disable'||value==='enable')setEnabled(value==='enable');return true}} back={back} restore={()=>event('restore')} checkUpdate={()=>event('update')} problem={e=>event('error',String(e))} update={()=>{}} onWorking={()=>{}}/>}
 {mode==='skills'&&<Skills pid="project" surface="settings"/>}
 {mode==='guide'&&<GoogleWorkspaceSetup plugin={{installed:true,enabled:true,options:[{id:'drive',value:true}]}} setup={guided} pending={false} authorizing={false} authorize={()=>event('guide-auth')}/>}
 </main>;
}
createRoot(document.getElementById('root')).render(<App/>);
`;
await build({
  absWorkingDir: desktop,
  stdin: { contents: fixture, resolveDir: desktop, loader: "tsx" },
  bundle: true,
  format: "iife",
  platform: "browser",
  jsx: "automatic",
  outfile: path.join(work, "app.js"),
  plugins: [
    {
      name: "no-legacy-css",
      setup(b) {
        b.onLoad({ filter: /\.css$/ }, (args) =>
          args.path.includes("/src/renderer/") &&
          !args.path.includes("/src/renderer/styles/")
            ? { contents: "", loader: "css" }
            : undefined,
        );
      },
    },
    rendererStyles(),
  ],
});
const server = createServer(async (req, res) => {
  try {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(
        '<!doctype html><html data-theme="light"><head><meta charset="utf-8"><link rel="stylesheet" href="/app.css"></head><body style="margin:0"><div id="root"></div><script src="/app.js"></script></body></html>',
      );
    } else {
      res.setHeader(
        "Content-Type",
        req.url.endsWith(".css") ? "text/css" : "text/javascript",
      );
      res.end(await readFile(path.join(work, req.url.slice(1))));
    }
  } catch {
    res.statusCode = 404;
    res.end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE,
});
const checks = [];
try {
  const page = await browser.newPage({
    viewport: { width: 1000, height: 800 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript(() => {
    window.events = [];
    let skill = true;
    window.clew = {
      pluginsExternalProbe: async (...args) => {
        window.events.push(["probe", ...args]);
        return {
          status: "available",
          tools: [
            {
              name: "allowed",
              description: "read fixture",
              schemaSupported: true,
            },
            {
              name: "blocked_shape",
              description: "invalid fixture",
              schemaSupported: false,
              schemaDiagnostic: { code: "unsupported", path: "/" },
            },
          ],
        };
      },
      pluginsExternalSetTools: async (...args) => {
        window.events.push(["save_tools", ...args]);
        return {};
      },
      skills: async () => ({
        version: "1",
        complete: true,
        diagnosticCount: 0,
        items: [
          {
            id: "local",
            name: "local-skill",
            description: "A local fixture",
            enabled: skill,
            source: "user",
            implicit: false,
          },
        ],
      }),
      setSkillEnabled: async (_p, _id, enabled, version) => {
        window.events.push(["skill", enabled, version]);
        skill = enabled;
        return { sessionUpdate: "saved" };
      },
      openWebLink: async () => {
        throw Error("offline fixture");
      },
    };
  });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  const checks = [];
  const pass = (s) => {
    checks.push(s);
    console.log("PASS " + s);
  };
  const by = (id) => page.getByTestId(id);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const events = () => page.evaluate(() => window.events);
  const evidence = path.join(
    process.env.CLEW_QA_TMPDIR,
    "external-surfaces-evidence",
  );
  await mkdir(evidence, { recursive: true });
  const trigger = by("action");
  const menu = page.getByRole("menu", { name: "插件菜单" });
  await trigger.press("ArrowUp");
  await menu.waitFor();
  await page.waitForFunction(() =>
    document.activeElement?.textContent.includes("删除"),
  );
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(() =>
    document.activeElement?.textContent.includes("打开"),
  );
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(() =>
    document.activeElement?.textContent.includes("删除"),
  );
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.dataset.testid === "action",
  );
  await trigger.press("ArrowDown");
  await menu.waitFor();
  await page.waitForFunction(() =>
    document.activeElement?.textContent.includes("打开"),
  );
  await page.keyboard.press("Enter");
  await menu.waitFor({ state: "hidden" });
  assert.deepEqual((await events()).at(-1), ["open", "BUTTON"]);
  await trigger.click();
  await menu.waitFor();
  await page.keyboard.press("Tab");
  await menu.waitFor({ state: "hidden" });
  assert.equal(
    (await events()).some((event) => event[0] === "unexpected"),
    false,
  );
  await trigger.click();
  await menu.waitFor();
  // A different work surface can open while the menu is showing. Do not steal its focus.
  await button("市场").click();
  await menu.waitFor({ state: "hidden" });
  await page.getByTestId("plugin-marketplace").waitFor();
  assert.equal(
    await button("市场").evaluate((el) => el === document.activeElement),
    true,
  );
  await button("菜单").click();
  pass(
    "menu opens first/last, loops skipping disabled, Escape/source focus, Enter callback, Tab closes and outside route keeps focus",
  );
  await button("安装").click();
  await button("本地目录").click();
  await button("选择目录并预览").click();
  await by("external-install-preview").waitFor();
  assert.equal(
    (await events()).some((e) => e[0] === "apply"),
    false,
  );
  const lock = by("external-source-lock");
  await lock.getByRole("button").press("Enter");
  assert.equal(
    await lock.locator(".clew-plugin-full-origin").textContent(),
    "a".repeat(64),
  );
  await lock.getByRole("button").press("Space");
  await lock.locator(".clew-plugin-full-origin").waitFor({ state: "hidden" });
  const origin = by("external-local-source");
  await origin.getByRole("button").click();
  assert.equal(
    await origin.locator(".clew-plugin-full-origin").textContent(),
    "/fixture/docs/example",
  );
  await button("确认并安装").click();
  assert.deepEqual((await events()).at(-1), ["apply"]);
  pass(
    "local preview never installs; digest and full provenance disclosure, explicit apply",
  );
  await button("索引").click();
  const choices = by("external-registry-entries");
  const first = choices.getByRole("radio", { name: "Alpha" });
  const second = choices.getByRole("radio", { name: "Beta" });
  assert.equal(await first.getAttribute("aria-checked"), "false");
  assert.equal(await second.getAttribute("aria-checked"), "false");
  assert.equal(await button("预览所选插件").isEnabled(), false);
  await first.focus();
  await page.keyboard.press("ArrowDown");
  assert.equal(await second.getAttribute("aria-checked"), "true");
  await button("预览所选插件").click();
  assert.deepEqual((await events()).at(-1), ["choose", "b"]);
  pass(
    "registry has no auto-choice, keyboard radio selects exact entry before preview",
  );
  await button("市场").click();
  const source = page.getByRole("combobox", { name: "市场来源" });
  await source.click();
  await page.getByRole("option", { name: "本地目录", exact: true }).click();
  assert.equal(
    await page.getByRole("textbox", { name: "市场地址" }).count(),
    0,
  );
  await button("选择市场目录").click();
  assert.deepEqual((await events()).at(-1), ["add", "local", undefined]);
  await page.getByRole("searchbox", { name: "搜索市场插件" }).fill("Two");
  assert.equal(await page.getByText("One fixture", { exact: true }).count(), 0);
  await button("预览安装 Two fixture").click();
  assert.deepEqual((await events()).at(-1), ["install", "catalog", "two"]);
  pass(
    "market source selection/local address removed, filter and specific install",
  );
  await button("详情").click();
  assert.equal(await by("external-tools-blocked").count(), 0);
  await button("检查可用工具").click();
  const allowed = page.getByRole("checkbox", { name: /allowed/ });
  const blocked = page.getByRole("checkbox", { name: /blocked_shape/ });
  await allowed.waitFor();
  assert.equal(await blocked.isEnabled(), false);
  assert.equal(await allowed.isChecked(), false);
  await allowed.check();
  await button("保存所选工具").click();
  assert.deepEqual((await events()).find((e) => e[0] === "save_tools").at(-1), [
    "allowed",
  ]);
  await button("停用插件").click();
  assert.deepEqual((await events()).at(-1), ["action", "disable"]);
  assert.equal(await button("检查可用工具").isEnabled(), false);
  pass(
    "external tool allowlist writes only enabled supported item; blocked service and schema, disabled plugin gate",
  );
  await button("恢复前版").click();
  const recovery = page.getByRole("region", { name: "恢复前版" });
  await recovery.getByText(/bbbbbbbbbbbb/).waitFor();
  await recovery.getByRole("button", { name: "取消", exact: true }).click();
  assert.equal(
    (await events()).some((e) => e[1] === "restore"),
    false,
  );
  await button("恢复前版").click();
  await button("确认恢复前版").click();
  assert.deepEqual((await events()).at(-1), ["action", "restore"]);
  pass("restoring the retained revision requires confirmation");
  await button("卸载插件").click();
  const confirm = page.getByRole("region", { name: "卸载插件" });
  await confirm.waitFor();
  await confirm.getByRole("button", { name: "取消", exact: true }).click();
  assert.equal(
    (await events()).some((e) => e[0] === "action" && e[1] === "uninstall"),
    false,
  );
  pass("uninstall confirmation cancellation does not mutate");
  await button("技能").click();
  const skill = page.getByRole("switch", { name: /启用 local-skill/ });
  await skill.waitFor();
  assert.equal(await skill.getAttribute("aria-checked"), "true");
  await skill.press("Space");
  await page.waitForFunction(
    () =>
      document
        .querySelector('[role="switch"]')
        ?.getAttribute("aria-checked") === "false",
  );
  assert.deepEqual((await events()).at(-1), ["skill", false, "1"]);
  await page.getByRole("textbox", { name: "查找技能" }).fill("missing");
  await page.getByText("没有匹配的技能。").waitFor();
  pass(
    "Skills settings standard switch keyboard and filter preserve policy/version",
  );
  await button("向导").click();
  await button("创建个人模式客户端").click();
  await page.getByText("无法打开文档。").waitFor();
  const pick = page.locator('input[type="file"]');
  const googleClient = {
    client_id: "fixture",
    client_secret: "secret",
    redirect_uris: ["wrong"],
  };
  const choose = () =>
    pick.setInputFiles({
      name: "web.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify({ web: googleClient })),
    });
  await choose();
  await page
    .getByRole("alert")
    .getByText(/回调地址不匹配/)
    .waitFor();
  googleClient.redirect_uris = [
    "http://127.0.0.1:42863/api/handoff/google/callback",
  ];
  await choose();
  await page.getByRole("alert").waitFor({ state: "hidden" });
  assert.deepEqual((await events()).at(-1), ["guide-auth"]);
  const dropTarget = page.getByRole("button", { name: /选择或拖入 JSON/ });
  await dropTarget.evaluate((node, client) => {
    const transfer = new DataTransfer();
    transfer.items.add(
      new File([JSON.stringify({ web: client })], "web.json", {
        type: "application/json",
      }),
    );
    node.dispatchEvent(
      new DragEvent("drop", {
        dataTransfer: transfer,
        bubbles: true,
        cancelable: true,
      }),
    );
  }, googleClient);
  await page.waitForFunction(
    () => window.events.filter((x) => x[0] === "guide-auth").length === 2,
  );
  await button("手动填写").click();
  await page.getByPlaceholder("Client ID").fill("fixture");
  await page.getByPlaceholder("Client Secret").fill("secret");
  await button("连接 Google").click();
  assert.deepEqual((await events()).at(-1), ["guide-auth"]);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await page.screenshot({ path: path.join(evidence, "guided-390.png") });
  await button("菜单").click();
  await trigger.click();
  await menu.waitFor();
  const box = await menu.boundingBox();
  assert(
    box.x >= 0 &&
      box.x + box.width <= 391 &&
      box.y >= 0 &&
      box.y + box.height <= 845,
  );
  await page.screenshot({ path: path.join(evidence, "menu-390.png") });
  pass(
    "Google setup link failure and manual authorization, 390 dark menu collision bounds",
  );
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ passed: checks.length, checks }));
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
