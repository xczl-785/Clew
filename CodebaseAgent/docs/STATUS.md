# Current Status

本文只管理当前动作、已确认方向、延期启动条件与近期关闭入口。稳定行为由主题契约拥有，当前能力和回归证据见[Capability Index](capabilities/README.md)，操作见[人工测试流程](model-service-testing.md)，历史过程见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `mimo-conversation-failure / fix-awaiting-user-retest` |
| Active | MiMo Token Plan 2.6 Flash开启思考失败；安全失败日志源码已补并静态复核，未编译/运行测试或替换程序 |
| Recommended action | role:null无更新修复源码完成并静态复核；用户构建后用MiMo Token Plan 2.6 Flash思考开启复测，再读安全日志确认；诊断暂保留 |
| Truth sources | [交互决定](proposals/conversation-experience/README.md)、[技术方案](proposals/conversation-experience/technical-design.md)、[渐进计划](proposals/conversation-experience/implementation-plan.md)；正式行为仍归INTERFACE_CONTRACT等现有所有者 |
| Open decision | 主要交互与技术范围已确认；整体流程已交付，SDK正文流后续切片现已获授权，具体接入方案正在分析。具体文案、键位和视觉按实际效果调整，不重新展开复杂分组。真实终端效果待交付后用户验收 |

## Active

第二次运行证据：安全日志code=sdk_delta_role_null_after_assistant，确认服务先给合法assistant后在增量带role:null。当前严格解析把无更新空值误判角色错误；修复为null与字段缺失同义，不覆盖已知角色，最终仍要求合法assistant。源码已实现并补本地SSE回归用例（未运行），fmt/diff及主Agent静态复核通过。禁止编译/测试/替换程序约束继续，诊断暂保留用于复现，尚未宣称实测修复。

首次证据：用户复现Token Plan 2.6 Flash思考开启，安全日志记录Response/InvalidResponse/ProviderResponseParse/sdk_response_role_is_not_assistant。该码目前覆盖增量role拒绝与最终聚合缺role，尚不能据此认定null或其他形态；继续细化安全诊断，不猜测放宽角色准入。

诊断增量：现有记录已提交推送b2129ae后，按用户要求增加固定接入失败日志。位置为std::env::temp_dir()/CodebaseAgent/diagnostics/model-failures.jsonl，每次采样失败按History/Request/Send/Response记录一次，仅精确白名单安全码、错误分类及有界事实，不写原始诊断/响应/密钥/思考；未知错误记unmapped_diagnostic，写失败不影响模型结果。源码静态复核及fmt/diff通过，测试只编写未运行。日志改动未提交，需使用新构建才生效。


SDK后续：genai 0.6.5公共流式聚合会丢同增量多工具调用且不暴露原始终态，不能直接切换。采用统一原始SSE采样，固定接入配置/策略兼容，普通返回以空观察器委托同一路；复用现有Chat/Responses解析器，明确区分Chat兼容/严格准入，保留工具/usage/History终态边界。推理HTTP由工程承接，genai保留仍被使用的转换类型，不维护双采样路径。不升级依赖或发第二次请求。源码已完成：旧genai Client/exec_chat生产调用移除，消息转换类型保留；请求映射保留原厂商特例，Chat严格模式拒绝畸形finish_reason，多工具增量完整聚合后准入。新增/迁移本地HTTP测试仅编写未运行；fmt和diff检查通过，主Agent及只读代理静态复核完成。未编译、未运行测试、未启动/替换程序，用户已授权本轮提交推送；不将源码完成称为接入已验证。

当前体验修复：展开组只在末尾显示运行状态，折叠组保留标题状态；思考尾行和执行中圆点约2.8秒灰白呼吸；箭头暗灰、动作柔白加粗、参数中灰、成功仅绿点、失败等异常保留文字。源码已完成：2.8秒灰白呼吸仅作用可见行绘制副本，焦点背景保留前景，补齐查找文件中文；主Agent静态核对刷新条件、span切分和锚点边界。fmt与diff检查通过，新增测试未运行。本轮不编译、不运行测试、不替换可执行文件、不提交推送；实际动画配色待构建后验收。

