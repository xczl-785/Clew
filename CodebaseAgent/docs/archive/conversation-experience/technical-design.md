# 对话区域技术实现方案

本包保留已结束的P1–P5与SDK流式切片的设计和调研来源（traceback-only）。阶段证据见[收束记录](../2026-10-16-conversation-and-model-closure.md)，当前行为见[界面契约](../../contracts/INTERFACE_CONTRACT.md)。未采纳推荐仍是历史候选，不因归档变为接受或已实现；后续启动只看[STATUS](../../STATUS.md)。

本方案承接[已确认的交互方向](README.md)，用于安排实现和验证，不代表功能已经完成。分析基线：AgentLab HEAD 4d3601057ce1687df18ad6eb085cc02300967bd9，2026-10-15 当前磁盘源码；CodeGraph先用于定位，但部分索引行号漂移，以下结论以实际文件为准。调查时工作区仅有本专题及文档索引变更，前一线程的协议整理已进入当前基线。实施前仍需复核差异。

## 结论与范围

保留现有 Ratatui/Crossterm、Agent 执行循环、模型适配器及 JSONL Thread。扩展现有观察通道和对话显示模型：一轮一个结构化过程组，工具节点消费真实调用事实，正文通过请求级预览通道原位更新。最终交付仍由 Agent 原有提交结果决定。

用户明确同意分两阶段处理接入：第一版所有接入都有实时工具活动、等待反馈、折叠和回看；Custom Chat、Custom Responses 与 SIWC 接通真实正文预览；普通 SDK 保留完整响应后显示，待整体流程打通后再单独处理 SDK 流式接入。不伪造逐字播放，也不为正文流式发起第二次请求。

当前工作属于功能性界面与观察接口扩展，不是无行为变化的重构。用户已授权按实施计划编码与验证；实际进度由项目STATUS维护，不调用真实云模型。正式契约随已实现行为更新。

## 实施前基线与接缝

| 当前事实 | 证据入口 | 实现影响 |
| --- | --- | --- |
| TUI观察通道已存在，批量消费且保留输入响应；结束前排空观察 | src/tui.rs::ChannelObserver、run_loop、TuiState::observe | 复用，不建立第二个客户端或执行循环 |
| 对话只保存文本消息，但有稳定ID、revision、Markdown、Preview/Delivered/Audit | src/tui/conversation.rs；tui.rs::show_answer_preview、finish_turn | 增加结构化过程条目；复用正文原位替换和现有Markdown |
| RunObservation只有Trace和工具详情，没有正文流 | src/agent/mod.rs:567 | 增加窄正文观察，不把token变成Trace |
| 工具实际准入后才发ToolInvocation；拒绝/未启动取消可能没有名称参数 | src/agent/tool_batch.rs:118、129、145、74 | 从已接受Call批次统一提供身份与详情；执行状态仍由Trace推进 |
| Model只返回完整ModelSample；Custom/SIWC内部消费SSE但不外送正文 | src/model/mod.rs:377；configured.rs:207；responses.rs:80；siwc.rs:118 | 扩展模型观察入口，保持完整返回值权威 |
| SDK调用exec_chat并捕获完整raw body，明确规避0.6.5流式工具批次丢失 | src/model/production.rs:797 | 首版保留，后续专项解决，不能直接改成SDK流式聚合 |
| responses-protocol Session拥有唯一流状态，push仅返回完整回复 | crates/responses-protocol/src/session.rs | 在原解析所有者暴露窄正文投影，不另写一套SSE/Responses状态机 |
| 历史日志有Session/Turn/Call；显示投影却丢了多数Turn身份和边界 | src/thread_store.rs:66、82；thread_store/projection.rs:149、243；agent/mod.rs:812 | 扩充显示投影，不改日志格式或恢复算法 |
| 左侧运行提示与F3复用RunActivity；summary把工具、重试等也说成思考 | src/tui.rs::RunActivity、activity_label、draw_status、metadata_text | 移动展示并修正文案映射，保留仍承担职责的状态 |

## 实施收敛说明

以下是实施中收敛的细节；实际交付状态仍只见[STATUS](../../STATUS.md)，正式行为见[界面契约](../../contracts/INTERFACE_CONTRACT.md)。

