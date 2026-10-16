# Current Status

本文拥有当前动作、开放决定和延期启动条件。稳定规则见[行为契约入口](BEHAVIOR_CONTRACT.md)，能力与证据见[Capability Index](capabilities/README.md)，历史见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `implemented / nullable tool deltas / awaiting experience feedback` |
| Active | 修复 Chat 工具调用流的 null 增量兼容，并核查其他模型影响 |
| Recommended action | 体验原会话工具调用场景；本次修复已验证，默认思考额外真实探针未完成，不扩大兼容性结论 |
| Truth sources | [模型服务契约](MODEL_SERVICE_CONTRACT.md)、[模型能力](capabilities/model-services.md) |
| Open decision | 无修复阻塞；MiMo 默认思考额外探针超过 120 秒观察预算，不能宣称该模式本轮实测通过 |

## Active

修复结果：可选工具增量 id/type/function/name/arguments 的 null 均不覆盖已有值，index 仍必须有效，SdkStrict 必须实际观察 type:function，最终身份/JSON/重复 ID 校验不变。新增离线回归先红后绿，模型定向 73/73，全工作区 **652 passed / 0 failed / 7 ignored**；rustfmt 与 diff --check 通过。关闭思考的真实 DeepSeek Flash 与 MiMo Flash Token Plan 各接受一个工具调用；无工具执行、无仓库正文发送。MiMo 默认思考额外探针在 120 秒观察预算后停止，结果未验证，不视为 null 修复失败或成功的证据。证据：`target/tool-delta-live-check.txt`、`target/tool-delta-mimo-default-check.txt`、`target/tool-delta-workspace-tests.txt`。临时探针源码已清理；用户已要求提交并推送本次 bug 修复。

2026-10-16：界面调整已推送 `a71039b`。用户随后报告 MiMo 第二问协议失败；日志定位 provider_response_parse，最小真实探针复现 `tool call id is not text`。字段类型探针确认 HTTP 200，首片工具 id/name 为字符串、后续参数片为 null。共享 Chat 流聚合把 null 当坏类型；10 月 15 日 `9a3d543` 将固定接入切到该流路径后暴露。DeepSeek、MiMo API、MiMo Token Plan 与 Custom Chat 共用此路径；Responses/账号接入不经过此拒绝分支。当前修复仅兼容可选增量缺省，保持最终身份、类型、参数和批次严格准入；不执行探针返回的工具，不记录凭据或原始响应正文。

2026-10-16：用户明确要求彻底移除左下角文本，而非保留通用操作回执区。U1–U3 已实施：运行反馈归现有过程区；会话重命名、删除、读取和恢复反馈归会话弹窗；配置详情归配置管理、文件页和 F3，发送阻断与输入错误归输入区域；成功结果由模型显示和会话列表变化体现。右侧模型保留，运行中选模限制贴该入口显示，不新增模态或改变 Esc 即时取消语义。不新增全局消息中心，日志保持独立。

按 U1/U2 完成后一次轻量复核推进；指出并修正换模型成功后的过期输入错误、长错误全文入口。U3 移除 status/initial_status、文案前缀控制与左侧绘制；F3直接读取 RunActivity，长输入提示可进入 F3 完整阅读，会话读取错误与操作告警合并保留。新增 scoped_feedback_* 11/11；最终 TUI **194 passed / 0 failed / 4 ignored**；全工作区 `cargo test --workspace --no-fail-fast` **650 passed / 0 failed / 7 ignored**，退出码 0。本地输出 `target/ui-feedback-final-tui.txt`、`target/ui-feedback-workspace-tests.txt`。已执行 cargo fmt 并撤除无关格式变化，diff --check 通过。未调用真实模型，真实终端体验待用户反馈；用户随后要求提交并推送本轮修改；第二轮模型请求协议失败另行排查，查明原因后先说明，不直接修复。

2026-10-16：用户授权 subagent 实施，每 2–3 个切片由主代理轻量复核一次。已按 L0–L2、L3–L5 两批完成实施与复核，未宣称用户已验收。第一批指出短暂多进程锁竞争不应永久停用日志或触发磁盘失败退避，已改为有界重试并验证；第二批指出 WARN/ERROR 过滤不应丢弃身份 span，已将安全身份采集与事件级别过滤分开并验证。