对话区域体验基线：P1–P5实施已结束；保持现有Agent生命周期、Call/Output提交和JSONL事实，所有接入先得到活动组，P3/P4再接Custom/SIWC正文预览。普通SDK保持完整响应。无提交推送或真实模型探针授权。阶段验证与主Agent复核完成后更新本处，不将尚未完成阶段标为交付。

P1/P2技术验证：TUI 161通过、3视觉导出忽略；观察/恢复/规模/崩溃/压缩相关集成23通过；离线全目标check无警告，fmt和diff检查通过。主Agent复核了工具详情发布、恢复投影、状态/折叠与锚点，发现的F6提示和鼠标padding问题已修复并补测。真实终端体验尚待用户验收。

P3/P4技术验证：三路本地HTTP在终态前验证正文可见；基础库94项、TUI167项通过（各随后补专项），内容生命周期最终8项、公共协议19项及1 doctest通过。轻量复核发现并关闭事件/快照并发顺序窗口和终态省略phase时commentary预览回流；三路HTTP已复跑通过。Off最终完整正文沿用既有投影，新增预览过滤不更改History语义。

P5技术交付：显式跳过3项环境受限测试后workspace 556通过、7忽略；渲染导出另行通过，完成示例已改为走真实finish_turn。fmt、workspace全目标check、库级严格Clippy通过；全目标严格Clippy仍有9项既有问题未扩大整理。环境受限项及证据归[CLI能力](capabilities/cli-views.md)。debug程序已构建，模拟渲染/日志在tmp/conversation-experience；真实终端手动体验未执行。不将离线技术完成标为用户体验验收通过。未提交、推送、读取真实凭据或调用云模型；本轮持续监控结束。

### 前一主题交付背景（不再作为当前动作）

2026-10-15第2项整理已完成：公共模块改名为`crates/responses-protocol`，一个Session记录流事实，Mode固定为ResponsesOff或Native，模式规则由枚举拥有，不引入自由开关、回调注册或第二套状态。原`model/responses.rs`删除独立ResponseTurn/PartialItem及一致性算法，只保留请求、HTTP/错误映射和Off领域投影；SDK完整原始JSON直接调用公共校验，不改传输方式。SIWC薄桥显式选择Native，原生准入、History、账号和工具执行保持原所有者。先固定Off允许省略增量ID、指定done字段比较及拒绝原生收尾/事件的场景；公共模式测试先红后绿。另发现普通Custom流接受completed同时携带失败细节的旧遗漏，以真实本地HTTP回归先复现返回工具批次，再统一成功终态校验，明确拒绝矛盾包；不把这一畸形输入收紧声称为完全无行为变化。公共核心15项、公开面compile-fail文档1项及完整workspace离线回归通过（6忽略），workspace严格库Clippy、协议库全目标严格Clippy、构建和层级静态核对通过。Pi许可完整迁移，冻结实验不改；本轮未读取真实凭据或调用模型；按用户要求交付本轮改动，不启动新的扩展切片。

2026-10-15结构整理：用户选择审查第1、3项，暂不合并原Responses路径。生产Session成为唯一原始流状态，移除并行Pi便利处理、partial快照、部分参数JSON修复和费用计算；保留原始正文/参数/phase/namespace/密文及usage。移除副处理前固定既有场景，发现并迁入done后不得added与完整终态类型检查；done-only、terminal-only和交错流均有回归。已完成项生命周期对所有item统一收紧，正常协议行为保持，不声称所有畸形输入的接受集不变。默认API仅Session/Error；按用户要求移除生产Pi兼容代码、开关、专用测试及partial-json许可副本，原始移植源码与对照结果只保留在独立实验，Pi来源记录和MIT通知继续保留。应用显式保留原有效JSON特性，避免可选编译改变既有表示。默认workspace完整离线回归通过（6忽略）；协议核心8项、默认公开面compile-fail文档1项通过；workspace严格库Clippy、独立库全目标全特性Clippy和构建通过。独立窄审无阻断，普通Responses、Agent、History和OAuth源码未改。旧接入用户验收基线见下文，本轮未调用真实模型。该切片已提交推送9757ee0；后续第2项结果见上文。

