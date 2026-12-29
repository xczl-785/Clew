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
const work = path.join(process.env.CLEW_QA_TMPDIR, "message-surfaces-ui-build");
await mkdir(work, { recursive: true });
const fixture = `
import React,{useState} from 'react';
import {createRoot} from 'react-dom/client';
import {ChildRecords} from './src/renderer/ChildRecords';
import {Skills} from './src/renderer/SkillsPanel';
import {UsagePanel} from './src/renderer/UsagePanel';
import {SentBrowserAnnotations} from './src/renderer/SentBrowserAnnotations';
import {EditSentMessage} from './src/renderer/EditSentMessage';
import {StaticTurnDiff} from './src/renderer/TurnReview';
import {PeerWorkspaceApproval} from './src/renderer/PeerWorkspaceApproval';
import {Button} from './src/renderer/ui';
import './src/renderer/styles/index.css';
function App(){ const [mode,setMode]=useState(''),[editor,setEditor]=useState(true); const close=()=>setMode('');
return <main style={{padding:20,fontFamily:'var(--ui-font-sans)',background:'var(--ui-canvas)',color:'var(--ui-primary)',minHeight:'100vh'}}>
<Button onClick={()=>setMode('skills')}>设置技能</Button><Button onClick={()=>setMode('children')}>子记录</Button><Button onClick={()=>setMode('usage')}>用量面板</Button><Button onClick={()=>setMode('empty')}>空用量</Button>
<SentBrowserAnnotations value={{text:'已发送正文',submittedAt:'2026-12-29T00:00:00Z',annotations:[{number:1,anchor:{tag:'H2',text:'标题锚点'},note:'请修改此处'}]}}/>
{mode==='skills'&&<Skills pid="p" surface="settings"/>}
{mode==='children'&&<ChildRecords pid="p" parent="t" close={close} catalog={{value:{items:[{id:'child',name:'执行者',state:'closed',task:'任务原文',model:'test'}],truncated:false},loading:false,error:false,refresh:()=>{}}}/>}
{(mode==='usage'||mode==='empty')&&<UsagePanel projectId="p" threadId={mode==='usage'?'t':undefined} close={close}/>}
{editor&&<EditSentMessage scope={{projectId:'p',threadId:'t'}} anchor={{}} draftId="edit" running={false} currentTarget waiting={false} readDraft={async()=>({text:'原消息',attachments:[],unavailableIndexes:[],skillRefs:[]})} submit={async(request)=>{window.events.push(request.text);return {status:'not_committed'};}} check={async()=>({status:'unknown'})} close={()=>setEditor(false)}/>}
<StaticTurnDiff report={{id:'diff',kind:'turn',diff:'old → new',paths:[],truncated:true}}/>
<PeerWorkspaceApproval request={{requestId:'request',repo:'/fixture'}} decide={async(_id,decision)=>{window.events.push(decision);throw Error('unconfirmed');}}/>
</main>};createRoot(document.getElementById('root')).render(<App/>);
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
    window.clew = {
      skills: () =>
        new Promise((resolve) => {
          window.resolveSkills = resolve;
        }),
      childHistory: async () => ({
        child: {
          id: "child",
          name: "执行者",
          state: "closed",
          task: "任务原文",
        },
        entries: [],
        before: null,
      }),
      usage: async () => ({
        input: "100",
        output: "10",
        cached: "50",
        cacheWrite: "0",
        requests: "2",
        last: {
          input: "100",
          output: "10",
          cached: "50",
          cacheWrite: "0",
          model: "test",
        },
        historyIncomplete: true,
        partialTail: false,
      }),
      discardImages: async () => {},
      imageDiscard: async () => {},
      releaseImageDraft: async () => {},
    };
  });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  const checks = [];
  const pass = (s) => {
    checks.push(s);
    console.log("PASS " + s);
  };
  await page.getByRole("button", { name: "子记录", exact: true }).click();
  await page.getByRole("dialog", { name: "子代理", exact: true }).waitFor();
  await page.getByRole("button", { name: /执行者.*已关闭/ }).click();
  const trigger = page.getByRole("button", { name: "初始任务", exact: true });
  await trigger.focus();
  await page.keyboard.press("Enter");
  assert.equal(await trigger.getAttribute("aria-expanded"), "true");
  await page.getByText("任务原文", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /执行者.*已关闭/ }).waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.waitForFunction(
    () => document.activeElement?.textContent === "子记录",
  );
  pass(
    "child list/detail Disclosure keyboard and two-level Escape + opener focus",
  );
  await page.getByRole("button", { name: "用量面板", exact: true }).click();
  await page.getByText("50.0%", { exact: true }).first().waitFor();
  assert.equal(
    await page.getByRole("dialog", { name: "用量", exact: true }).count(),
    1,
  );
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "空用量", exact: true }).click();
  await page.getByText("这个对话还没有已保存的用量。").waitFor();
  await page.keyboard.press("Escape");
  pass("usage metrics and empty state");
  const chip = page.getByRole("button", { name: "1 条注释", exact: true });
  await chip.hover();
  const note = page.getByRole("region", { name: "批注内容" });
  await note.waitFor();
  await note.hover();
  assert.equal(await note.isVisible(), true);
  await chip.focus();
  await page.keyboard.press("Escape");
  await note.waitFor({ state: "hidden" });
  pass("annotation hover crossing and keyboard Escape");
  const edit = page.getByTestId("sent-message-edit-input");
  await edit.fill("修改草稿");
  await page
    .getByRole("button", { name: "修改并重新发送", exact: true })
    .click();
  await page
    .getByText("未提交修改。原消息保留，可检查内容后手动重试。")
    .waitFor();
  assert.equal(await edit.inputValue(), "修改草稿");
  await edit.focus();
  await page.keyboard.press("Escape");
  await edit.waitFor({ state: "hidden" });
  pass("edit failed receipt retains draft and Escape closes");
  await page.getByRole("button", { name: "登记并创建", exact: true }).click();
  await page.getByText("未确认审批结果。请核对当前任务后重试。").waitFor();
  pass("approval failure remains explicit");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await chip.hover();
  await note.waitFor();
  const box = await note.boundingBox();
  assert(box.x >= 0 && box.x + box.width <= 391);
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
    true,
  );
  const evidence = path.join(
    process.env.CLEW_QA_TMPDIR,
    "message-surfaces-evidence",
  );
  await mkdir(evidence, { recursive: true });
  await page.screenshot({
    path: path.join(evidence, "surfaces-dark-390.png"),
    fullPage: true,
  });
  pass("390 dark surfaces stay within viewport without legacy CSS");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "设置技能", exact: true }).click();
  await page.getByText("正在读取技能…", { exact: true }).waitFor();
  assert.equal(
    await page
      .locator(".clew-skills-settings")
      .evaluate((el) => getComputedStyle(el).display),
    "grid",
  );
  await page.evaluate(() =>
    window.resolveSkills({ items: [], complete: true, diagnosticCount: 0 }),
  );
  await page.getByText("没有发现已配置的技能。", { exact: true }).waitFor();
  pass(
    "direct settings Skills surface retains grid and loading/empty without catalog wrapper",
  );
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ passed: checks.length, checks }));
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
