'use strict';
const $ = id => document.getElementById(id);
const ui = Object.fromEntries(['terminal','body','conversation','messages','observer','timeline','detail','detailToggle','latest','track','thumb','question','cancel','status','context','scenario','width','widthValue','modeLabel','eventLatest','exitScreen'].map(id => [id,$(id)]));
let state = { mode:'auto', running:false, exited:false, follow:true, unread:0, events:[], selected:-1, eventFollow:true, eventUnread:0, detail:false, timers:[], generation:0, scenario:'complete' };
let drag = null, anchor = null, restoring = false;
const maxScroll = () => Math.max(0,ui.conversation.scrollHeight-ui.conversation.clientHeight);
const visiblePanel = () => state.mode === 'open' || (state.mode === 'auto' && ui.terminal.clientWidth >= 1100);
function el(tag, className, text) { const n=document.createElement(tag); if(className)n.className=className; if(text!==undefined)n.textContent=text; return n; }
function saveAnchor() {
  if(state.follow)return {bottom:true};
  const view=ui.conversation.getBoundingClientRect();
  const blocks=[...ui.messages.querySelectorAll('[data-anchor]')];
  const block=blocks.find(n=>n.getBoundingClientRect().bottom>view.top+2);
  if(!block)return null;
  // A text offset anchors a wrapped line instead of its old screen row.
  let offset=0, delta=block.getBoundingClientRect().top-view.top;
  const node=block.firstChild;
  if(node && node.nodeType===Node.TEXT_NODE && node.length && block.tagName!=='PRE') {
    const range=document.createRange();
    for(let i=0;i<node.length;i++) {range.setStart(node,i);range.setEnd(node,i+1);const r=range.getBoundingClientRect();if(r.bottom>view.top+2){offset=i;delta=r.top-view.top;break;}}
  }
  return {block,offset,delta};
}
function restoreAnchor(a) {
  if(!a)return;
  restoring=true;
  if(a.bottom)ui.conversation.scrollTop=maxScroll();
  else if(a.block.isConnected) {
    let top=a.block.getBoundingClientRect().top;
    const node=a.block.firstChild;
    if(node && node.nodeType===Node.TEXT_NODE && a.offset<node.length && a.block.tagName!=='PRE') {const r=document.createRange();r.setStart(node,a.offset);r.setEnd(node,Math.min(a.offset+1,node.length));top=r.getBoundingClientRect().top;}
    ui.conversation.scrollTop+=top-ui.conversation.getBoundingClientRect().top-a.delta;
  }
  restoring=false; syncScroll();
}
function layout(a=saveAnchor()) {
  drag=null;ui.thumb.classList.remove('dragging');
  const show=visiblePanel(), wasFocused=ui.observer.contains(document.activeElement);
  ui.observer.hidden=!show;
  ui.observer.classList.toggle('overlay',ui.terminal.clientWidth<1100);
  const covered=show&&ui.terminal.clientWidth<1100;
  const conversationWrap=ui.conversation.parentElement;
  const backgroundFocused=conversationWrap.contains(document.activeElement);
  conversationWrap.inert=covered;
  ui.terminal.classList.toggle('narrow',ui.terminal.clientWidth<740);
  ui.terminal.classList.toggle('short',ui.body.clientHeight<330);
  ui.widthValue.textContent=Math.round(ui.terminal.clientWidth)+' px';
  ui.widthValue.title=ui.terminal.clientWidth<Number(ui.width.value)-3?'画框受浏览器可用宽度限制；自动侧栏需要至少 1100 px，请拉宽浏览器。':'H5 像素仅用于展示布局关系，不等同于终端列数。';
  ui.modeLabel.textContent={auto:'自动',hide:'隐藏',open:'手动'}[state.mode];
  $('panelToggle').setAttribute('aria-expanded',String(show));
  $('autoMode').classList.toggle('active',state.mode==='auto');
  $('observerType').textContent=ui.terminal.clientWidth<1100?'正文覆盖 · F2 返回':'LIVE TRACE';
  if(!show&&wasFocused)ui.question.focus();
  if(covered&&backgroundFocused)focusObservation();
  if(show&&document.activeElement===ui.timeline&&!regionVisible(ui.timeline))focusObservation();
  restoreAnchor(a);anchor=saveAnchor();
}
function regionVisible(node){return !node.hidden&&node.getClientRects().length>0&&getComputedStyle(node).display!=='none';}
function focusObservation(){(regionVisible(ui.timeline)?ui.timeline:ui.detail).focus();}
function setMode(mode) {const a=saveAnchor();state.mode=mode;layout(a);if(mode==='open')focusObservation();}
function togglePanel(){setMode(visiblePanel()?'hide':'open');}
function syncScroll() {
  const max=maxScroll(), h=ui.track.clientHeight, thumb=Math.min(h,Math.max(24,h*ui.conversation.clientHeight/Math.max(1,ui.conversation.scrollHeight)));
  ui.track.style.visibility=max>1?'visible':'hidden';ui.thumb.style.height=thumb+'px';
  ui.thumb.style.top=(max?ui.conversation.scrollTop/max*(h-thumb):0)+'px';
  ui.thumb.setAttribute('aria-valuenow',String(Math.round(max?ui.conversation.scrollTop/max*100:100)));
  ui.latest.hidden=state.follow||max<1;ui.latest.textContent=(state.unread?state.unread+' 条新内容 · ':'')+'↓ 回到最新';
}
function toLatest(){state.follow=true;state.unread=0;ui.conversation.scrollTop=maxScroll();syncScroll();anchor=saveAnchor();}
function scrollByPage(direction){ui.conversation.scrollTop+=direction*Math.max(30,ui.conversation.clientHeight-45);readScrolled();}
function readScrolled(){if(restoring)return;state.follow=maxScroll()-ui.conversation.scrollTop<3;if(state.follow)state.unread=0;syncScroll();anchor=saveAnchor();}
ui.conversation.addEventListener('scroll',readScrolled);
ui.conversation.addEventListener('wheel',e=>{e.preventDefault();ui.conversation.scrollTop+=Math.sign(e.deltaY)*66;readScrolled();},{passive:false});
ui.thumb.addEventListener('pointerdown',e=>{e.preventDefault();e.stopPropagation();drag={y:e.clientY,scroll:ui.conversation.scrollTop,max:maxScroll(),travel:ui.track.clientHeight-ui.thumb.offsetHeight};ui.thumb.setPointerCapture(e.pointerId);ui.thumb.classList.add('dragging');});
ui.thumb.addEventListener('pointermove',e=>{if(!drag)return;const requested=drag.scroll+(e.clientY-drag.y)/Math.max(1,drag.travel)*drag.max;ui.conversation.scrollTop=requested;if(requested<=0||requested>=drag.max){drag.y=e.clientY;drag.scroll=ui.conversation.scrollTop;}readScrolled();});
function endDrag(){drag=null;ui.thumb.classList.remove('dragging');}
ui.thumb.addEventListener('pointerup',endDrag);ui.thumb.addEventListener('lostpointercapture',endDrag);
ui.track.addEventListener('pointerdown',e=>{if(e.target===ui.thumb)return;scrollByPage(e.clientY<ui.thumb.getBoundingClientRect().top?-1:1);});
ui.thumb.addEventListener('keydown',e=>{if(['ArrowUp','ArrowDown','Home','End'].includes(e.key)){e.preventDefault();if(e.key==='Home')ui.conversation.scrollTop=0;else if(e.key==='End')toLatest();else ui.conversation.scrollTop+=e.key==='ArrowUp'?-66:66;readScrolled();}});
let messageId=0;
function addMessage(role,parts) {
  const a=saveAnchor(), box=el('article','message '+role);box.dataset.message=String(++messageId);
  const label=el('div','message-label',({user:'你',agent:'◈ Agent',error:'错误',note:'状态',checkpoint:'CHECKPOINT · 上下文已压缩'})[role]);label.dataset.anchor='true';box.append(label);
  for(const [tag,text] of parts){const n=el(tag,'',text);n.dataset.anchor='true';box.append(n);}
  ui.messages.querySelector('.empty')?.remove();ui.messages.append(box);
  if(state.follow)toLatest();else{state.unread++;restoreAnchor(a);}syncScroll();anchor=saveAnchor();
}
function renderEvents() {
  const oldScroll=ui.timeline.scrollTop;ui.timeline.replaceChildren();
  if(!state.events.length)ui.timeline.append(el('div','timeline-empty',state.scenario==='restore'?'无旧会话执行时间线。\n恢复后产生的新事件将在这里显示。':'当前会话暂无执行事件。'));
  state.events.forEach((event,i)=>{const b=el('button','event'+(i===state.selected?' selected':'')+(event.state==='失败'?' failed':event.state==='运行中'?' running':''));b.type='button';b.tabIndex=-1;b.setAttribute('aria-pressed',String(i===state.selected));const head=el('div','event-head');head.append(el('span','',event.name),el('span','event-status',event.state));b.append(head,el('div','event-id','#'+String(i+1).padStart(3,'0')+' · T1 · 模拟事件'));b.onclick=()=>{state.selected=i;state.eventFollow=false;renderEvents();ui.timeline.focus();};b.ondblclick=()=>toggleDetail();ui.timeline.append(b);});
  ui.eventLatest.hidden=state.eventFollow||!state.events.length;ui.eventLatest.textContent=state.eventUnread?'↓ '+state.eventUnread+' 条新事件':'↓ 最新事件';
  if(state.eventFollow)ui.timeline.scrollTop=ui.timeline.scrollHeight;else ui.timeline.scrollTop=oldScroll;
  renderDetail();
}
function renderDetail(){ui.detail.hidden=!state.detail;ui.observer.classList.toggle('has-detail',state.detail);ui.detailToggle.disabled=!state.events.length;ui.detailToggle.textContent=state.detail?'Enter · 收起详情 / 返回时间线':'Enter · 展开所选项详情';ui.detail.textContent=state.events[state.selected]?.detail||'无可展开详情';}
function toggleDetail(){if(!state.events.length)return;const fromTimeline=document.activeElement===ui.timeline,fromDetail=ui.detail.contains(document.activeElement);state.detail=!state.detail;renderDetail();if(fromTimeline&&!regionVisible(ui.timeline))ui.detail.focus();else if(fromDetail&&!state.detail)ui.timeline.focus();}
function addEvent(name,status,detail){state.events.push({name,state:status,detail});if(state.eventFollow)state.selected=state.events.length-1;else state.eventUnread++;renderEvents();}
function latestEvent(){state.eventFollow=true;state.eventUnread=0;state.selected=state.events.length-1;renderEvents();ui.timeline.focus();}
function setStatus(text,busy=false,failed=false){ui.question.readOnly=state.running||state.exited;ui.status.textContent=(busy?'◌ ':failed?'! ':'● ')+text;ui.status.className=busy?'busy':failed?'failed':'';ui.cancel.hidden=!state.running;$('helpText').textContent=state.running?'运行中不可提交 · Esc 取消 · F2 观察':'Enter 提交 · PgUp/PgDn 阅读 · F2 观察';}
function clearTimers(){state.generation++;state.timers.forEach(clearTimeout);state.timers=[];}
function later(ms,fn){const gen=state.generation;state.timers.push(setTimeout(()=>{if(gen===state.generation&&!state.exited)fn();},ms));}
function finish(text='已完成'){state.running=false;setStatus(text);}
function run(kind='running', question=DEMO.question){
  if(state.running||state.exited)return;clearTimers();state.running=true;
  addMessage('user',[['p',question]]);setStatus('正在请求模型',true);addEvent('模型请求','运行中','模拟请求已开始；没有连接真实模型。');
  if(kind==='compact') {
    setStatus('正在压缩上下文',true);ui.context.textContent='Context 812K / 934.5K · 86.9%';addEvent('上下文压缩','运行中','已达到模拟压缩阈值 800K。');
    later(6500,()=>{addMessage('checkpoint',[['p','此前对话保留为可阅读历史；当前模型上下文使用压缩摘要，不代表仍包含上方全部原文。']]);ui.context.textContent='Context 12.8K / 934.5K · 1.4%';addEvent('上下文压缩','完成','压缩摘要已建立；旧对话仍可阅读。');setStatus('正在请求模型',true);});
    later(11000,()=>{addMessage('agent',[['p','【模拟答复】压缩已完成，现在继续处理你的问题。阅读历史与当前模型上下文在这里明确区分。']]);addEvent('模型答复','完成','最终答复一次性呈现。');finish();});return;
  }
  later(2200,()=>{addEvent('list_files','完成',DEMO.events[1].detail);setStatus('执行工具 · read_file',true);addEvent('read_file','运行中','arguments\n{"path":"src/main.rs"}');});
  later(4900,()=>{if(kind==='toolFailure'){addEvent('read_file','失败','arguments\n{"path":"src/missing.rs"}\n\nerror\n模拟文件不存在；Agent 将继续查找正确路径。');setStatus('正在请求模型',true);}else{addEvent('read_file','完成',DEMO.events[2].detail);setStatus('正在请求模型',true);}});
  later(7600,()=>{addEvent(kind==='toolFailure'?'read_file':'模型请求','完成',kind==='toolFailure'?DEMO.events[3].detail:'证据收集完成，正在组织最终答复。');setStatus('正在请求模型',true);});
  later(11200,()=>{addMessage('agent',kind==='toolFailure'?[['p','【模拟答复】第一次读取的路径不存在，随后找到了 src/main.rs。该工具失败没有终止整轮；入口为 main，直接调用 app::run。']]:DEMO.answer);addEvent('模型答复','完成','最终答复一次性呈现。');finish();});
}
function cancel(){if(!state.running)return;clearTimers();setStatus('正在取消',true);later(700,()=>{addMessage('note',[['p','本轮已取消。已有对话保留，可以输入新的问题。']]);addEvent('取消','完成','已停止本轮模拟计时器。');finish('已取消');});}
function resetScenario(){
  clearTimers();endDrag();state.running=false;state.exited=false;state.follow=true;state.unread=0;state.events=[];state.selected=-1;state.eventFollow=true;state.eventUnread=0;state.detail=false;state.scenario=ui.scenario.value;ui.exitScreen.hidden=true;ui.question.value='';ui.messages.replaceChildren();ui.context.textContent='Context 1.8K / 934.5K · 0.2%';$('guide').textContent=DEMO.guides[state.scenario];setStatus('就绪');
  if(state.scenario==='empty'){const box=el('div','empty');box.append(el('div','empty-mark','◈'),el('h2','','从一个问题开始'),el('p','','当前仓库 fixture-rust-sample。你可以询问入口、调用关系或错误路径。在底部输入问题即可开始；本页只演示交互，不读取真实代码。'));ui.messages.append(box);}
  else {
    addMessage('user',[['p','这个程序的职责是怎样划分的？']]);addMessage('agent',DEMO.answer);
    if(state.scenario==='complete'){addMessage('user',[['p','如果解析失败，后面的报告还会生成吗？']]);addMessage('agent',[['h3','失败会沿返回路径退出'],['p','【模拟答复】不会。parser::parse 返回错误后，app::run 将错误向上传递，不会进入 report::format。main 最后负责将错误展示给用户。'],['pre','parse(input)?;  // 失败时提前返回\nformat(result)  // 仅成功时执行'],['p','可以继续提问，也可以向上滚动阅读上一轮的完整结构说明。']]);state.events=DEMO.events.map(e=>({...e}));state.selected=state.events.length-1;setStatus('已完成');}
    else if(state.scenario==='modelFailure'){addMessage('user',[['p','继续分析错误传播。']]);addMessage('error',[['p','模型请求失败：模拟连接超时。本轮已结束，已有对话保留。可以重新提问；不需要打开观察栏才能知道失败。']]);state.events=[{name:'模型请求',state:'失败',detail:'模拟错误：request timeout\n本轮已终止。无真实请求。'}];state.selected=0;setStatus('本轮失败 · 可重新提问',false,true);}
    else if(state.scenario==='restore'){addMessage('checkpoint',[['p','恢复的历史分隔点。上方原始对话仍可阅读；当前模型上下文使用保存的摘要。']]);addMessage('agent',[['p','【恢复的模拟消息】已经确认程序入口和职责划分。可以接着讨论错误传播。旧会话 trace 未保存，因此观察栏不会重放它。']]);setStatus('会话已恢复');ui.context.textContent='Context 12.8K / 934.5K · 1.4%';}
    else run(state.scenario,state.scenario==='compact'?'继续分析，并整理已有上下文。':DEMO.question);
  }
  renderEvents();layout();toLatest();
}
function exit(force=false){if(state.running&&!force){$('helpText').textContent='运行中 Ctrl+Q 不退出；可先取消，或使用 Ctrl+C 强制退出原型。';return;}clearTimers();state.exited=true;ui.exitScreen.hidden=false;$('restart').focus();}
$('panelToggle').onclick=togglePanel;$('autoMode').onclick=()=>setMode('auto');ui.latest.onclick=toLatest;ui.eventLatest.onclick=latestEvent;ui.detailToggle.onclick=toggleDetail;ui.cancel.onclick=cancel;
$('questionForm').onsubmit=e=>{e.preventDefault();if(!state.running&&!state.exited&&ui.question.value.trim()){const text=ui.question.value.trim();ui.question.value='';run('running',text);}};
ui.question.addEventListener('keydown',e=>{if(e.key==='Enter'&&!e.isComposing){e.preventDefault();$('questionForm').requestSubmit();}});
$('reset').onclick=resetScenario;ui.scenario.onchange=resetScenario;$('append').onclick=()=>{if(state.exited)return;addMessage('agent',[['p','【追加的模拟消息】新内容已经到达。若你正在读历史，这条消息不会把视口拉到底部；点击“回到最新”可以恢复跟随。']]);addEvent('模拟新消息','完成','用于验证对话与时间线独立跟随。');};$('exit').onclick=()=>exit(true);$('restart').onclick=resetScenario;
function setWidth(value){const a=saveAnchor();ui.width.value=value;ui.terminal.style.width=value+'px';ui.widthValue.textContent=value+' px';document.querySelectorAll('[data-width]').forEach(b=>b.classList.toggle('active',b.dataset.width===String(value)));layout(a);}
ui.width.oninput=()=>setWidth(ui.width.value);document.querySelectorAll('[data-width]').forEach(b=>b.onclick=()=>setWidth(b.dataset.width));
document.addEventListener('keydown',e=>{
  if(!ui.terminal.contains(document.activeElement))return;
  if(state.exited)return;
  if(e.key==='F2'){e.preventDefault();e.shiftKey?setMode('auto'):togglePanel();return;}
  if(e.key==='Escape'){e.preventDefault();cancel();return;}
  if(e.ctrlKey&&['q','c'].includes(e.key.toLowerCase())){e.preventDefault();exit(e.key.toLowerCase()==='c');return;}
  const inObserver=ui.observer.contains(document.activeElement);
  if(e.ctrlKey&&['Home','End'].includes(e.key)){e.preventDefault();if(visiblePanel()&&ui.observer.classList.contains('overlay'))setMode('hide');if(e.key==='End')toLatest();else{ui.conversation.scrollTop=0;readScrolled();}return;}
  if(e.key==='Tab'){e.preventDefault();const items=[ui.question];if(visiblePanel()){if(regionVisible(ui.timeline))items.push(ui.timeline);if(regionVisible(ui.detail))items.push(ui.detail);}const i=items.indexOf(document.activeElement);items[(i+(e.shiftKey?-1:1)+items.length)%items.length].focus();return;}
  if(inObserver){
    if(e.key==='Enter'&&[ui.timeline,ui.detail].includes(document.activeElement)){e.preventDefault();toggleDetail();}
    else if(document.activeElement===ui.timeline&&['ArrowUp','ArrowDown','Home','End'].includes(e.key)){e.preventDefault();if(e.key==='End')latestEvent();else{state.eventFollow=false;state.selected=e.key==='Home'?0:Math.max(0,Math.min(state.events.length-1,state.selected+(e.key==='ArrowUp'?-1:1)));renderEvents();ui.timeline.querySelector('.selected')?.scrollIntoView({block:'nearest'});}}
    return;
  }
  if(['PageUp','PageDown'].includes(e.key)){e.preventDefault();if(visiblePanel()&&ui.observer.classList.contains('overlay'))setMode('hide');scrollByPage(e.key==='PageUp'?-1:1);}
});
new ResizeObserver(()=>layout(anchor)).observe(ui.terminal);
resetScenario();