SIWC账号、目录、模型/工具和管理界面已完成生产接入，离线技术验收通过。采用用户确认的本地摘要方案：完整合法历史生成摘要、显式建立新模型上下文，在同一Agent Turn继续；旧事实及真实Output保留，远端压缩Deferred。用户已确认修复后实测通过，Agent未使用真实账号。

2026-10-14模型实测修正：用户登录成功，GPT-6.1-Sol/medium对“你好”失败。临时脱敏日志确认HTTP200，流已发送output_item.done，completed.status=completed但output=[]；生产复用的旧解析器误要求终态重复完整output。独立Rust模块原ResponseSession已支持此格式，问题属于生产适配遗漏。按用户决定正式提升responses/js_json核心为`crates/siwc-protocol`，调用原Reducer，新增严格native入口保留有序raw事实与一致性校验；未知/未完成/矛盾状态仍不能执行工具。旧Responses-Off解析器SIWC分支已删除，临时日志代码、文件与调试回归已清理。空终态真实本地HTTP工具循环、持久化与重开回归已先红后绿；nullable phase/空logprobs领域准入与queued元数据另有聚焦回归。完整workspace离线回归通过（6忽略），最后等价静态整理及queued补齐后协议库5项、SIWC26项通过；严格workspace库Clippy、独立库全目标Clippy和构建通过。用户随后确认修复后验证通过，完成本轮接入验收。

2026-10-14登录实测修正：用户截图显示浏览器未打开、授权准备失败与随机空连接。复现Rust默认公开discovery403，系统HTTP客户端通过已有分协议代理200；统一HTTP入口正确解析Windows手动代理后，Rust无需临时配置即200/JSON。授权、SDK/Custom模型、目录/能力与草稿测试采用同入口，标准环境代理及NO_PROXY优先，系统绕过仅作用于系统路由。本地服务直连保留，不硬编码端口、不修改系统设置。初次失败/取消的代数记录仍保留，但未经验证的attempt不再列为账号，编号标为连接编号；HTTP拒绝显示实际状态，不宣称整个授权服务宕机。

