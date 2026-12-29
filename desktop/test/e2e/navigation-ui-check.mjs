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
const work = path.join(process.env.CLEW_QA_TMPDIR, "navigation-ui-build");
await mkdir(work, { recursive: true });
const fixture = `
import React, {useState} from 'react';
import {createRoot} from 'react-dom/client';
import {WorkbenchNav, RenameDialog, ProjectRemoveDialog} from './src/renderer/WorkbenchNav';
import {SessionSearch} from './src/renderer/SessionSearch';
import {ForkDialog} from './src/renderer/ConversationFork';
import {ConversationTitle} from './src/renderer/ConversationTitle';
import {Button} from './src/renderer/ui';
import './src/renderer/styles/index.css';
const events = window.events = [];
window.clew = {searchThreads: async (_id, query) => { if(query==='fail') throw Error('fixture failure'); return {threads:query==='empty'?[]:[{id:'t1',title:'找到的会话', firstPrompt:'原始提问', archived:true}],complete:true}; }};
function App(){
 const [dialog,setDialog]=useState(''),[name,setName]=useState('原会话'),[busy,setBusy]=useState(false),[expanded,setExpanded]=useState(true);
 const close=()=>setDialog('');
 const project={id:'p1',name:'项目',path:'/fixture'};
 const props={activeId:'p1',projects:[{id:'p1',label:'项目',expanded,loading:false,catalogLoaded:true,hasMore:true,rows:[{key:'t1',id:'t1',title:'长会话标题与更多动作',selected:true,favorite:true,activity:'busy',live:'s1',release:'busy'},{key:'t2',id:'t2',title:'等待审批',selected:false,favorite:false,activity:'approval'}]}],onToggleProject:()=>setExpanded(v=>!v),onThread:()=>events.push('thread'),onThreadAction:(_p,_k,a)=>{events.push(a);if(a==='rename')setDialog('rename');},onReleaseThread:()=>events.push('release'),onMore:()=>events.push('more'),onProjectAction:(_p,a)=>events.push(a),onNew:()=>events.push('new'),onNewInProject:()=>events.push('new-project'),onOpen:()=>events.push('open'),onRefreshProjects:()=>events.push('refresh'),onSearch:()=>setDialog('search'),onSettings:()=>events.push('settings')};
 return <div style={{height:'100vh',display:'grid',gridTemplateColumns:'260px minmax(0,1fr)',fontFamily:'var(--ui-font-sans)',color:'var(--ui-primary)',background:'var(--ui-canvas)'}}><WorkbenchNav {...props}/><main style={{padding:20,minWidth:0}}>
 <div style={{display:'flex',width:180}} data-testid="title-container"><ConversationTitle title="非常长的会话标题，带有👨‍👩‍👧‍👦家庭与末尾识别符 END"/></div>
 <Button onClick={()=>setDialog('fork')}>历史分叉</Button><Button onClick={()=>setDialog('remove')}>移除项目</Button><Button onClick={()=>{document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'}}>切换主题</Button>
 {dialog==='rename'&&<RenameDialog kind="thread" name={name} onName={setName} busy={busy} error={busy?'模拟保存失败':''} save={()=>setBusy(true)} close={close}/>}
 {dialog==='remove'&&<ProjectRemoveDialog label="项目" path="/fixture/项目" busy={false} error="" confirm={()=>{events.push('remove');close();}} close={close}/>}
 {dialog==='search'&&<SessionSearch projects={[project]} close={close} open={()=>{events.push('search-open');close();}}/>}
 {dialog==='fork'&&<ForkDialog mode="history" source={{projectId:'p1',threadId:'t1',title:'历史会话'}} api={{forkChoices:async()=>({active:true,points:Array.from({length:70},(_,i)=>({sequence:70-i,ordinal:70-i,label:'历史轮 '+(70-i)+' 很长的提示 '.repeat(10)}))}),forkThread:async(_p,_t,_op,point)=>{events.push('fork:'+point);throw Error('fixture_retry');}}} pending={()=>undefined} prepare={async(point)=>({operationId:'same-operation',point})} settle={async()=>{}} success={close} close={close}/>}
 </main></div>;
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
  plugins: [rendererStyles()],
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
    viewport: { width: 1180, height: 820 },
  });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("http://127.0.0.1:" + server.address().port);
  const check = async (name, fn) => {
    try {
      await fn();
    } catch (error) {
      console.error(await page.locator("body").innerText());
      console.error(
        await page.locator(":focus").evaluate((el) => el.outerHTML),
      );
      throw error;
    }
    checks.push(name);
    console.log("PASS", name);
  };
  await check("title middle ellipsis without legacy CSS", async () => {
    const title = page.locator(".conversation-title");
    await title.waitFor();
    assert.match(
      await title.locator(".conversation-title-label").innerText(),
      /…/,
    );
    assert.match(await title.getAttribute("aria-label"), /END$/);
    assert.equal(
      await title
        .locator(".conversation-title-intrinsic")
        .evaluate((el) => getComputedStyle(el).visibility),
      "hidden",
    );
  });
  await check(
    "navigation row actions, context keyboard and focus return",
    async () => {
      const row = page.getByTestId("thread-t1");
      await row.focus();
      await page.keyboard.press("Shift+F10");
      await page.getByRole("menu", { name: "会话操作", exact: true }).waitFor();
      assert.equal(
        await page
          .getByRole("menuitem", { name: "释放会话", exact: true })
          .getAttribute("aria-disabled"),
        "true",
      );
      await page.keyboard.press("Escape");
      await page.getByRole("menu").waitFor({ state: "detached" });
      await page.waitForFunction(
        () =>
          document.activeElement?.getAttribute("data-testid") === "thread-t1",
      );
      await row.click({ button: "right" });
      await page.getByRole("menu", { name: "会话操作", exact: true }).waitFor();
      await page.keyboard.press("Tab");
      await page.getByRole("menu").waitFor({ state: "detached" });
      await page.waitForFunction(
        () =>
          document.activeElement?.getAttribute("data-testid") === "thread-t1",
      );
      await row.click({ button: "right" });
      await page.getByRole("menu").waitFor();
      await page.getByTestId("project-new-p1").click();
      await page.getByRole("menu").waitFor({ state: "detached" });
      await page.waitForFunction(
        () =>
          document.activeElement?.getAttribute("data-testid") ===
          "project-new-p1",
      );
      assert(
        (await page.evaluate(() => window.events)).includes("new-project"),
      );
    },
  );
  await check(
    "search success, partial failure, empty and close focus",
    async () => {
      const trigger = page.getByRole("button", { name: /查找会话/ });
      await trigger.click();
      const input = page.getByRole("textbox");
      await page
        .getByTestId("session-search-status")
        .filter({ hasText: "已检查" })
        .waitFor();
      assert.match(
        await page.getByTestId("session-search-results").innerText(),
        /已归档/,
      );
      await input.fill("fail");
      await page
        .getByTestId("session-search-status")
        .filter({ hasText: "无法完整检查" })
        .waitFor();
      await input.fill("empty");
      await page
        .getByTestId("session-search-status")
        .filter({ hasText: "没有匹配" })
        .waitFor();
      await page.keyboard.press("Escape");
      await page.getByRole("dialog").waitFor({ state: "detached" });
      await page.getByRole("dialog").waitFor({ state: "detached" });
      await page.waitForFunction(
        (el) => el === document.activeElement,
        await trigger.elementHandle(),
      );
    },
  );
  await check(
    "rename focus, input limit, busy close guard and failure",
    async () => {
      await page.getByTestId("thread-t1").click({ button: "right" });
      await page.getByRole("menuitem", { name: "重命名", exact: true }).click();
      const input = page.getByRole("textbox");
      await input.waitFor();
      await page.waitForFunction(
        () => document.activeElement?.tagName === "INPUT",
      );
      assert.deepEqual(
        await input.evaluate((el) => [el.selectionStart, el.selectionEnd]),
        [0, 3],
      );
      assert.equal(await input.getAttribute("maxlength"), "112");
      await input.fill("新标题");
      await page.getByRole("button", { name: "保存名称", exact: true }).click();
      await page.getByRole("alert").waitFor();
      await page.keyboard.press("Escape");
      assert.equal(await page.getByRole("dialog").count(), 1);
      assert.equal(await page.getByRole("textbox").isDisabled(), true);
      await page.reload();
    },
  );
  await check(
    "remove cancel restores trigger, confirm reports action",
    async () => {
      const trigger = page.getByRole("button", {
        name: "移除项目",
        exact: true,
      });
      await trigger.click();
      await page.getByRole("button", { name: "取消", exact: true }).click();
      await page.getByRole("dialog").waitFor({ state: "detached" });
      await page.waitForFunction(
        (el) => el === document.activeElement,
        await trigger.elementHandle(),
      );
      await trigger.click();
      await page.getByTestId("project-remove-confirm").click();
      await page.getByRole("dialog").waitFor({ state: "detached" });
      await page.waitForFunction(
        (el) => el === document.activeElement,
        await trigger.elementHandle(),
      );
      assert((await page.evaluate(() => window.events)).includes("remove"));
    },
  );
  await check(
    "70-turn Radix selection keyboard, narrow layout, retry lock",
    async () => {
      await page.getByRole("button", { name: "历史分叉", exact: true }).click();
      await page.setViewportSize({ width: 390, height: 780 });
      await page.evaluate(
        () =>
          new Promise((resolve) =>
            requestAnimationFrame(() => requestAnimationFrame(resolve)),
          ),
      );
      const trigger = page.getByTestId("fork-point");
      await trigger.focus();
      await page.waitForFunction(
        () =>
          document.activeElement?.getAttribute("data-testid") === "fork-point",
      );
      await page.keyboard.press("Enter");
      await page.getByRole("option").nth(69).waitFor({ state: "attached" });
      assert.equal(await page.getByRole("option").count(), 70);
      await page.keyboard.press("End");
      await page.waitForFunction(
        () => document.activeElement?.getAttribute("data-sequence") === "1",
      );
      await page.keyboard.press("Enter");
      assert.match(await trigger.innerText(), /#1 ·/);
      const rect = await page
        .getByTestId("fork-dialog")
        .evaluate((el) => ({ w: el.clientWidth, sw: el.scrollWidth }));
      assert(rect.sw <= rect.w + 1);
      await page.getByTestId("fork-submit").click();
      await page.getByRole("alert").waitFor();
      assert((await page.evaluate(() => window.events)).includes("fork:1"));
      assert.equal(await trigger.isDisabled(), true);
      await page.getByRole("button", { name: "刷新", exact: true }).click();
      assert.equal(await trigger.isDisabled(), false);
      assert.match(await trigger.innerText(), /选择历史轮/);
      await trigger.click();
      await page.keyboard.press("Escape");
      assert.equal(await page.getByRole("dialog").count(), 1);
      await page.keyboard.press("Escape");
      await page.getByRole("dialog").waitFor({ state: "detached" });
    },
  );
  await check("dark theme and status keyboard tooltip", async () => {
    await page.setViewportSize({ width: 1180, height: 820 });
    await page.getByRole("button", { name: "切换主题", exact: true }).click();
    await page.getByTestId("thread-t2").focus();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Shift+Tab");
    await page.waitForFunction(
      () =>
        getComputedStyle(document.querySelector('[data-testid="thread-t2"]'))
          .color === "rgb(233, 237, 242)",
    );
    const status = page
      .getByTestId("thread-t2")
      .locator(".nav-thread-status-text");
    assert((await status.boundingBox()).width > 10);
    if (process.env.CLEW_QA_ARTIFACTS) {
      await mkdir(process.env.CLEW_QA_ARTIFACTS, { recursive: true });
      await page.screenshot({
        path: path.join(process.env.CLEW_QA_ARTIFACTS, "navigation-dark.png"),
      });
    }
  });
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ passed: checks.length, checks }));
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
