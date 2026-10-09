# Current Status

## 文档职责与边界

本文是 CodebaseAgent **当前工作状态、唯一推荐动作、启动门禁与开放决定**的唯一入口，供学习者和接手 Agent 判断“现在是否应开工，以及应做什么”。

本文只保留三类主题：

- **Active**：已经明确启动、具备退出条件的单一当前切片；
- **Deferred**：现在不做、但有明确启动条件的候选；
- **Closed**：近期完成结论及其权威证据入口。

以下内容不属于本文：

- 长期目标、非目标与产品边界：见 [MISSION](MISSION.md)；
- 稳定行为语义：见 [BEHAVIOR_CONTRACT](BEHAVIOR_CONTRACT.md)；
- 模块责任与依赖方向：见 [ARCHITECTURE](ARCHITECTURE.md)；
- 未来实践主题与学习顺序：见 [PRACTICE_PLAN](PRACTICE_PLAN.md)；
- 当前已实现能力及回归影响面：见 [Capability Index](capabilities/README.md)；
- 已结束阶段的过程、详细验证和历史设计：见 [Archive](archive/README.md)。

状态变化时更新本文；实现细节不得以完成流水的形式持续堆积在这里。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `reasoning-controls / ready-for-user-test` |
| Active | DeepSeek/MiMo及明确声明的自定义Chat思考控制、状态续接、能力获取与界面 |
| Recommended action | 按人工测试流程开启Chat思考、读取DeepSeek档位并验证实际交互 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 界面与文件共用一份应用配置，保存/测试/使用/默认分离，更新与失败可恢复；最终返回DeepSeek/MiMo自定义试用 |
| Exit condition | 本轮技术验证与用户验收已完成；具体云端样本覆盖仍以人工测试记录为准 |
| Open decision | 用户已接受专项校准并授权落地；先覆盖SDK/自定义Chat，Responses加密/签名及其他厂商预算不在本轮开放，满窗口质量另行验证。现有用户设置保持关闭，不因服务默认开启而自动改变 |

## Active

用户随后授权落地[思考控制专项校准](proposals/reasoning-controls-calibration.md)。本轮按明确能力开放DeepSeek真实档位和MiMo启停，自定义Chat需明确映射与能力声明；按backend/端点/模型/协议获取元数据，缺失/失败不变成“不支持”。推理状态是助手响应的持久事实，先完成原子保存、回传、工具多轮与恢复，仍不向低敏感Trace输出正文。主推理/压缩/独立测试沿用冻结模型策略，不增加第二套配置所有者。Responses开启保持拒绝，直到其opaque状态独立实现；不启动满窗口质量或其他厂商接入。继续由子代理实施、主Agent轻量复核与文档收束，不提交推送。

2026-10-09，本轮全套测试349通过、5显式忽略、0失败（lib47、bin168、integration134）。MiMo Token Plan思考工具往返及同方言custom恢复通过，实际3次生成请求、9.07秒，用户配置字节不变，原凭据与会话未修改。DeepSeek测试未取得可用凭据，未发/models请求，来源保留官方声明；MiMo API与DeepSeek真实生成不在本轮证据中。fmt、all-targets Clippy（-D warnings）及build通过；本机debug程序更新于14:04，配置路径离线冒烟、文档链接与diff检查通过。技术实现完成，用户交互验收待进行。

2026-10-09，用户明确先调研思考开启、档位划分与获取，使用external-calibration。已核对DeepSeek/MiMo官方接口、SDK0.6.5、Claude/Gemini反例及OpenCode配置方式；结论与未知项归[思考控制专项校准](proposals/reasoning-controls-calibration.md)。DeepSeek声明可由模型元数据获取档位；MiMo当前Responses多种effort仅对应同一开启行为，不能伪造分档；SDK枚举不是能力发现结果。该调研阶段未调用用户模型API或改变源码/配置；其后用户已授权上方Active中的Chat实施，不再以调研阶段的关闭限制判断当前能力。

2026-10-09，用户确认本轮验证通过，授权提交并推送。SDK/自定义共存、MiMo API/Token Plan独立接入、接入方式首项与初始焦点调整验收关闭。后续仍在同一接入专题内优化，范围与当前缺口见[方案第12节](proposals/model-service-management.md)，本次只记录计划，不实现思考开启或其他新能力。用户整体验收不扩大此前逐项云端样本的技术证明范围。

2026-10-09，用户授权的SDK/自定义共存与切换技术实现完成，MiMo API与Token Plan按最新指令分开接入。四类backend共用配置、凭据、列表、独立测试与同Thread切换，主推理和压缩使用冻结ProductionModelConfig；genai保持0.6.5，SDK真实经厂商客户端并校验完整JSON，自定义保持原Chat/Responses路径。旧CLI/迁移不恢复，现有用户MiMo自定义配置及凭据未修改。本轮由实施subagent落地、主Agent轻量复核并同步文档。

SDK共存基线证据：`cargo test --locked --quiet`全套336通过、3显式忽略、0失败（lib39、bin163、integration134；忽略项为2个视觉导出及1个单独运行的真实云端样本）。fmt、all-targets Clippy `-D warnings`、build通过。随后按用户要求将接入方式移至表单首项并取得初始焦点，显示与Tab/↑↓/Pg导航共用顺序，F6保留基本字段焦点；相关TUI107通过、2视觉导出忽略，fmt与build通过，本机debug exe更新于2026-10-09 11:18。SDK确定性wire覆盖三类型、认证、终态、完整多工具、History身份及压缩；同Thread回切/失败恢复、基础表单类型选择和MiMo互换凭据保护通过。主Agent完成程序配置路径冒烟及文档链接/diff检查。

