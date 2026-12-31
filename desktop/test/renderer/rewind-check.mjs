// Actual React dialog + production tokens/primitives, isolated local fixture.
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { chromium } from 'playwright-core';
import { rendererStyles } from '../../scripts/renderer-styles.mjs';
import { mkdir, readFile, rm } from 'node:fs/promises';
import path from 'node:path';
const evidence=process.env.REWIND_UI_EVIDENCE;
assert(evidence,'Set REWIND_UI_EVIDENCE to the task evidence directory');
await mkdir(evidence,{recursive:true});
const bundle=path.join(evidence,'rewind-fixture.js');
await build({stdin:{contents:`import React from 'react';import {createRoot} from 'react-dom/client';import {RewindDialog} from './RewindDialog';import './styles/index.css';
window.calls=[];window.done=[];const api={rewind:async(p,t,r)=>{window.calls.push(r);if(r.op==='list')return {retention:100,coverage:'Git: tracked + non-ignored files',points:[{id:'p1',label:'修复配置并生成文件',files:2,cutoff:8,protection:false}]};if(r.op==='preview')return {id:'p1',files:[{path:'src/config.ts',kind:'modify'},{path:'generated.txt',kind:'delete'}],diff:'diff --git a/src/config.ts b/src/config.ts\\n--- a/src/config.ts\\n+++ b/src/config.ts\\n@@ -1 +1 @@\\n-after\\n+before\\n',conflicts:['src/config.ts'],token:'fixture-preview',coverage:'git'};if(r.op==='confirm')return {restored:r.mode!=='conversation',fork:r.mode==='code'?null:{threadId:'fork-fixture',cutoff:0}};return {retention:r.turns};}};createRoot(document.getElementById('root')).render(<RewindDialog api={api} projectId='project' threadId='thread' cutoff={8} close={()=>window.done.push('close')} done={id=>window.done.push(id||'code')}/>);`,resolveDir:path.resolve('src/renderer'),sourcefile:'rewind-fixture.tsx',loader:'tsx'},bundle:true,outfile:bundle,plugins:[rendererStyles()],platform:'browser',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'},minify:true});
const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',headless:true});
const errors=[];
try {
 const page=await browser.newPage({viewport:{width:1250,height:980}});page.on('pageerror',e=>errors.push(e.message));
 const js=await readFile(bundle,'utf8'),css=await readFile(bundle.replace(/\.js$/,'.css'),'utf8');
 await page.route('http://127.0.0.1/rewind',r=>r.fulfill({contentType:'text/html',body:`<!doctype html><html><head><meta charset="utf-8"><style>${css}</style></head><body><div id="root"></div><script>${js}</script></body></html>`}));
 await page.goto('http://127.0.0.1/rewind');
 await page.getByRole('button',{name:'预览文件与差异',exact:true}).click();
 assert(await page.getByText('src/config.ts',{exact:true}).count()>0);
 assert(await page.getByRole('button',{name:'确认恢复',exact:true}).isDisabled());
 await page.screenshot({path:path.join(evidence,'rewind-conflict.png'),fullPage:true});
 await page.getByRole('button',{name:'明确选择覆盖还原',exact:true}).click();
 await page.getByRole('button',{name:'确认恢复',exact:true}).click();
 assert.deepEqual(await page.evaluate(()=>window.calls.filter(r=>r.op==='confirm').map(r=>[r.mode,r.overwrite,r.token])),[['code',true,'fixture-preview']]);
 await page.getByRole('combobox',{name:'恢复模式'}).click();await page.getByRole('option',{name:'仅分叉对话，代码不动'}).click();
 await page.getByRole('button',{name:'确认恢复',exact:true}).click();
 assert.equal(await page.evaluate(()=>window.calls.filter(r=>r.op==='confirm').at(-1).mode),'conversation');
 await page.getByRole('combobox',{name:'恢复模式'}).click();await page.getByRole('option',{name:'恢复代码并分叉到轮前'}).click();
 assert(await page.getByRole('button',{name:'确认恢复',exact:true}).isDisabled());
 await page.getByRole('button',{name:'明确选择覆盖还原',exact:true}).click();await page.getByRole('button',{name:'确认恢复',exact:true}).click();
 assert.equal(await page.evaluate(()=>window.calls.filter(r=>r.op==='confirm').at(-1).mode),'code_and_conversation');
 assert.deepEqual(errors,[]);console.log('Rewind production component: three modes, preview required, conflict confirmation, explicit token passed; 0 pageerrors');
} finally {await browser.close();await rm(bundle,{force:true});await rm(bundle.replace(/\.js$/,'.css'),{force:true});}