- 活动焦点采用F6进入/退出，Esc保留原运行取消语义，F4继续模型选择。
- 高频正文保留最新快照并按约33ms节流；事实队列检查与快照领取共用发送端锁，保证开始、撤回和终态边界先于对应正文消费。
- 空正文快照清除当前候选但不关闭该次尝试；工具撤回关闭候选，重试开启新尝试。明确commentary标记在终态省略phase时仍用于过滤预览。
- Custom Responses Off原完整结果投影可能包含commentary，第一版只过滤新增预览，不借显示扩展修改最终答案/History的既有语义；SIWC最终答案继续按原phase规则投影。
- 自动化渲染、事件模拟和本地HTTP流式验证与真实终端用户验收分别记录，不互相替代。

## 所有权与数据流

~~~text
Provider / SSE
  → 原协议解析与完整结果校验
  → Model 的正文预览观察 + 最终 ModelSample
  → Agent 绑定请求尝试身份；原执行/提交链路不变
  → 进程内 RunObservation / 合并后的正文快照
  → TUI Conversation：用户消息、过程组、回答
  → 现有布局缓存 + Markdown + 活动节点布局
  → Ratatui/Crossterm

JSONL Thread → store显示投影 → Agent恢复视图 → 同一Conversation模型
~~~

- **Agent**仍唯一拥有请求尝试、重试、取消、工具调度、Call/Output提交及Turn终态。
- **模型与协议层**拥有响应解析和正文提取；不接触TUI、折叠或持久化。
- **Conversation/活动组**拥有可重建的显示投影；折叠、焦点、阅读保护是界面状态，不回写领域历史。
- **Thread store**仍拥有耐久事实与恢复；界面不能直接读JSONL或把Trace当恢复输入。
- **渲染层**只把显示条目变成行与命中区域，不解析Provider事件、不执行工具。

采用直接枚举和结构组合表达消息/活动类型，复用现有Model与RunObserver边界。不引入通用事件总线、组件插件、回调注册系统、第二套会话服务或Codex依赖。

## 对话与工具节点

在 tui/conversation.rs 扩展为有稳定身份的显示条目，例如 Message 与 ActivityGroup；原DisplayMessage继续拥有正文、版本、格式和交付状态。新增 tui/activity.rs，集中拥有活动组、工具节点、阶段状态、固定文案与折叠策略。类型名可在实现时按现有命名调整，责任边界不变。

一个组用 Thread/Session/Turn 作用域定位；一次TUI已经固定Thread时仍保留Session，不能只用每个Session重新计数的TurnId。工具按Call身份更新，按已接受批次顺序稳定排列，完成先后只改变对应节点状态，不重排读者正在看的列表。

先在已持久化并接受的CallBatch后发布一条本地调用详情观察，携带各Call身份、名称、参数及批次顺序。替代目前只有成功启动才发送详情的ToolInvocation载体，避免保留两份名称/参数来源。不改既有Trace顺序；ToolStarted才表示执行开始。拒绝、未启动跳过、中止都能找到节点，但明确区分未执行与执行失败。普通等待中的调用可以暂不占可见列表，实际开始或有明确终止状态时显示，组内仍维护其身份。

ToolOutput只补结果正文；ToolFinished/Rejected/Skipped/Aborted等真实类型决定状态，不让is_error覆盖更具体的取消或未启动分类。OutputRecorded表示提交，不等同实际完成时间。工具已成功但随后日志写入失败时，工具结果保持真实，整轮显示失败。

当前侧栏details缓存迁入活动节点作为唯一详情所有者；旧诊断timeline保留，通过键读取同一节点，不复制另一份可独立变化的工具结果。现有侧栏的detail_expanded只控制侧栏自身，不复用于所有主对话节点。

描述采用工具类型与安全的结构化参数固定映射；未知工具回退工具名，缺少明确数量就不写数量，不从自然语言结果猜测统计。工具参数和结果按Plain显示，最终正文复用Markdown；终端控制字符沿既有清洗规则处理。

## 正文预览：先显示，后接受

在Model契约增加一个带请求级观察者的采样入口，返回值仍为ModelSample。默认实现调用既有sample_with_usage，因而SDK与测试替身可保持完整响应模式。ProductionModel显式枚举转发，Custom/SIWC实现正文观察；普通sample/sample_with_usage继续可用于ask、压缩与探针，不接入用户对话预览。

