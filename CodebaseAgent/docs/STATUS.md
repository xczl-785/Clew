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
| State | `idle / practice-0005-closed` |
| Active | 无活动开发切片；0005 及合并的 0004 TUI 整组验收已获用户确认通过 |
| Recommended action | 新 thread 根据用户具体反馈开展工程交互优化，不自动续推主线 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 新 thread 的工程交互优化；具体问题尚未指定 |
| Exit condition | 0005 已完成；新的优化切片须先明确场景与预期行为 |
| Open decision | 本切片无新增阻塞决定；同步阻塞 I/O 不提供立即终止保证，强制进程隔离不在本次范围 |

## Active

无活动实现或待验收切片。0005 的整组验收已由用户确认通过，包含合并的 0004 TUI 验收；实现、逻辑测试与用户确认来源见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md)。

### 新 thread 接手边界

- 用户计划与新 thread 一起优化工程交互；具体问题尚未提出，不预设改动清单，不自动进入 Subagent 或其他主线实验。
- 接手时先获取具体交互场景及期望行为，再定位 [界面契约](INTERFACE_CONTRACT.md) 与 [CLI/TUI 能力](capabilities/cli-views.md)。若涉及调度、取消或恢复，继续按行为契约总入口定位其唯一规则。
- 调度参数属于应用内部机制，由启动目录 `config.json` 加载，不恢复为命令行开关；启动与配置操作由工程 README 说明。
- 延续验证分工：Agent 负责逻辑测试，用户负责最终手动验收；不主动调用真实 Provider 代替用户验收。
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