已实现：LocalDataRoot 集中平台根和目录派生，保留显式配置与 SIWC 身份；tracing/subscriber 安全字段层、有界后台、大小/UTC日轮转、共享总量保护及活跃文件锁；Agent/请求尝试/工具实际退出与迟到/压缩/持久化/恢复/配置/认证/目录/模型切换/会话操作关键边界接线。嵌套操作保留父 ID，后台保留原身份，轮询无变化不逐次打印。logs 只读查询最近 20 次已完成运行健康；正常退出摘要不受业务过滤影响。日志与左下角独立，无数据迁移，无真实模型调用。

日志体系已作为 `54d363e` 推送。随后按用户要求单独纠正旧 Responses 测试：稳定 instructions 保持独立，压缩摘要按现有投影位于 input 首条 developer 消息，完整断言后续用户消息和 Call/Output 顺序及内容；未修改生产代码。Responses 定向 10/10 通过；随后 `cargo test --workspace --no-fail-fast`：**639 passed / 0 failed / 7 ignored**，退出码 0。完整本地输出为 `target/test-correction-result.txt`。

先前日志交付时为 638 passed / 1 failed / 7 ignored；该唯一失败已在未改 HEAD `89b305cfd5cdc93f4db8a085d5d224b6a3159440` 隔离副本复现，旧证据保留于 `target/logging-final-test.txt` 和 `target/logging-baseline-result.md`，不代表当前仍失败。

其中日志 24、数据根 3、会话目录 9、新日志 CLI 5、原 CLI 11、核心日志集成 1 均通过；bin 315 passed / 7 ignored。本批曾增加无效绑定时的额外 stderr 提示导致 3 个原 CLI 断言失败，已修正并在最终全库通过。既有 TUI 测试缺失 import 已限定补齐。cargo fmt 与 diff --check 已完成，恢复了无关 model_selector.rs 的纯格式化。合成 INFO 100 条约 16.7KB、DEBUG 200 条约 33.5KB，后台完成约 20–45ms，队列载荷上限约 16MiB；不代表真实模型吞吐或业务延迟承诺。

剩余边界：logs 不提供另一活动 TUI 的在线监控；异常退出/底层 I/O 长时间未返回可能缺尾部与健康摘要；真实文件写失败恢复已覆盖，未模拟磁盘部分写入后掉电。每次追加在后台扫描目录，大量小文件有 I/O 成本。其他平台路径策略有单测，实际进程与文件锁验证在 Windows。覆盖地图与变更影响见[日志能力](capabilities/local-diagnostics.md)。

## Deferred


共享确认与普通OpenAI API SDK已实现；SIWC独立转换、模块整理及S0a已技术验收，生产接入已获用户验证通过。远端压缩延期；现有API接入的专项实测、其他按需扩展及长上下文/压缩质量/性能专题继续保留为候选。Deferred包含带启动条件的验证或扩展候选，不代表已承诺实施的任务队列；每次启动只推进一个明确主题。

### 模型自动生成会话标题（Deferred）

背景：当前默认标题取首条非空用户消息；如果首句只是“你好”或泛泛开场，标题不能准确概括后续主题，影响辨识和查找。用户明确要求模型生成标题延期，本地默认标题、用户消息搜索及手动重命名已实现并获用户验收。

启动时再调研生成时机、输入范围、模型与费用、异步失败和重试、标题更新规则、持久位置，以及与手动标题的优先级。标题生成属于显示元数据，不应改写对话事实、触发工具或阻塞正常对话；无模型/离线/生成失败时保留本地标题。启动条件为用户明确安排本专题，不自动调用模型生成标题。

### 远端原生压缩（Deferred）

用户选择延期，当前接入不探测或依赖`compaction_trigger`、`/responses/compact`及原生压缩窗口。启动条件为用户明确选择该扩展，或本地摘要在真实长任务暴露值得处理的质量/容量问题且所选提供商已有可核验通道依据；届时独立定义原生replacement窗口、checkpoint与恢复，不要求DeepSeek/MiMo等具备同一能力。

