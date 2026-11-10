/* Headless-only, isolated verification. No connection to an existing browser. */
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const {pathToFileURL} = require('node:url');
function loadPlaywright() {
  if (process.env.CBA_PLAYWRIGHT_MODULE) return require(process.env.CBA_PLAYWRIGHT_MODULE);
  try { return require('playwright'); } catch {}
  const globalRoot = require('node:child_process').execSync('npm root -g',{encoding:'utf8'}).trim();
  return require(path.join(globalRoot,'@playwright','cli','node_modules','playwright'));
}
const {chromium} = loadPlaywright();
const output = path.join(__dirname,'review');
fs.mkdirSync(output,{recursive:true});
const url = process.argv[2] || pathToFileURL(path.join(__dirname,'index.html')).href;
(async()=>{
  const browser = await chromium.launch({headless:true,...(process.env.CBA_CHROMIUM_EXECUTABLE?{executablePath:process.env.CBA_CHROMIUM_EXECUTABLE}:{})});
  const context = await browser.newContext({viewport:{width:1480,height:1050},reducedMotion:'reduce'});
  const page = await context.newPage();
  const errors=[];const requests=[];
  page.on('pageerror',error=>errors.push(error.message));
  page.on('request',request=>requests.push(request.url()));
  const report={scenarios:[],checks:[],screenshots:[],errors:[]};
  const check=(name,test)=>{assert.ok(test,name);report.checks.push(name);};
  async function scenario(id){await page.selectOption('#scenario',id);await page.waitForTimeout(60);}
  async function shot(name){await page.locator('#terminal').screenshot({path:path.join(output,name+'.png'),animations:'disabled'});report.screenshots.push(name+'.png');}
  async function noOverflow(name){
    const sizes=await page.evaluate(()=>({body:document.documentElement.scrollWidth,viewport:innerWidth,terminal:document.getElementById('terminal').getBoundingClientRect().width,stage:document.querySelector('.stage').getBoundingClientRect().width}));
    check(name+' has no page/terminal horizontal overflow',sizes.body<=sizes.viewport+1&&sizes.terminal<=sizes.stage+1);
  }
  try {
    await page.goto(url,{waitUntil:'load'});
    check('production background token',await page.locator('#terminal').evaluate(el=>getComputedStyle(el).backgroundColor)==='rgb(12, 12, 12)');
    check('production composer token',await page.locator('.composer').evaluate(el=>getComputedStyle(el).backgroundColor)==='rgb(22, 25, 29)');
    check('default terminal is 100 columns',await page.locator('#terminal').evaluate(el=>el.offsetWidth)===1000);
    await noOverflow('wide viewport');await shot('main');
    await page.fill('#composer','保留这段主方草稿，查看子方时不发送。');
    await page.locator('#main-scroll').evaluate(el=>{el.scrollTop=0;});
    await page.click('#agents-entry');
    check('list contains six direct children',await page.locator('#agent-list [role=option]').count()===6);
    await shot('list');
    await page.fill('#search','tui_review');
    check('search narrows results',await page.locator('#agent-list [role=option]').count()===1);
    await page.press('#search','Enter');
    check('Enter opens read-only child',await page.evaluate(()=>prototypeState.view)==='detail');
    check('child does not expose composer',!(await page.locator('#composer').isVisible()));
    check('detail metadata is collapsed by default',await page.locator('#detail-meta [data-info]').getAttribute('aria-expanded')==='false');
    check('read-only guidance appears once',await page.locator('#detail-view').innerText().then(text=>(text.match(/只读/g)||[]).length===1));
    await page.locator('#detail-meta [data-info]').click();
    check('full task and model remain accessible',await page.locator('.meta-body').innerText().then(text=>text.includes('GPT-')&&text.includes('fixture-agent-')));
    await page.locator('#detail-meta [data-info]').click();
    const tool=page.locator('#detail-scroll [data-tool]').first();
    await tool.click();check('tool output expands',await tool.getAttribute('aria-expanded')==='true');
    check('expanded tool flows through conversation',await page.locator('#detail-scroll').evaluate(el=>el.scrollHeight>el.clientHeight));
    await page.press('#detail-scroll','End');
    check('keyboard can reach long tool result tail',await page.locator('#detail-scroll .tool-output').first().evaluate(el=>{const area=document.getElementById('detail-scroll').getBoundingClientRect();const bottom=el.getBoundingClientRect().bottom;return bottom<=area.bottom&&bottom>area.top;}));
    const childScroll=await page.locator('#detail-scroll').evaluate(el=>el.scrollTop);
    const childId=await page.evaluate(()=>prototypeState.agentId);
    await page.click('#back-list');await page.click(`[data-agent="${childId}"]`);
    check('child reading position survives list round trip',await page.locator('#detail-scroll').evaluate(el=>el.scrollTop)===childScroll);
    await shot('detail');
    await page.click('#back-parent');
    check('parent draft preserved',await page.inputValue('#composer')==='保留这段主方草稿，查看子方时不发送。');
    check('parent reading position preserved',await page.locator('#main-scroll').evaluate(el=>el.scrollTop)===0);
    await page.selectOption('#size','short');await page.locator('#main-scroll').evaluate(el=>{el.scrollTop=80;});
    const parentScroll=await page.locator('#main-scroll').evaluate(el=>el.scrollTop);
    check('parent preservation fixture is actually scrolled',parentScroll>0);
    await page.click('#agents-entry');await page.fill('#search','tui_review');await page.press('#search','Enter');await page.click('#back-parent');
    check('nonzero parent scroll survives child view',await page.locator('#main-scroll').evaluate(el=>el.scrollTop)===parentScroll);
    await page.selectOption('#size','standard');
    const ids=await page.locator('#scenario option').evaluateAll(options=>options.map(option=>option.value));
    for(const id of ids){
      await scenario(id);
      const s=await page.evaluate(()=>prototypeState);
      check(id+' renders content',await page.locator('#terminal').innerText().then(text=>text.trim().length>30));
      report.scenarios.push({id,view:s.view});
    }
    await scenario('list-no-match');check('no-match is distinct',await page.locator('#agent-list').innerText().then(text=>text.includes('没有匹配')));
    await page.click('[data-action=clear]');check('clear restores results',await page.locator('#agent-list [role=option]').count()===6);
    await scenario('list-empty');check('empty has no fabricated agents',await page.locator('#agent-list [role=option]').count()===0);
    await scenario('list-loading');await page.click('#refresh-list');await page.waitForFunction(()=>prototypeState.listMode==='ready');check('loading can finish read-only',await page.locator('#agent-list [role=option]').count()===6);
    await scenario('list-error');await page.click('[data-action=refresh]');await page.waitForFunction(()=>prototypeState.listMode==='ready');
    check('read failure can retry without dispatch',await page.locator('#agent-list [role=option]').count()===6);
    await scenario('detail-unavailable');await shot('history-unavailable');
    await page.click('#detail-scroll [data-info]');check('error diagnostic remains accessible',await page.locator('#detail-scroll .tool-output').innerText().then(text=>text.includes('文件不存在')));
    await page.click('[data-action=retry-history]');check('history retry preserves diagnostic',await page.locator('#terminal-notice').innerText().then(text=>text.includes('日志文件不存在')));
    await scenario('list');await page.press('#search','ArrowDown');await page.keyboard.press('Enter');check('keyboard selection navigates',await page.evaluate(()=>prototypeState.view)==='detail');
    await page.keyboard.press('Escape');check('Escape returns to list',await page.evaluate(()=>prototypeState.view)==='list');
    await page.keyboard.press('Escape');check('Escape returns to parent',await page.evaluate(()=>prototypeState.view)==='main');
    await scenario('background');await page.locator('#detail-scroll').evaluate(el=>{el.scrollTop=0;});
    await page.click('#play');check('parent updates while child is viewed',await page.evaluate(()=>prototypeState.parentUnread)>0);
    check('child reading position does not jump',await page.locator('#detail-scroll').evaluate(el=>el.scrollTop)===0);
    await page.waitForFunction(()=>prototypeState.parentRunning===false,null,{timeout:6000});
    check('parent completion does not leave child view',await page.evaluate(()=>prototypeState.view)==='detail');
    await page.click('#back-parent');check('return clears parent unread',await page.evaluate(()=>prototypeState.parentUnread)===0);
    await page.click('#reference-toggle');check('native buffer reference loads',await page.locator('#reference-image').evaluate(el=>el.complete&&el.naturalWidth===1000));
    await scenario('detail-running');await page.click('#play');
    check('completed child has no running tools',await page.locator('#detail-scroll [data-status=running]').count()===0);
    await page.click('#play');
    await page.setViewportSize({width:390,height:900});await page.selectOption('#size','narrow');await scenario('list');await page.waitForTimeout(150);await noOverflow('narrow list');await shot('narrow-list');
    await scenario('detail-running');await noOverflow('narrow detail');await shot('narrow-detail');
    await scenario('main-running');await page.fill('#composer','窄屏的长草稿应该根据列宽自动换行并增高，不能把完整的一行任务说明藏在单行输入框后面。');
    check('soft-wrapped composer grows to visible rows',await page.locator('#composer').evaluate(el=>el.clientHeight>20&&el.clientHeight<=100));
    check('composer matches native left margin',await page.locator('#composer').evaluate(el=>Math.round(el.getBoundingClientRect().left-document.getElementById('terminal').getBoundingClientRect().left))===40);
    await page.click('#agents-entry');await page.press('#search','Enter');await page.click('#back-parent');
    check('soft wrap is remeasured after hidden child view',await page.locator('#composer').evaluate(el=>el.clientHeight>20&&el.clientHeight<=100));
    await page.setViewportSize({width:1480,height:850});await page.selectOption('#size','short');await scenario('list');await page.waitForTimeout(150);await noOverflow('short terminal');
    check('short list retains usable scroll area',await page.locator('#agent-list').evaluate(el=>el.clientHeight)>=100);await shot('short-list');
    check('no page exceptions',errors.length===0);
    check('all resources stay local',requests.every(request=>request.startsWith('file:')||/^http:\/\/127\.0\.0\.1(?::\d+)?\//.test(request)));
    report.errors=errors;report.browser=browser.version();report.viewportCount=3;
    fs.writeFileSync(path.join(output,'verification.json'),JSON.stringify(report,null,2)+'\n');
    console.log(JSON.stringify({passed:report.checks.length,scenarios:report.scenarios.length,screenshots:report.screenshots.length,browser:report.browser}));
  } catch(error){
    report.errors.push(error.stack||String(error));
    await page.screenshot({path:path.join(output,'failure.png'),fullPage:true}).catch(()=>{});
    fs.writeFileSync(path.join(output,'verification.json'),JSON.stringify(report,null,2)+'\n');throw error;
  } finally {await context.close();await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