观察者采用一次请求借用的窄typed接口，不是全局回调注册。输出只包含正文候选的增量/替换及必要的正文项身份和类别，不含reasoning、工具参数片段、凭据或原始JSON。协议解析器校验接受事件后再提供投影；Responses在原Session内暴露有序文本变化，不在适配器里重新维护PartialItem。Chat复用StreamTurn已有正文聚合。done-only/terminal-only响应仍可一次性补全，不制造虚假的流式效果。

Agent为每次尝试绑定 Thread/Session/Turn/Step/attempt。重试产生新attempt，下一次采样产生新Step；UI只接受当前未关闭作用域。迟到事件不能覆盖下一轮回答，也不能使终态重新变为运行。观察者关闭或渲染失败继续遵守现有原则：不改变模型、工具或提交结果。

**流中文字在完整终态前只是未交付预览。** Chat及部分Responses不能在第一个字时保证后面不会出现工具调用，因此不能把任何text delta直接当最终答案：

- 明确标为commentary或reasoning的内容不展示。
- 尚未能确定是否最终回答的正文，可作为明确标识的候选预览，不能标Delivered；不主动要求模型生成中间说明。
- 当前响应出现工具调用或最终归类为ToolCalls时，撤去该请求的正文候选，不把它留下当作本轮答案。后续重新等待/执行工具。
- 重试开始前清除上次尝试预览，避免不同尝试拼接。模型或协议失败、取消时沿现有Audit语义保留已显示内容并标明未交付；预览不写Thread，不承诺重开仍能看到。
- 只有Agent完整校验并按原顺序提交AssistantMessage、TurnCompleted，返回FinalAnswer后，才用权威正文原位替换为Delivered。已有完整前缀不得再次追加，不能出现双份回答。

这是流式展示必须有的真实性边界，并不开放模型进度说明或思考正文。若产品后续要求“任何出现过的字都必须已经保证是最终答案”，则缺乏终态分类信息的接入只能等待完整回复，需重新讨论该取舍。

高频正文不直接塞进现有无界Trace/工具队列。沿用一条观察接口，在TUI ChannelObserver内区分低频有序事实与正文预览：前者保持现有队列，后者合并成当前作用域的最新快照，仅保留未消费的最新版本。先处理作用域开始/失效/终态，再消费匹配的预览；结束前作终态屏障并清预览槽。合并丢弃的是旧绘制版本，不是最终权威正文。沿现有刷新节奏渲染，不每个token重画，接收不阻塞Agent等待UI确认。

## 等待状态与旧链路处置

RunActivity/RunPhase迁到活动组责任内，F3读取同一状态，不新建第二份“是否正在思考”布尔状态。推荐映射如下，文字仍可随实际效果调整：

| 事实 | 显示职责 |
| --- | --- |
| begin_turn但尚未发出模型请求 | 准备处理；不声称模型已采样 |
| ModelRequested / ModelRetryStarted且无正文候选 | 活动末尾“正在思考中” |
| 正文候选已出现 | 隐藏思考行，回答区域标生成中；短暂没有新chunk不重新猜测思考 |
| ToolStarted且仍有执行节点 | 由工具节点显示运行，不重复显示思考 |
| 最后工具结束但下一ModelRequested尚未发生 | 可显示正在处理结果；不能仅凭executing为空判定采样 |
| ModelRetryScheduled | 显示正在重试/等待重试的固定反馈 |
| CompactionStarted及其重试 | 保留整理上下文状态，摘要正文不展示 |
| 取消请求已发、终态未到 | 显示正在停止，终态由Agent确认 |
| 完成/失败/取消/恢复中断 | 清除临时等待，保留真实结果 |

旧链路的生产者：TuiState::new/with_preferences、begin_turn、observe(Trace)→RunActivity::observe、observe_cancellation、finish_turn。消费者：summary→shows_activity/activity_label→draw_status左侧；label→metadata_text(F3)；terminal→取消/终态保护。上述路径已静态核对到用户可触发的运行与查看行为，不能把它们整体当死代码。

