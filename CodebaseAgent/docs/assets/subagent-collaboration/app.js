'use strict';
(() => {
  const $ = id => document.getElementById(id);
  const clone = value => JSON.parse(JSON.stringify(value));
  const seed = window.SUBAGENT_FIXTURES;
  if (!seed) throw new Error('缺少隔离的设计稿 fixtures.js');
  const labels = {running:'运行中',idle:'空闲',failed:'失败',unloaded:'未加载',closing:'关闭中',unavailable:'历史不可读'};
  const symbols = {running:'●',idle:'○',failed:'×',unloaded:'–',closing:'○',unavailable:'?'};
  const colors = {running:'accent',idle:'success',failed:'error',unloaded:'muted',closing:'warning',unavailable:'error'};
  const scenarios = [
    {id:'main-running',title:'主方运行中',description:'保留当前 CBA 单列对话与输入区。在底部用一行摘要提供协作入口，不新增常驻侧栏。',checks:['点击底部子方摘要，进入列表。','编辑一段主方草稿，查看子方后返回，检查草稿保留。','输入 /agents 或按 Ctrl+G 打开列表。']},
    {id:'list',title:'子方列表 · 混合状态',description:'当前主方的直接子方，与历史未加载记录一起展示；运行状态、是否加载和最近结果分别表达。',checks:['↑↓ 选择，Enter 或点击条目查看。','搜索名称、任务或状态，再清空搜索。','检查运行、空闲、失败、未加载、关闭中和历史不可读的区别。']},
    {id:'detail-running',title:'运行中的子方',agent:'running',description:'只读查看已提交的对话和工具结果。等待文字复用当前 CBA 扫光，查看本身不向子方发送输入。',checks:['展开工具调用，查看参数和完整结果。','Esc 回列表；Ctrl+G 回主方。','点击“播放协作进展”，观察状态更新但不打断阅读。']},
    {id:'detail-idle',title:'空闲 · 结果已交回',agent:'idle',description:'空闲是运行时状态；最近结果另行显示。结果已交回不等于父方已经采纳，也不等于子方被关闭。',checks:['查看具体审查结论和来源。','展开长工具输出，检查内部滚动。','查看完返回，原列表选择仍在。']},
    {id:'detail-failed',title:'失败与可见证据',agent:'failed',description:'明确显示失败的实际阶段和已提交事实，不把测试未运行写成通过；界面不提供重新派工。',checks:['展开失败的工具，阅读错误。','检查失败前的已提交内容仍然可见。','返回主方提出后续安排，而不是在子方直接输入。']},
    {id:'detail-unloaded',title:'历史子方 · 未加载',agent:'unloaded',description:'历史可读，但没有运行中的执行体。查看不会占用驻留名额，不恢复 Session 或续做旧任务。',checks:['查看历史检查点与已提交结果。','检查未加载与空闲的视觉区别。','确认没有“继续执行”或直接输入入口。']},
    {id:'detail-closing',title:'关闭中',agent:'closing',description:'关闭请求已由主方发起，当前仍等待执行收束。这里只观察，不把请求接纳显示为关闭完成。',checks:['查看已有结果，不隐藏历史。','检查状态文案表达“等待收束”。','切回主方不会改变这项生命周期。']},
    {id:'detail-unavailable',title:'历史不可读',agent:'unavailable',description:'索引和聊天正文分开处理。无法读取日志时保留身份与诊断，不显示空对话或虚假的成功状态。',checks:['点击“重新读取历史”，查看只读错误反馈。','确认不会新建会话或恢复子方。','返回列表后仍可选择其他子方。']},
    {id:'list-empty',title:'没有子方',description:'当前主方没有协作记录。界面提供解释和返回，不在这里新增派工入口。',checks:['检查空态文案和返回路径。','输入搜索不会凭空出现结果。','返回主方，原有草稿不受影响。']},
    {id:'list-loading',title:'正在读取列表',description:'列表读取与任务运行是不同动作。保留主方运行状态，等待只读目录数据。',checks:['点击“完成读取”进入正常列表。','Esc 随时返回主方。','检查加载状态没有伪造子方或进度百分比。']},
    {id:'list-error',title:'列表读取失败',description:'无法可靠取得列表时明确失败，保留主方视图。重新读取只影响目录展示。',checks:['点击“重新读取”模拟恢复。','按 Esc 返回主方。','检查失败不会清空已有草稿或关闭协作组。']},
    {id:'list-no-match',title:'搜索没有匹配',description:'搜索无匹配与没有子方、读取失败分别展示。清除搜索后可回到完整列表。',checks:['点击“清空搜索”恢复所有条目。','尝试中文任务词“目录”或名称 tui_review。','Esc 先清空搜索，再 Esc 返回主方。']},
    {id:'main-idle',title:'主方已完成',description:'主方完成与子方退出不是同一个事实。仍可只读检查子方与历史，草稿保持可编辑。',checks:['查看最终结论与耗时。','打开列表，确认失败或关闭中的子方仍按真实状态展示。','查看子方后返回普通输入区。']},
    {id:'background',title:'查看期间主方更新',agent:'idle',description:'进入子方只是切换查看对象。点击播放后，模拟子方结果送达主方和主方完成，当前阅读位置保持。',checks:['点击“播放协作进展”。','观察底部主方更新提示，再返回主方。','在对话中向上滚动，检查新内容不会强制跳到末尾。']}
  ];
  let state;
  let noticeTimer;
  let progressTimer;
  let loadingTimer;
  const scrollPositions = new Map();
  const expanded = new Set();
  const expandedInfo = new Set();
  const collapsedGroups = new Set();
  let panelSelection = '';
  const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter('zh',{granularity:'grapheme'}) : null;
  const esc = text => String(text ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  function width(text) {
    const cp = text.codePointAt(0);
    return cp >= 0x1100 && (cp <= 0x115f || cp === 0x2329 || cp === 0x232a || (cp >= 0x2e80 && cp <= 0xa4cf) || (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff) || (cp >= 0xfe10 && cp <= 0xfe6f) || (cp >= 0xff01 && cp <= 0xff60) || (cp >= 0x1f300 && cp <= 0x1faff) || cp >= 0x20000) ? 2 : 1;
  }
  function cells(text) {
    const parts = segmenter ? [...segmenter.segment(String(text))].map(x=>x.segment) : [...String(text)];
    return parts.map((char,i) => char === '\n' ? '<br>' : `<span class="g" style="--w:${width(char)};--i:${i}">${esc(char)}</span>`).join('');
  }
  function notice(text) {
    $('terminal-notice').textContent = text;
    $('terminal-notice').hidden = false;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(()=>{$('terminal-notice').hidden=true;},4200);
  }
  function selectedAgent() { return state.agents.find(agent => agent.id === state.agentId); }
  function filteredAgents() {
    if (state.listMode === 'empty') return [];
    const query = state.query.trim().toLowerCase();
    return state.agents.filter(agent => `${agent.name} ${agent.label} ${agent.task} ${labels[agent.state]}`.toLowerCase().includes(query));
  }
  function savePosition() {
    if (!state) return;
    const key = state.view === 'detail' ? state.agentId : 'main';
    const pane = state.view === 'detail' ? $('detail-scroll') : $('main-scroll');
    scrollPositions.set(key,pane.scrollTop);
  }
  function restorePosition(key, pane, bottom = false) {
    pane.scrollTop = scrollPositions.has(key) ? scrollPositions.get(key) : bottom ? pane.scrollHeight : 0;
  }
  function stopPlayback() {
    clearInterval(progressTimer);progressTimer=null;
    $('play').textContent='播放协作进展';$('play').setAttribute('aria-pressed','false');
  }
  function applyScenario(id) {
    stopPlayback();clearTimeout(loadingTimer);clearTimeout(noticeTimer);
    const scene = scenarios.find(scene=>scene.id===id) || scenarios[0];
    state={main:clone(seed.main),agents:clone(seed.agents),view:'main',agentId:null,query:'',listMode:'ready',parentRunning:id!=='main-idle',parentUnread:0,childUnread:0,progress:0,queued:[],draft:seed.main.draft,scene:scene.id};
    scrollPositions.clear();expanded.clear();expandedInfo.clear();collapsedGroups.clear();panelSelection='';
    $('scenario').value=scene.id;$('composer').value=state.draft;$('search').value='';$('terminal-notice').hidden=true;
    if (id.startsWith('list')) state.view='list';
    if (id==='list-empty') state.listMode='empty';
    if (id==='list-loading') state.listMode='loading';
    if (id==='list-error') state.listMode='error';
    if (id==='list-no-match') state.query='不存在的子方';
    if (scene.agent) {
      state.view='detail';state.agentId=state.agents.find(agent=>agent.state===scene.agent).id;panelSelection=state.agentId;
    }
    if (id==='main-idle') state.main.messages.push({type:'assistant',text:'任务结构与独立压缩入口已完成。已保留取消、持久恢复和输入接续语义；子方审查结果与失败说明已逐项核对。真实模型体验仍由你验证。'});
    $('scenario-title').textContent=scene.title;$('scenario-description').textContent=scene.description;
    $('scenario-checks').innerHTML=scene.checks.map(check=>`<li>${esc(check)}</li>`).join('');
    renderAll();
    if (state.view==='list') $('search').focus(); else if (state.view==='detail') $('detail-scroll').focus();
  }
  function formatTool(tool,key) {
    const names={read_file:'读取文件',search_text:'搜索文本',list_files:'列出文件',cargo_test:'运行测试',run_command:'运行命令',inspect_conversation:'读取历史'};
    const status=tool.status || 'success';
    const marker={success:'✓',running:'●',failed:'×'}[status] || '○';
    const open=expanded.has(key);
    const args=String(tool.args||'');
    const preview=args.split('\n')[0];
    return `<div class="tool-line"><button class="tool-button" data-tool="${esc(key)}" data-status="${esc(status)}" aria-expanded="${open}"><span style="color:#5a6068">${open?'▾':'▸'} </span><span class="symbol">${marker}</span> ${esc(names[tool.name]||tool.name||'工具调用')} <span class="muted"> ${esc(preview)}</span></button>${open?`<div class="tool-output"><span class="field-label">参数</span><pre>${esc(args||'未记录')}</pre><br><span class="field-label">结果</span><pre>${esc(tool.output||tool.text||'尚未取得结果')}</pre></div>`:''}</div>`;
  }
  function messagesHTML(messages, scope, running) {
    let html='';
    for (let i=0;i<messages.length;i++) {
      const message=messages[i];
      if (message.type==='process'||message.type==='tool') {
        const group=[];const start=i;
        while(i<messages.length&&(messages[i].type==='process'||messages[i].type==='tool'))group.push(messages[i++]);
        i--;const groupKey=`${scope}:group:${start}`;const open=!collapsedGroups.has(groupKey);
        const tools=group.filter(item=>item.type==='tool').length;
        if(!tools){html+=group.map(item=>`<div class="process-message standalone-process text">${cells(item.text)}</div>`).join('');continue;}
        html+=`<section class="work-group"><button class="work-header" data-group="${groupKey}" aria-expanded="${open}">${open?'▾':'▸'} 工作过程 · ${tools} 次工具调用</button>${open?`<div class="work-body">${group.map((item,index)=>item.type==='tool'?formatTool(item,`${scope}:${start+index}`):`<div class="process-message text">${cells(item.text)}</div>`).join('')}</div>`:''}</section>`;
      } else if (message.type==='checkpoint') {
        html+=`<div class="message checkpoint text">${cells(message.text)}</div>`;
      } else if (message.type==='error') {
        html+=`<div class="message message-line local-error"><span>!</span><div class="text">${cells(message.text)}</div></div>`;
      } else if (scope!=='main'&&message.type==='user') {
        html+=`<div class="message"><div class="source-label">来自主方 · 任务派发</div><div class="text" style="padding-left:calc(2*var(--cell))">${cells(message.text)}</div></div>`;
      } else {
        const user=message.type==='user';
        html+=`<article class="message ${user?'user':'assistant'}"><div class="message-line"><span class="message-marker">${user?'›':'◇'}</span><div class="text">${cells(message.text)}</div></div></article>`;
      }
    }
    if(running) html+=`<div class="status-tail"><span class="status-text sweep">${cells('正在思考中')}</span></div>`;
    return html;
  }
  function renderMain() {
    const pane=$('main-scroll');const old=pane.scrollTop;
    pane.innerHTML=messagesHTML(state.main.messages,'main',state.parentRunning);
    if(!state.parentRunning)pane.insertAdjacentHTML('beforeend','<div class="muted" style="padding-left:20px">耗时 2 分 13 秒</div>');
    restorePosition('main',pane,true);if(old>0&&!scrollPositions.has('main'))pane.scrollTop=old;
    const running=state.agents.filter(agent=>agent.state==='running').length;
    const entryLabel=state.listMode==='empty'?'▸ 子方 0':`▸ 子方 ${state.agents.length} · ${running} 运行${state.parentUnread?` · ${state.parentUnread} 条新结果`:''}`;
    $('agents-entry').innerHTML=`<span class="entry-label">${esc(entryLabel)}</span><span class="entry-key">Ctrl+G 查看</span>`;
    const cols=Number($('terminal').style.getPropertyValue('--cols'))||100;
    $('model-info').innerHTML=`${esc(cols<75?'GPT-6.1 · 高':state.main.model+' · 高 · 上下文 64%')} <span class="permission">[${esc(state.main.permission)}]</span>`;
    $('composer').placeholder=state.parentRunning?'补充当前任务 · Enter 发送 · Tab 排队':'描述问题，或输入 / 查看命令…';
    $('main-help').textContent=state.parentRunning?'Enter 补充 · Tab 排队 · Ctrl+J 换行 · Esc 取消':'Enter 提交 · Ctrl+J 换行 · Ctrl+Q 退出';
    $('queue-line').hidden=!state.queued.length;$('queue-line').textContent=`  排队 ${state.queued.length} · ${state.queued.join(' / ')}`;
    resizeComposer();
  }
  function renderList() {
    const search=$('search');if(search.value!==state.query)search.value=state.query;
    $('clear-search').hidden=!state.query;
    const host=$('agent-list');const list=filteredAgents();
    $('list-summary').textContent=state.listMode==='empty'?'0 个子方':state.query?`${list.length} / ${state.agents.length} 个子方`:`${state.agents.length} 个子方`;
    if(state.listMode==='loading') {
      host.innerHTML='<div class="empty-list"><p class="sweep status-text">正在读取…</p></div>';
      $('selected-summary').textContent='';return;
    }
    if(state.listMode==='error') {
      host.innerHTML='<div class="empty-list"><p class="error">! 无法读取子方列表：协作目录暂时不可读。</p><button data-action="refresh">重试</button></div>';
      $('selected-summary').textContent='';return;
    }
    if(!list.length) {
      host.innerHTML=state.query?'<div class="empty-list"><p>没有匹配的子方</p><button data-action="clear">清空搜索</button></div>':'<div class="empty-list"><p>暂无子方协作记录。</p></div>';
      $('selected-summary').textContent='';return;
    }
    if(!list.some(agent=>agent.id===panelSelection))panelSelection=list[0].id;
    host.innerHTML=list.map(agent=>`<button class="agent-option" role="option" aria-selected="${agent.id===panelSelection}" id="option-${agent.id}" data-agent="${agent.id}" tabindex="${agent.id===panelSelection?'0':'-1'}"><span class="option-first"><span class="option-cursor">${agent.id===panelSelection?'> ':''}</span><span class="option-name">${esc(agent.name)}</span><span class="option-state ${colors[agent.state]}">${symbols[agent.state]} ${esc(labels[agent.state])}</span></span><span class="option-second">${esc(agent.brief||agent.label)}</span></button>`).join('');
    const selected=list.find(agent=>agent.id===panelSelection);
    $('selected-summary').textContent=selected.lastActivity;
  }
  function renderDetail() {
    const agent=selectedAgent();if(!agent)return;
    $('detail-name').textContent=agent.name;
    const infoOpen=expandedInfo.has(agent.id);
    $('detail-meta').innerHTML=`<div class="meta-summary"><span class="${colors[agent.state]}">${symbols[agent.state]} ${esc(labels[agent.state])}</span><button data-info="${agent.id}" aria-expanded="${infoOpen}">${infoOpen?'▾':'▸'} 信息</button></div>${infoOpen?`<div class="meta-body"><div class="text">${cells(agent.task)}</div><div>${esc(agent.model)}</div><div class="muted">${esc(agent.id)} · ${esc(agent.lastActivity)}</div></div>`:''}`;
    const pane=$('detail-scroll');
    if(agent.state==='unavailable') {
      const diagnostic=agent.thread.find(item=>item.type==='tool');
      const errorOpen=expandedInfo.has(agent.id+':error');
      pane.innerHTML=`<div class="message local-error">! 历史日志文件不存在。</div><button class="accent" data-action="retry-history">重新读取</button> <button class="muted" data-info="${agent.id}:error" aria-expanded="${errorOpen}">${errorOpen?'▾':'▸'} 错误详情</button>${errorOpen?`<div class="tool-output"><pre>${esc(diagnostic?.output||'记录不可用')}</pre></div>`:''}`;
    } else {
      pane.innerHTML=messagesHTML(agent.thread,agent.id,agent.state==='running');
    }
    restorePosition(agent.id,pane);
    $('parent-status').textContent=state.parentUnread?`${state.parentUnread} 条主方更新`:state.parentRunning?'主方运行中':'主方已完成';
    $('new-messages').hidden=!state.childUnread;$('new-messages').textContent=`↓ ${state.childUnread} 条新内容`;
  }
  function renderAll() {
    $('root-view').hidden=state.view==='detail';
    $('root-view').classList.toggle('dimmed',state.view==='list');
    $('root-view').inert=state.view!=='main';
    $('agents-layer').hidden=state.view!=='list';$('detail-view').hidden=state.view!=='detail';
    renderMain();renderList();renderDetail();
    $('view-label').textContent=state.view==='main'?'主方对话':state.view==='list'?'主方 → 子方协作':'主方 → 子方协作 → 只读对话';
  }
  function openList() {
    savePosition();state.view='list';state.childUnread=0;renderAll();$('search').focus();
  }
  function openAgent(id) {
    savePosition();panelSelection=id;state.agentId=id;state.view='detail';state.childUnread=0;renderAll();$('detail-scroll').focus();
  }
  function backParent() {
    savePosition();state.view='main';state.parentUnread=0;state.childUnread=0;renderAll();$('composer').focus();
  }
  function backList() {savePosition();state.view='list';state.childUnread=0;renderAll();const option=document.getElementById(`option-${panelSelection}`);if(option)option.focus();else $('search').focus();}
  function refreshList() {
    clearTimeout(loadingTimer);state.listMode='loading';renderList();
    loadingTimer=setTimeout(()=>{state.listMode='ready';renderList();notice('已重新读取模拟目录；没有恢复或启动子方。');},650);
  }
  function resizeComposer() {
    const editor=$('composer');
    editor.style.height='0px';
    const rows=Math.max(1,Math.ceil(editor.scrollHeight/20));
    editor.style.height=`${Math.min(5,rows)*20}px`;
    editor.style.overflowY=rows>5?'auto':'hidden';
  }
  function setSize() {
    const available=Math.max(240,$('terminal').parentElement.clientWidth);
    let cols,rows;
    switch($('size').value) {
      case 'wide':cols=120;rows=38;break;
      case 'narrow':cols=60;rows=32;break;
      case 'short':cols=100;rows=20;break;
      case 'fit':cols=Math.max(26,Math.floor(available/10));rows=Math.max(20,Math.min(40,Math.floor((window.innerHeight-160)/20)));break;
      default:cols=100;rows=36;
    }
    // A smaller browser crops neither content nor columns: use a narrower terminal.
    cols=Math.min(cols,Math.max(26,Math.floor(available/10)));
    $('terminal').style.setProperty('--cols',cols);$('terminal').style.setProperty('--rows',rows);
    $('terminal').classList.toggle('narrow',cols<75);$('terminal').classList.toggle('compact-height',rows<=22);
    $('geometry-label').textContent=`${cols} × ${rows} · 10 × 20 px/格`;
    if(state){savePosition();renderAll();}
  }
  function playStep() {
    savePosition();state.progress++;
    const agent=state.agents.find(agent=>agent.state==='running');
    if(agent) {
      for(const message of agent.thread) {
        if(message.type==='tool'&&message.status==='running') {
          message.status='success';
          message.output='src/conversation_title.rs：仅普通任务成功参与标题资格判断。\n标题、改名与删除都使用受管目录身份，未发现绕过目录校验的调用方。';
        }
      }
      agent.state='idle';agent.lastActivity='刚刚 · 已提交核对结果';agent.summary='目录归属与调用方已核对，结果已提交主方。';
      agent.thread.push({type:'assistant',text:'核对完成：查找、标题与删除都使用相同的目录归属校验。没有发现从当前工作目录绕过受管分区的入口。结果已交回主方，当前空闲。'});
      state.main.messages.push({type:'process',text:`来自 ${agent.name} 的结果：目录归属边界已核对，未发现阻塞。主方继续核对 TUI 接续。`});
      if(state.view!=='main')state.parentUnread++;
      if(state.view==='detail'&&state.agentId===agent.id)state.childUnread++;
    } else {
      state.parentRunning=false;
      state.main.messages.push({type:'assistant',text:'已完成本轮核对。目录边界与关闭窗口的输入接续已确认；回归子方报告的 fixture 类型缺失单独记录，未冒称测试通过。子方历史保留，可继续只读查看。'});
      if(state.view!=='main')state.parentUnread++;
      stopPlayback();
    }
    renderAll();
  }
  $('scenario').innerHTML=scenarios.map(scene=>`<option value="${scene.id}">${esc(scene.title)}</option>`).join('');
  $('scenario').addEventListener('change',event=>applyScenario(event.target.value));
  $('size').addEventListener('change',setSize);
  $('reset').addEventListener('click',()=>applyScenario($('scenario').value));
  $('play').addEventListener('click',()=>{
    if(progressTimer){stopPlayback();return;}
    if(!state.parentRunning){notice('本轮模拟已结束。重置场景后可重新播放。');return;}
    $('play').textContent='暂停协作进展';$('play').setAttribute('aria-pressed','true');
    playStep();if(state.parentRunning)progressTimer=setInterval(playStep,3500);
  });
  $('agents-entry').addEventListener('click',openList);$('close-list').addEventListener('click',backParent);
  $('back-list').addEventListener('click',backList);$('back-parent').addEventListener('click',backParent);
  $('refresh-list').addEventListener('click',refreshList);
  $('clear-search').addEventListener('click',()=>{state.query='';renderList();$('search').focus();});
  $('search').addEventListener('input',event=>{state.query=event.target.value;panelSelection='';renderList();});
  $('composer').addEventListener('input',event=>{state.draft=event.target.value;resizeComposer();});
  $('main-scroll').addEventListener('scroll',()=>{if(state?.view==='main')scrollPositions.set('main',$('main-scroll').scrollTop);});
  $('detail-scroll').addEventListener('scroll',()=>{if(state?.view==='detail')scrollPositions.set(state.agentId,$('detail-scroll').scrollTop);});
  $('new-messages').addEventListener('click',()=>{state.childUnread=0;$('detail-scroll').scrollTop=$('detail-scroll').scrollHeight;$('new-messages').hidden=true;});
  $('terminal').addEventListener('click',event=>{
    const agent=event.target.closest('[data-agent]');if(agent){openAgent(agent.dataset.agent);return;}
    const info=event.target.closest('[data-info]');if(info){savePosition();expandedInfo.has(info.dataset.info)?expandedInfo.delete(info.dataset.info):expandedInfo.add(info.dataset.info);renderAll();document.querySelector(`[data-info="${info.dataset.info}"]`)?.focus();return;}
    const tool=event.target.closest('[data-tool]');if(tool){savePosition();expanded.has(tool.dataset.tool)?expanded.delete(tool.dataset.tool):expanded.add(tool.dataset.tool);renderAll();document.querySelector(`[data-tool="${tool.dataset.tool}"]`)?.focus();return;}
    const group=event.target.closest('[data-group]');if(group){savePosition();collapsedGroups.has(group.dataset.group)?collapsedGroups.delete(group.dataset.group):collapsedGroups.add(group.dataset.group);renderAll();return;}
    const action=event.target.closest('[data-action]')?.dataset.action;
    if(action==='clear'){state.query='';renderList();$('search').focus();}
    if(action==='refresh')refreshList();
    if(action==='retry-history')notice('仍无法读取：历史日志文件不存在。');
  });
  document.addEventListener('keydown',event=>{
    const within=$('terminal').contains(event.target);
    if(!within&&event.target!==document.body)return;
    if(event.ctrlKey&&event.key.toLowerCase()==='g'){event.preventDefault();state.view==='main'?openList():backParent();return;}
    if(event.key==='Escape'){
      event.preventDefault();
      if(!$('terminal-notice').hidden){$('terminal-notice').hidden=true;return;}
      if(state.view==='detail')backList();
      else if(state.view==='list'){if(state.query){state.query='';renderList();$('search').focus();}else backParent();}
      else notice('设计稿不取消真实任务。请通过场景选择检查不同生命周期。');
      return;
    }
    if(state.view==='list'){
      if(event.key==='ArrowDown'||event.key==='ArrowUp'){
        event.preventDefault();const list=filteredAgents();if(!list.length)return;
        const index=Math.max(0,list.findIndex(agent=>agent.id===panelSelection));
        panelSelection=list[(index+(event.key==='ArrowDown'?1:-1)+list.length)%list.length].id;
        renderList();const option=document.getElementById(`option-${panelSelection}`);option?.focus();option?.scrollIntoView({block:'nearest'});
      } else if(event.key==='Enter'&&state.listMode==='ready'){
        if(event.target.closest('button:not([data-agent])'))return;
        event.preventDefault();if(panelSelection&&filteredAgents().length)openAgent(panelSelection);
      } else if(event.key==='/'&&event.target!==$('search')){event.preventDefault();$('search').focus();}
      else if(event.key.toLowerCase()==='r'&&event.target!==$('search')){event.preventDefault();refreshList();}
      return;
    }
    if(state.view==='main'&&event.target===$('composer')){
      if(event.ctrlKey&&event.key.toLowerCase()==='j'){event.preventDefault();$('composer').setRangeText('\n',$('composer').selectionStart,$('composer').selectionEnd,'end');state.draft=$('composer').value;resizeComposer();return;}
      if(event.key==='Enter'&&!event.shiftKey){event.preventDefault();if($('composer').value.trim()==='/agents'){state.draft='';$('composer').value='';openList();}else notice('这是交互设计稿，未调用模型；主方草稿已保留。');}
      if(event.key==='Tab'&&state.parentRunning&&$('composer').value.trim()){
        event.preventDefault();state.queued.push($('composer').value);state.draft='';$('composer').value='';savePosition();renderMain();notice('已加入模拟主方队列，未发送到真实会话。');
      }
      return;
    }
    if(['PageDown','PageUp','Home','End'].includes(event.key)){
      event.preventDefault();const pane=state.view==='detail'?$('detail-scroll'):$('main-scroll');
      if(event.key==='Home')pane.scrollTop=0;else if(event.key==='End')pane.scrollTop=pane.scrollHeight;else pane.scrollTop+=(event.key==='PageDown'?1:-1)*pane.clientHeight*.8;
    }
    if(state.view==='detail'&&event.key.length===1&&!event.ctrlKey&&!event.altKey&&!event.target.closest('button'))notice('子方对话只读。返回主方后可补充任务；查看不会派工或恢复执行。');
  });
  $('reference-toggle').addEventListener('click',()=>{const show=$('reference-panel').hidden;$('reference-panel').hidden=!show;$('reference-toggle').setAttribute('aria-expanded',String(show));});
  $('reference-choice').addEventListener('change',event=>{$('reference-image').src=`reference/${event.target.value}.svg`;});
  $('notes-toggle').addEventListener('click',()=>{const show=$('review-notes').hidden;$('review-notes').hidden=!show;$('notes-toggle').setAttribute('aria-expanded',String(show));setSize();});
  let resizeTimer;window.addEventListener('resize',()=>{clearTimeout(resizeTimer);resizeTimer=setTimeout(setSize,60);});
  Object.defineProperty(window,'prototypeState',{get:()=>({view:state.view,agentId:state.agentId,parentRunning:state.parentRunning,parentUnread:state.parentUnread,listMode:state.listMode})});
  applyScenario('main-running');setSize();
})();