前次代理修复基线回归515通过、0失败、6忽略（lib87、bin280通过/6忽略）；最后等价静态整理后5项代理专项复跑通过，全目标check无警告，格式与差异检查通过，库及Responses严格Clippy通过，既有全目标8项问题未扩大修改。已构建`target/debug/codebase-agent.exe`。独立窄审收敛环境代理与系统绕过的来源边界；新增真实本地代理HTTP/CONNECT及绕过回归，授权公共请求实机200不代表真实OAuth或推理已验收。证据归[模型服务能力](capabilities/model-services.md)，用户步骤归[SIWC人工测试](model-service-testing.md#chatgpt账号siwc接入)。未读取真实账号凭据、登录或调用模型；此前S0a和接入基线回归归原始记录。

此前独立抽离/转换及结构整理已技术验收：174项冻结对照一致，默认库20项、fixtures31项；TypeScript184项通过。正式协议库直接提升已验证Responses/js_json核心，当时源码核对确认js_json一致、Responses仅新增take_events；当前基线只保留在独立移植实验，生产兼容入口已按用户要求移除；不从`.scratch`建立源码依赖，冻结实验不改。模块原认证/重试/实验驱动不进入生产，应用保留已确认的请求、OAuth身份/轮换和History/工具职责。正式入口见[协议库README](../crates/responses-protocol/README.md)，层级归ARCHITECTURE；实验结果仍归[行为基线](proposals/siwc-port-behavior.md)和[验证快照](../.scratch/siwc-port-lab/RESULTS.md)。此前S0a离线468通过/6忽略作为有序状态基础，当前回归以新交付结果为准。

普通OpenAI API接入fee026a、共享确认ef909d9及SIWC接入/代理修复f901fc1已推送master。此前GitHub邮箱验证403已不再阻止本次推送。普通API仍需用户自行填key实测；本轮SIWC不要求API key。不把离线技术通过视为真实账号或用户体验验收。

### 已确认方向与范围

- OpenAI API SDK、DeepSeek SDK、MiMo API SDK、MiMo Token Plan SDK和Custom并存，API/Token Plan端点及凭据独立；OpenAI固定Responses/Off，不恢复旧CLI/provider/env-file导入。
- `/models`及F4负责模型→思考→使用；`/configure`独立管理接入。文件与界面使用同一配置，缓存不是第二份设置。
- 自动发现按实际端点能力划分，不假设SDK必有完整资料，也不强制Custom全部手填；已配置、发现成功与实际测试成功分别判断。
- Chat思考按真实支持提供选项；当前覆盖DeepSeek/MiMo兼容方言。SIWC首版支持受限原生Responses思考状态；其他厂商签名/加密状态或预算仍按需独立选择，不隐式丢状态。
- 成功模型/思考与目录已跨重启记忆；启动按`--profile`→显式默认→最后有效工作模型，具体失效与回退见模型服务契约。
- 接入之外的满窗口质量、压缩保真及压缩阈值调优不作为本轮接入前置。模型显示与顶部单行布局已验收，不自动开启整页重设计。

此前采用单独实施代理、主Agent末尾轻量核对的分工，用户负责实际体验验收；后续保持轻量推进，项目安全与事实边界仍由契约约束。技术验证和用户整体验收不扩大特定云端样本的覆盖范围。

## Deferred

共享确认与普通OpenAI API SDK已实现；SIWC独立转换、模块整理及S0a已技术验收，生产接入已获用户验证通过。远端压缩延期；现有API接入的专项实测、其他按需扩展及长上下文/压缩质量/性能专题继续保留为候选。Deferred包含带启动条件的验证或扩展候选，不代表已承诺实施的任务队列；每次启动只推进一个明确主题。

- 远端原生压缩：用户选择延期，当前接入不探测或依赖`compaction_trigger`、`/responses/compact`及原生压缩窗口。启动条件为用户明确选择该扩展，或本地摘要在真实长任务暴露值得处理的质量/容量问题且所选提供商已有可核验通道依据；届时独立定义原生replacement窗口、checkpoint与恢复，不要求DeepSeek/MiMo等具备同一能力。

### 新增修改类工具时补齐活动界面（Deferred）

用户确认此前对话体验功能通过，后续新增文件修改等工具时，需要同步补充工具活动的名称、状态、摘要和详情展示，按实际工具语义设计，例如修改内容或差异的回看；不把当前只读工具展示视为未来写入工具的完整方案。启动条件为新增相应工具的实际任务，本轮只记录，不提前实现。MiMo对话故障解决后，再对本轮功能做一次回看。

### 模型接入生命周期与配置流程再盘点（Deferred）

用户要求后续统一盘点SDK、Custom及账号登录三类接入，覆盖接入、断连、重新连接、删除的完整流程。重点明确断连与删除各自的语义，以及对接入配置、关联模型profiles、默认/最近选择、凭据或登录态、缓存及备份的清理/保留规则，避免孤立引用或重新接入沿用异常旧数据。

同时梳理配置文件的组织、命名、字段说明和人工可读性，以及读取、解析、版本或引用异常的诊断与恢复流程。当前config.json中service-N/model-N等条目关系不直观，用户清理MiMo时难以判断需要删哪些条目，这是本专题的实际触发案例。启动后参考OpenCode等软件的当前设计，但先明确本工程的生命周期和状态归属，不直接照搬格式。

启动条件：用户以后明确安排此专题；本轮仅记录，不开展外部调研、配置格式迁移或生命周期改造。与下方跨协议切换问题相邻但不混同，后者涉及历史上下文兼容。

### 跨协议模型切换与错误说明（待修）

用户实测：在已有GPT/SIWC对话中切换DeepSeek，被历史兼容检查拒绝并回退原配置。现ReasoningOptions::validate_history拒绝携带Responses原生状态的历史交给Chat适配器；SessionFactory::assemble把具体原因合并为“思考历史不兼容或缺少必要reasoning”，用户难以分辨。此检查发生在新模型请求前，原Thread事实保留，当前可显式另开对话。

后续处理：先让错误提示明确区分Responses状态不可重放、思考方言不匹配、必要reasoning缺失；再按用户需求设计显式的跨协议上下文交接（通用文本或摘要），说明信息损失、保留原记录，不静默剥离状态或伪造续接。用户要求本轮只记问题，以后有时间再修；不纳入当前SDK流式源码切片。证据：src/model/reasoning.rs::ReasoningOptions::validate_history、src/model_runtime.rs::SessionFactory::assemble/ActiveModelSession::choose、src/tui/model_selector.rs::Page::Problem。

### 接入验证与按需扩展候选

| 性质 | 内容 | 当前边界与启动条件 | 预期可观察结果 |
| --- | --- | --- | --- |
| 现有接入的实测候选 | 真实API专项验证 | MiMo Token Plan已有思考工具/恢复短样本；DeepSeek目录/生成及MiMo API在当前SDK/发现路径的专项覆盖不完整。无需新增厂商；用户选择已有接入配置/端点、模型、调用量与测试范围后验证，旧路径样本不能代替新路径 | 记录目录、生成、工具与恢复的实际成功/失败及字段差异，不泄露凭据 |
| 按需能力扩展候选 | 扩展思考协议或厂商 | 当前DeepSeek/MiMo兼容Chat可用，SIWC支持受限原生加密状态；其他Responses服务、签名方言及独立预算按需扩展。仅在用户明确选择新增厂商或现有厂商的新协议/思考能力时定义切片 | 新接口状态能保存、恢复、回传后才开放选项，不因SDK枚举存在即宣称支持 |

最近使用排序、收藏属于可选体验增强，不是已批准未完成项。长上下文及压缩质量另属专题，当前不推进。旧方案与校准保留历史来源，不从其中的早期“未实现”推导最新待办。

### 其他实践候选（当前接入范围外）

以下条件保持有效，仅在相应症状出现或用户明确选择时启动，不能插入模型接入切片。

### 0004-D：同一 Call 的工具自动重试

当前四个只读工具尚无已确认、可复现且值得自动重试的临时故障场景。已有失败 Output 返回模型、由模型决定新 Call 的路径可用；`RepositoryError::Io(ErrorKind)` 在工具层被简化为 `Io`，只说明未来重试可能需要保留分类，不能作为现在实现重试的需求依据。此前提出的整个 Call 重试或局部续做均未被采纳为实现决定。

对照证据：本地 Codex `f3c3fe7` 的 `tools/registry.rs::handle_any_tool` 单次分发，`tools/parallel.rs::failure_response` 将普通非致命错误配回原 Call；`tools/orchestrator.rs` 的沙箱拒绝后重试属于专用权限机制。此次核对未发现通用工具自动重试或遍历断点恢复；结论不覆盖外部工具内部实现。

启动条件：出现可复现的临时工具故障，能够明确分类、确认上次执行已结束且可安全重复，并证明在同一 Call 内自动重试比交回模型处理更合适。届时再确定重试单位、次数、总期限、取消、尝试记录和唯一最终 Output，不将所有 I/O、执行结果不明或容量不足统一归为可重试。

### 架构治理证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 部分 I/O 推进失败验证 | 当前测试替身在 append 写入前失败；恢复测试已覆盖无换行尾部和完整坏记录，但未直接模拟 write/flush/sync 中途失败 | 更换 writer、同步策略或存储介质，真实运行出现写入损坏，或准备把 durability 作为独立质量门禁 |

### 后续功能触发

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 组合根收敛 | 正常与托管 TUI 两条装配路径目前尚未出现已知行为漂移 | 出现第二处必须跨入口保持一致的共享策略参数，或两条路径实际产生差异 |

### 0003 证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 真实 Provider 自动压缩端到端探针 | 确定性测试已覆盖完整控制流，真实 compactor 与 `--debug-compact` 已分别验收；尚缺一次可重复的真实闭环探针 | 更换模型或 profile、真实交互对闭环产生疑问，或学习者明确要求强化线上证据 |
| 系统化摘要质量评测 | 单一虚构样本已覆盖目标、决策、证据、待办、不确定性和失败信息；不足以证明复杂历史的长期保真 | 修改压缩 prompt、模型或 replacement 结构，或真实恢复暴露事实遗漏 |

### 0003 性能与诊断

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 超大历史 TUI 性能与虚拟化 | 500 Turn、5 Session、5 checkpoint 已验证正确性；没有证据表明当前需要分页或虚拟化 | 实际大 Thread 出现可感知卡顿，或学习者明确选择性能基准专题 |
| 恢复修复详情展示 | 时间线已区分 `Interrupted`、`CallOutcomeUnknown`、失败 Turn 和未交付消息；目前没有诊断不足证据 | 真实损坏 Thread 无法凭现有状态定位恢复动作 |

### 0003 交互与适配器增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 主动请求模型提前压缩 | 自动压缩和持久 checkpoint 已满足当前需求；候选指 TUI/Agent 中主动请求模型生成摘要的入口，已有 `thread compact --summary-file` 由操作者提供摘要。新入口仍需定义反馈、失败语义及与活动 Turn 的互斥边界 | 学习者确认存在主动提前压缩的真实工作流 |
| 精确 DeepSeek tokenizer | 当前 adapter 估算有意偏保守，真实 Provider usage 是 hybrid 计量锚点；不接受无法证明同构的“伪精确”实现 | 获得与服务端模型版本和 chat template 可验证匹配的官方资产，或保守估算造成不可接受的提前压缩 |

## Closed

| 阶段 | 关闭结论与证据 |
| --- | --- |
| 模型资料M4 | 用户授权提交推送；443通过/6忽略，无警告，独立审阅通过。字段隔离、部分接受与来源差异归MS-013；真实厂商验证仍是独立候选 |
| 模型资料M3 | 用户授权提交推送`97e5ce8`；433通过/6忽略，无警告，独立审阅通过。SDK显式刷新与成功时间、多服务任务版本推进归MS-012 |
| 模型资料M1/M2及SDK默认范围纠正 | 用户已理解外部依据，纠正后的范围已提交推送`042b9ea`；422通过/6忽略，无警告。稳定规则和证据归MS-011，已有设置不自动迁移 |
| 接入诊断E1/E2/E3 | 已提交推送`0d52213`、`c893ae0`；安全错误事实与typed配置反馈归MS-010，E3串行408通过/6忽略。关闭时共享确认草稿范围另行延期 |
| 模型弹窗呈现、即时交互与搜索字段 | 用户已转入Provider配置主题；独立提交`af9ac95`、`f6a522b`已推送。当前界面回归由cli-views及模型服务能力记录，不把此前技术通过视为新主题验收 |
| 模型接入、跨重启记忆与启动/布局 | 用户已验收，最后产品提交`7db041e`。当前能力见[模型服务能力](capabilities/model-services.md)，阶段与真实样本见[验收归档](archive/2026-10-10-model-access-closure.md) |
| 0005 | 实现与逻辑测试完成，整组用户验收通过；配置实现提交 `30ccc0a`，验收关闭提交 `bf1eaee`。证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md) |
| 0004 | 无界面验收完成；合并的 TUI 验收随 0005 通过，D 仍有条件延期。历史证据见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md)，联合验收结论见 0005 收束记录 |
| 0003 与架构治理 | 已完成学习复核和既定整改；历史范围、限制及证据入口见 [阶段关闭事实快照](archive/2026-09-28-closed-stage-facts.md) |

实验来源和后续顺序见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由学习者明确选择后进入 Active，不把 Deferred 当作自动执行队列。