MiMo真实样本共约7个短请求：初始API端点不接受Token Plan凭据；改用原Token Plan端点后SDK工具及SDK→custom→SDK同Thread三个Session通过，用户配置字节不变；严格“全文等于391”的问答样本未满足预期，保留失败。API无适用凭据，不宣称真实验收；不再追加云请求。具体操作及证据归[人工测试流程](model-service-testing.md)，持续能力归[模型服务能力](capabilities/model-services.md)。以下2026-10-08记录为已提交管理基线。

2026-10-08，[模型服务管理目标方案](proposals/model-service-management.md)四切片技术实现完成，按用户指定由独立subagent实施、主Agent复核。用户已授权提交并推送本轮变更，随后自行进行真实API测试；实现验证未调用云端模型。配置/凭据事务、界面管理修复、文件接受与确认应用、同Thread失败回退及独立验证均已接线。当前能力与持续回归归[模型服务能力](capabilities/model-services.md)，实际操作归[人工测试流程](model-service-testing.md)。

最终证据：`cargo test --locked --quiet`全套327通过、2视觉导出忽略、0失败（lib36、bin157、integration134）；`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo build --locked`通过。独立验证覆盖本机真实SSE问答/工具、取消/期限、配置与凭据过期及迟到成功不接受；不绑定研究仓库或持久化Thread。主Agent完成配置路径exe冒烟、文档链接与diff检查。本机debug程序已更新于17:22，真实API效果和终端手感未代替用户验收。

按用户不需兼容的决定，旧provider/model/env-file参数、配置导入、DeepSeek包装/export及dotenv已删除；诊断能力由通用`model_token_calibration`和`model_compaction_quality`继承。新配置的备份恢复仍保留。模型循环、只读访问、历史事实、共享工具执行域与既有双协议边界未被管理功能接管；Responses仍只支持关闭思考。

上一专题双协议接入的技术证据如下，作为继承基线，不代表管理方案已实现。

阶段3结果：Responses协议显式贯穿入口、模型选择与主推理/压缩；完整completed output决定结果，增量矛盾、缺终态及不支持的推理状态失败。全套回归（lib39、bin119通过/1忽略及集成测试）、Clippy/fmt/build、独立只读复核通过。真实Strata Responses工具闭环completed；同一持久Thread在Chat→Responses→Chat间正确保留工具历史和测试标记。技术实现完成，尚未代替用户体验验收。

前两阶段已提交并推送：通用Chat接入`f0c8575`，空闲模型菜单及同Thread回切`a390594`。配置能力、容量与SDK缺陷修复见[模型服务能力](capabilities/model-services.md)；真实样本和各阶段证据见[人工测试流程](model-service-testing.md)。

用户已接受渐进方案并授权subagent实施、主Agent轻量复核及真实Strata接入测试。先通用Chat闭环，再模型选择体验，最后Responses；每阶段维护独立结果和验证，不改变核心循环、只读与历史事实边界。设计依据见[目标架构及工作量评估](proposals/model-service-integration.md)，人工操作和真实验证由[本地模型测试流程](model-service-testing.md)承接。用户负责体验与验收，Agent负责技术设计及验证。

0005 的整组验收已由用户确认通过，包含合并的 0004 TUI 验收；证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md)。UI独立任务的交付状态继续由其任务目录管理，不在本文复制。

### 新 thread 接手边界

- 用户已转入可配置模型服务专题并授权实现及真实本地联调；subagent是本次分工，不自动开展多Agent Harness功能或其他主线实验。
- 接手时先获取具体交互场景及期望行为，再定位 [界面契约](INTERFACE_CONTRACT.md) 与 [CLI/TUI 能力](capabilities/cli-views.md)。若涉及调度、取消或恢复，继续按行为契约总入口定位其唯一规则。
- 调度参数属于应用内部机制，不恢复为命令行开关；模型刷新不得重建工具执行域或改变调度参数的重启生效规则。旧来源不迁移，所有服务统一按新配置管理。
- Agent负责逻辑测试及本次已授权的Strata真实联调，用户负责最终人工验收；本地真实调用不替代确定性契约测试，也不默认授权调用其他云端模型。
- 已确认的并发顺序、取消后执行资源所有权、持久恢复与只读边界继续有效；交互优化不默认授权改变这些语义。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 接入功能细化与优化

Chat思考开启与状态续接已转入Active；其他接入细化仍延续现有SDK/自定义、配置与运行所有者，不另建接入系统。未启动项包括Responses思考、其他厂商预算、容量默认值与说明、添加/编辑/测试交互、模型身份与状态显示，以及满窗口质量验证。当前缺口与验收关注见[模型管理方案第12节](proposals/model-service-management.md)。下一轮用户给出具体接入场景或启动其中一项时，确定该项的可观察行为和验收后转入Active。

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
| 模型SDK/自定义共存及首项调整 | 2026-10-09用户确认验收通过；四类接入、MiMo认证边界、同Thread回切与接入首项完成。技术/真实样本见[模型服务能力](capabilities/model-services.md)与[人工测试流程](model-service-testing.md)；后续为同体系接入优化 |
| 0005 | 实现与逻辑测试完成，整组用户验收通过；配置实现提交 `30ccc0a`，验收关闭提交 `bf1eaee`。证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md) |
| 0004 | 无界面验收完成；合并的 TUI 验收随 0005 通过，D 仍有条件延期。历史证据见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md)，联合验收结论见 0005 收束记录 |
| 0003 与架构治理 | 已完成学习复核和既定整改；历史范围、限制及证据入口见 [阶段关闭事实快照](archive/2026-09-28-closed-stage-facts.md) |

实验来源和后续顺序见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由学习者明确选择后进入 Active，不把 Deferred 当作自动执行队列。