| 处置对象 | 处理与继任者 |
| --- | --- |
| summary把所有运行阶段压成“正在思考” | 替换为活动组阶段映射 |
| draw_status输入上方的重复运行文字 | 删除该分支，活动组标题/尾部承接 |
| RunActivity真实阶段、重试计数、执行集合、terminal保护 | 保留并迁入活动owner，F3复用 |
| draw_status的模型/思考配置标签、配置notice、空闲命令反馈 | 保留，不整函数删除 |
| 旧统一“思考”快照断言 | 替换为新映射测试；保留取消、真实计数、终态保护测试 |

若实施发现新的消费者，先确定继任职责再删除；不以字符串搜索没有命中作为安全删除证明。

## 布局、展开与滚动

复用现有ConversationLayoutCache、消息revision和宽度失效机制；活动组按自身结构revision重建，仅受影响条目失效。不要把工具树拼成一大段Markdown，避免节点身份、点击和滚动绑定在易变行号上。

每个布局行附稳定位置和可选操作目标：条目ID、节点ID、字段/源偏移。鼠标命中与键盘选中共用该身份；折叠节点时锚点退回节点摘要，折叠整组时退回组标题；resize重新排版后恢复锚点。输入焦点仍支持现有PgUp/PgDn和Ctrl+Home/End。

组/节点保存自动默认与显式手动选择；阅读保护独立于滚动跟随。正常finish_turn(Ok)只在无手动保护、无阅读焦点且仍跟随底部时自动收组；若当时被保护就跳过，不在稍后偷偷补折叠。失败/取消默认保留简要节点，但用户已手动收起时保持选择，在摘要显示异常。回到最新位置只恢复跟随，不清除手动展开。

增加主对话活动焦点；鼠标标题切换、上下选择可见节点、左右展开收起、退出回输入框。F4已用于模型选择，不能照抄Codex的F4。具体无冲突入口键随现有输入映射确定，管理弹窗打开时维持其独占输入。无需新增全屏框架、独立记录页或虚拟化系统。

## 恢复与持久化

扩充ThreadDisplayEntry/RestoredConversationEntry的Turn作用域和真实边界，保留ThreadRecord已有Session/Turn/Step身份；把TurnStarted/Completed从被丢弃的信息变为显示投影输入。TUI消费Agent恢复视图构建同样的过程组，不按用户文字或相邻位置猜轮次。

不改JSONL schema，不保存折叠状态或正文增量。首版重开按持久终态设默认：成功组收起，失败/取消/中断组展开；节点详情默认收起。当前进程内保留手动选择，跨重启不承诺恢复。

历史仅能证明Call/Output和轮次终态，不能补造排队、开始、实际完成时间或恢复运行动画；结果未知明确标未知。工具结果按持久Call顺序呈现，不能把Output保存顺序称为执行完成顺序。

checkpoint、Session边界与未交付回答继续明确显示。Turn内压缩仍属于同一组：组内保留位于正确调用顺序的边界标记，收起时摘要仍提示有上下文边界；组外原有Session/Turn外checkpoint按原顺序保留。不能为一轮一组抹去当前模型上下文与历史可见内容的区别。

零工具轮次只显示真实等待和回答；结束后不保留无意义的可展开空工具列表。轮次身份和终态仍存在，恢复不受影响。

## 实施与验证入口

阶段划分、文件范围、验收场景与subagent分工统一维护在[渐进式实施计划](implementation-plan.md)。本文拥有技术边界与选择理由，不另维护重复阶段清单。实施时同步正式契约与能力证据；用户已授权进入实施，实际阶段与验证结果见项目STATUS和能力证据。

## 为什么不走其他路线

- 整组拼字符串：不能可靠承载独立节点身份、点击和折叠后的阅读锚点。
- UI直接消费SSE或自行调工具：会复制协议与生命周期所有权，破坏原提交边界。
- 直接启用SDK streamer：已有工具批次保真反例，用户已同意延期，不能当成无风险开关。
- 照搬Codex新全屏框架：现有Ratatui对话已能重绘、Markdown、滚动与恢复，缺口是显示模型和观察接缝，不是终端框架。
- 新建历史日志保存UI活动：已有Thread事实足够恢复；重复事实会制造一致性与迁移成本。

只有真实出现大历史性能问题、现有事件无法表达的新生命周期，或开始SDK流式专项时，才重开对应决定。其他复杂分组与计划系统不进入第一版。