### 新增修改类工具时补齐活动界面（Deferred）

用户确认此前对话体验功能通过，后续新增文件修改等工具时，需要同步补充工具活动的名称、状态、摘要和详情展示，按实际工具语义设计，例如修改内容或差异的回看；不把当前只读工具展示视为未来写入工具的完整方案。启动条件为新增相应工具的实际任务，本轮只记录，不提前实现。既有活动显示基线见[界面能力](capabilities/cli-views.md)。

### 模型接入生命周期与配置流程再盘点（Deferred）

用户要求后续统一盘点SDK、Custom及账号登录三类接入，覆盖接入、断连、重新连接、删除的完整流程。重点明确断连与删除各自的语义，以及对接入配置、关联模型profiles、默认/最近选择、凭据或登录态、缓存及备份的清理/保留规则，避免孤立引用或重新接入沿用异常旧数据。

需覆盖共享接入引用、当前模型被移除、重连、写入失败和重启；保留既有备份恢复承诺，防止断连后的迟到异步结果重新激活失效接入。配置组织调整应在身份与清理语义确定之后开展。

同时梳理配置文件的组织、命名、字段说明和人工可读性，以及读取、解析、版本或引用异常的诊断与恢复流程。当前config.json中service-N/model-N等条目关系不直观，用户清理MiMo时难以判断需要删哪些条目，这是本专题的实际触发案例。启动后参考OpenCode等软件的当前设计，但先明确本工程的生命周期和状态归属，不直接照搬格式。

启动条件：用户以后明确安排此专题；本轮仅记录，不开展外部调研、配置格式迁移或生命周期改造。与已完成的跨协议历史投影分属不同专题。

### 接入验证与按需扩展候选

| 性质 | 内容 | 当前边界与启动条件 | 预期可观察结果 |
| --- | --- | --- | --- |
| 现有接入的实测候选 | 真实API专项验证 | MiMo Token Plan已有思考工具/恢复短样本；DeepSeek目录/生成及MiMo API在当前SDK/发现路径的专项覆盖不完整。无需新增厂商；用户选择已有接入配置/端点、模型、调用量与测试范围后验证，旧路径样本不能代替新路径 | 记录目录、生成、工具与恢复的实际成功/失败及字段差异，不泄露凭据 |
| 按需能力扩展候选 | 扩展思考协议或厂商 | 当前DeepSeek/MiMo兼容Chat可用，SIWC支持受限原生加密状态；其他Responses服务、签名方言及独立预算按需扩展。仅在用户明确选择新增厂商或现有厂商的新协议/思考能力时定义切片 | 新接口状态能保存、恢复、回传后才开放选项，不因SDK枚举存在即宣称支持 |

独立详细记录页仍是体验调研中未采纳的推荐；出现整段记录浏览需求时再由用户决定，见[历史专题](archive/conversation-experience/README.md)。最近使用排序、收藏属于可选体验增强，不是已批准未完成项。长上下文及压缩质量另属专题，当前不推进。旧方案与校准保留历史来源，不从其中的早期“未实现”推导最新待办。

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

| 范围 | 结论与来源 |
| --- | --- |
| 模型续接、SIWC兼容及会话体验 | 已完成并获用户反馈验收；包含Ctrl+R手动重命名。提交与验证边界见[近期收束记录](archive/2026-10-16-conversation-and-model-closure.md)，不将手动验收扩大为全部新增测试已运行 |
| 模型接入及资料增强 | 已完成阶段的证据见[接入验收](archive/2026-10-10-model-access-closure.md)及[近期收束记录](archive/2026-10-16-conversation-and-model-closure.md) |
| 0003–0005及架构治理 | 关闭结论分别见[阶段快照](archive/2026-09-28-closed-stage-facts.md)、[0004](archive/2026-09-28-practice-0004-closure.md)、[0005](archive/2026-09-29-practice-0005-closure.md) |

实验来源见[PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由用户明确选择后进入Active。
