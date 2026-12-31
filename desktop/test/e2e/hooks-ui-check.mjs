// Actual shared-primitive Hooks page; isolated bridge, no real user settings.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { readFile } from "node:fs/promises";
import { build } from "esbuild";
import { chromium } from "playwright-core";
const desktop=fileURLToPath(new URL("../..",import.meta.url));
const {outputFiles}=await build({stdin:{contents:`import {createRoot} from 'react-dom/client';import {HooksSettings} from './src/renderer/HooksSettings';import {applyLanguage} from './src/renderer/i18n';const root=createRoot(document.getElementById('root'));window.renderHooks=(id)=>root.render(<HooksSettings key={id} projectId={id}/>);window.setHooksLanguage=(locale)=>applyLanguage({preference:locale,locale,source:'test',version:'1',writable:true});window.renderHooks('A');`,resolveDir:desktop,loader:"tsx"},write:false,bundle:true,jsx:"automatic",outdir:desktop});
const browser=await chromium.launch({headless:true,executablePath:process.env.CLEW_QA_BROWSER_EXECUTABLE || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",args:["--disable-background-networking"]});
const page=await browser.newPage();const errors=[];page.on("pageerror",e=>errors.push(e.message));
try {
 await page.route('**/*',r=>r.request().url()==='http://clew-hooks.fixture.localhost/'?r.fulfill({contentType:'text/html',body:'<!doctype html><meta charset="utf-8"><div id="root"></div>'}):r.abort());
 await page.goto('http://clew-hooks.fixture.localhost/');
 await page.addStyleTag({content:await readFile(new URL('../../dist/renderer/index.css',import.meta.url),'utf8')});
 await page.evaluate(()=>{
   window.calls=[];window.delayed=false;window.pending=[];
   window.sources={A:[{layer:'global',path:'/fixture/home/hooks.json',hash:'global',content:'{}',exists:true,trusted:true,enabled:true},{layer:'project',path:'/fixture/A/.clew/hooks.json',hash:'A-hash',content:'{"hooks":{"Stop":[{"hooks":[{"command":"cargo check"}]}]}}',exists:true,trusted:false,enabled:true}],B:[{layer:'project',path:'/fixture/B/.clew/hooks.json',hash:'B-hash',content:'{"hooks":{}}',exists:true,trusted:false,enabled:true}]};
   window.clew={hooks:async(id,change)=>{window.calls.push({id,change});if(window.delayed&&!change)return await new Promise(resolve=>window.pending.push(()=>resolve(structuredClone(window.sources[id]))));if(change){const source=window.sources[id].find(s=>s.layer===change.layer);if(change.action==='trust'){if(source.hash!==change.hash)throw Error('version_conflict');source.trusted=true;}if(change.action==='revoke')source.trusted=false;if(change.action==='enable')source.enabled=change.enabled;}return structuredClone(window.sources[id]);}};
 });
 await page.addScriptTag({content:outputFiles[0].text});
 await page.getByText('/fixture/A/.clew/hooks.json',{exact:true}).waitFor();
 await page.getByRole('button',{name:'审核并信任'}).click();
 await page.getByRole('button',{name:'确认信任此内容'}).click();
 await page.getByRole('button',{name:'撤销信任'}).waitFor();
 await page.getByRole('button',{name:'撤销信任'}).click();
 await page.getByRole('button',{name:'审核并信任'}).waitFor();
 await page.getByRole('switch',{name:'global Hooks 开关'}).click();
 assert.equal(await page.evaluate(()=>window.sources.A[0].enabled),false);
 await page.getByRole('button',{name:'审核并信任'}).click();
 await page.evaluate(()=>{window.sources.A[1].hash='changed';});
 await page.getByRole('button',{name:'确认信任此内容'}).click();
 await page.getByRole('alert').filter({hasText:'version_conflict'}).waitFor();
 assert.equal(await page.evaluate(()=>window.sources.A[1].trusted),false);
 // Delay A read, switch workspace, resolve B before A: old response must not replace B.
 await page.evaluate(()=>{window.delayed=true;});await page.getByRole('button',{name:'刷新'}).click();
 await page.evaluate(()=>window.renderHooks('B'));
 await page.waitForFunction(()=>window.pending.length===2);
 await page.evaluate(()=>{window.pending[1]();});await page.getByText('/fixture/B/.clew/hooks.json',{exact:true}).waitFor();
 await page.evaluate(()=>{window.pending[0]();window.delayed=false;window.setHooksLanguage('en');});
 await page.getByRole('button',{name:'Review and trust'}).click();await page.getByRole('button',{name:'Trust this exact content'}).click();
 await page.getByRole('button',{name:'Revoke trust'}).waitFor();
 assert.equal(await page.locator('body').getByText('/fixture/A/.clew/hooks.json',{exact:true}).count(),0);
 const last=await page.evaluate(()=>window.calls.at(-1));assert.equal(last.id,'B');assert.equal(last.change.hash,'B-hash');
 assert.deepEqual(errors,[]);
 if(process.env.CLEW_UI_EVIDENCE)await page.screenshot({path:process.env.CLEW_UI_EVIDENCE,fullPage:true});
 console.log('PASS Hooks UI: preview/trust/revoke/toggle/stale-hash/late-workspace-response/English/0 pageerror');
} finally {await browser.close();}
