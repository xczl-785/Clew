import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../scripts/renderer-styles.mjs";
import { mkdir } from "node:fs/promises";
const {outputFiles}=await build({stdin:{resolveDir:process.cwd(),loader:"tsx",contents:`
import React from "react";import {createRoot} from "react-dom/client";import {Worktrees} from "./src/renderer/Worktrees";import "./src/renderer/styles/index.css";
window.calls=[];window.opened=[];window.conflict=true;
const record={id:"wt-test",source:"/project",path:"/managed/wt-test/repo",branch:"clew/wt-test",base:"base",owner:"child",state:"active"};
const api={forkChoices:async()=>({points:[{sequence:5,label:"回合一",ordinal:1}],active:false,truncated:false}),worktree:async(_,r)=>{window.calls.push(r);switch(r.action){case"list":return{worktrees:[record]};case"diff":return{...record,files:["src/a.ts"],summary:"1 file changed",diff:"-old\\n+new",ignoredFiles:["target/debug/cache","secret-output"]};case"merge":return window.conflict?{merged:false,conflicts:["src/a.ts"],cleaned:false}:{merged:true,cleaned:true};case"cleanup":return{cleaned:true};case"create":return{worktree:record,project:{id:"parallel",path:record.path,name:record.branch}};case"fork":return{worktree:record,threadId:"fork-test",project:{id:"parallel",path:record.path,name:record.branch}};}}};
createRoot(document.getElementById("root")).render(<Worktrees api={api} projectId="project" threadId="source" close={()=>{}} opened={r=>window.opened.push(r)}/>);`},bundle:true,write:false,outfile:"dist/tests/worktrees.js",platform:"browser",jsx:"automatic",target:"chrome134",plugins:[rendererStyles()]});
const browser=await chromium.launch({headless:true,...(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:process.platform==="win32"?{channel:"msedge"}:{})});
try {
 const page=await browser.newPage({viewport:{width:1100,height:850}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 await page.setContent('<html data-theme="light"><body><div id="root"></div></body></html>');
 await page.addStyleTag({content:outputFiles.find(f=>f.path.endsWith(".css")).text});await page.addScriptTag({content:outputFiles.find(f=>f.path.endsWith(".js")).text});
 await page.getByRole("button",{name:"查看差异",exact:true}).click();await page.getByText("1 file changed",{exact:true}).waitFor();
 await page.getByRole("button",{name:"合入原工作区",exact:true}).click();assert.equal(await page.evaluate(()=>calls.filter(c=>c.action==="merge").length),0);
 await page.getByRole("button",{name:"取消",exact:true}).click();assert.equal(await page.evaluate(()=>calls.filter(c=>c.action==="merge").length),0);
 await page.getByRole("button",{name:"合入原工作区",exact:true}).click();await page.getByRole("button",{name:"确认",exact:true}).click();await page.getByRole("status").filter({hasText:"合并冲突，双方均保留：src/a.ts"}).waitFor();
 await page.getByRole("button",{name:"包含忽略文件清理",exact:true}).click();await page.getByText(/确认删除上面列出的所有忽略文件/).waitFor();await page.getByRole("button",{name:"确认",exact:true}).click();
 assert.equal(await page.evaluate(()=>calls.find(c=>c.action==="cleanup").discardIgnored),true);
 await page.getByRole("button",{name:"新建隔离会话",exact:true}).click();await page.getByRole("button",{name:"分叉到隔离会话",exact:true}).click();assert.equal(await page.evaluate(()=>opened.length),2);
 assert.equal(await page.evaluate(()=>calls.find(c=>c.action==="fork").cutoff),5);
 if(process.env.CLEW_WORKTREE_EVIDENCE){await mkdir(process.env.CLEW_WORKTREE_EVIDENCE,{recursive:true});await page.screenshot({path:process.env.CLEW_WORKTREE_EVIDENCE+"/desktop-worktrees.png",fullPage:true});}
 assert.deepEqual(errors,[]);console.log("worktrees UI: preview/cancel/conflict/explicit ignored cleanup/new/fork PASS, 0 pageerrors");
} finally {await browser.close();}
