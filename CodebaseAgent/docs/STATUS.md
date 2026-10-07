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
| State | `model-service / stage-2-delivered-stage-3-ready` |
| Active | 通用Chat已交付；空闲模型菜单与回切已实现验证；下一切片开放并验证Responses配置 |
| Recommended action | 提交阶段2后接入Responses profile及真实工具闭环，完成最终人工流程与交付 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 可配置本地/云端模型，保留DeepSeek，分离服务、协议与模型参数 |
| Exit condition | 分阶段实现与逻辑/真实本地验证完成，完整人工测试流程可执行；用户验收实际效果 |
| Open decision | Strata健康检查已确认262144窗口及无密钥校验；实际工具协议兼容待联调。除本地服务外的模型真实调用须有明确测试范围 |

## Active

阶段2结果：/models、/model、F4菜单完成，活动Turn拒绝、当前项no-op、缺认证保留选择、blank不建Thread；回切保留同Thread旧事实，新Session继续共享工具runtime，UI快照保留草稿与阅读、身份计量采用新实例。bin118通过/1忽略、回切持久测试与独立宽窄短窗复核通过，Clippy/fmt通过。详情名称与重复legacy项已收紧，人工流程已补步骤。

阶段1结果：服务/profile配置、无认证Chat、共享装配、主模型/压缩同配置、模型身份F3投影已实现。lib34项、bin111项、全部集成及后续CLI兼容回归通过，Clippy/fmt通过。真实Strata应用trace完成5次模型请求、4批/6个工具调用及结果提交，包含两批各2个调用，终态completed；容量253952输入/200000压缩阈值与262144窗口/8192预留一致。SDK同帧多调用丢失已复现并用私有Chat wire修复；公开DeepSeek兼容wrapper保留原路径，应用全部使用ConfiguredModel。真实质量/满窗口和人工TUI验收仍分别记录，不把通路通过当质量保证。

用户已接受渐进方案并授权subagent实施、主Agent轻量复核及真实Strata接入测试。先通用Chat闭环，再模型选择体验，最后Responses；每阶段维护独立结果和验证，不改变核心循环、只读与历史事实边界。设计依据见[目标架构及工作量评估](proposals/model-service-integration.md)，人工操作和真实验证由[本地模型测试流程](model-service-testing.md)承接。用户负责体验与验收，Agent负责技术设计及验证。

0005 的整组验收已由用户确认通过，包含合并的 0004 TUI 验收；证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md)。UI独立任务的交付状态继续由其任务目录管理，不在本文复制。

### 新 thread 接手边界

- 用户已转入可配置模型服务专题并授权实现及真实本地联调；subagent是本次分工，不自动开展多Agent Harness功能或其他主线实验。
- 接手时先获取具体交互场景及期望行为，再定位 [界面契约](INTERFACE_CONTRACT.md) 与 [CLI/TUI 能力](capabilities/cli-views.md)。若涉及调度、取消或恢复，继续按行为契约总入口定位其唯一规则。
- 调度参数属于应用内部机制，由启动目录 `config.json` 加载，不恢复为命令行开关；启动与配置操作由工程 README 说明。
- Agent负责逻辑测试及本次已授权的Strata真实联调，用户负责最终人工验收；本地真实调用不替代确定性契约测试，也不默认授权调用其他云端模型。
- 已确认的并发顺序、取消后执行资源所有权、持久恢复与只读边界继续有效；交互优化不默认授权改变这些语义。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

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
| 0005 | 实现与逻辑测试完成，整组用户验收通过；配置实现提交 `30ccc0a`，验收关闭提交 `bf1eaee`。证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md) |
| 0004 | 无界面验收完成；合并的 TUI 验收随 0005 通过，D 仍有条件延期。历史证据见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md)，联合验收结论见 0005 收束记录 |
| 0003 与架构治理 | 已完成学习复核和既定整改；历史范围、限制及证据入口见 [阶段关闭事实快照](archive/2026-09-28-closed-stage-facts.md) |

实验来源和后续顺序见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由学习者明确选择后进入 Active，不把 Deferred 当作自动执行队列。
