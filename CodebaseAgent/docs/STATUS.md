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
| State | `active / practice-0005-m1` |
| Active | 0005-M1：调度实现已有回归；学习复核发现执行生命周期与容量作用域缺口，尚不收口 |
| Recommended action | 先明确一次性工具取消的结束保证、遗留任务所有者及跨会话容量边界，再修正与验证；不直接进入 M2 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 0005-M2 能力门禁专项验收，随后 M3 持久恢复、观察面与联合 TUI 验收 |
| Exit condition | gate 证明真实重叠、补位、上限、乱序完成/有序历史及取消部分完成；串行回归通过；学习者能解释结果槽与提交边界 |
| Open decision | 取消后的实际工作如何受监督并完成清理；实际容量是否跨 Agent/会话共享；同步阻塞 I/O 的取消保证。当前实现不能代表这些语义已经充分确认 |

## Active

### M1 复核发现：执行生命周期需重新审视

学习者明确质疑当前取消语义与 Codex OneShot/Interactive 的差异。本轮仅静态核对并记录问题，尚未改变运行时代码或采用新的控制方案。

- 当前正常路径为启动工作线程并在 Agent 内部 await 一次性结果通道；不向模型返回任务句柄，也没有后续轮询工具。取消令牌确实传入工具，工具在检查点协作退出；同步 fs::read/read_dir 等底层操作不能因此承诺立即停止。
- 取消收尾丢弃结果接收端，ToolRunner 没有保存 JoinHandle 或逐任务清理记录。遗留工作仅通过自己持有的许可继续占用旧计数，迟到结果被丢弃；这证明结果隔离与局部容量约束，不等于完整执行监督。
- 静态可见的作用域缺口：ToolRunner 在每个 Agent 构造时重新创建；托管 TUI 的 /new 或会话切换销毁旧 Agent 并创建新 Agent。若旧工作仍未结束，它不计入新 Runner 的容量。现有容量测试只覆盖同一个 Agent 的多个 Turn，不能据此宣称跨会话总工作量有界。
- 学习者把并发上限理解为包含旧工作的总上限；当前 max_parallel_tool_calls 仅约束本批次，实际容量为 max(2, N)。两种含义需要明确，不把当前兼容策略当成已经复核的业务要求。

证据：`src/tools/mod.rs::ToolRunner::start`、`src/agent/tool_batch.rs::run_tool_batch`、`src/repository/mod.rs::read_text`、`src/main.rs::run_managed_tui`、`src/tui.rs::run`。后续应先处理一次性工具的取消与资源所有权，不以新增模型可见后台任务句柄代替该问题。

### 已完成实现与验证范围

学习者已在本对话表达并复核取消当前 Turn、保留真实结果、区分运行中和未启动调用、有序提交及取消后不再采样的语义，并要求继续。M0 已据此形成契约和预期失败证据，当前推进 M1。范围为现有四个只读工具的并行调度；不增加业务工具、工具自动重试或 Subagent。0004-E 已并入既有验收，0004-D 仍有条件延期。

M0 场景与写回计划见 [实践计划](PRACTICE_PLAN.md#0005-m0-契约准备)。新测试初次运行时，串行 gate 基线通过，三个并行场景因 UnsupportedParallelToolCallLimit 预期失败；该失败只证明配置尚未放开，不冒充调度路径已经验证。既有离线回归（排除新增预期失败及 Windows 符号链接权限用例）通过。

M1 复用独立 ToolJob，以 Agent 私有阶段收集并提交结果。底层实际容量采用 max(2, 配置并发上限)，遗留工作持续占用容量；批次上限仍单独约束当前调用。上限 1 保留逐项提交，较大上限整批收集后按序提交；崩溃仅恢复已持久事实。最小能力声明随 M1 引入，未声明默认 Exclusive，避免自动并行不明工具；完整能力门禁矩阵留在 M2。CLI/TUI 默认上限暂保持 1，后续 M3 装配与观察面验收再处理。

M1 验证（2026-09-28）：

- `cargo test --offline --test parallel_tool_scheduling`：6 项通过，覆盖真实重叠、补位、普通失败、完成/历史顺序、取消前后补位、上限 1/2/3 及基本独占队首；测试以 gate 控制顺序，10 秒仅为死锁看门狗。
- `cargo test --offline --lib tools::runner_tests`：4 项通过，覆盖本地能力声明、实际许可释放与遗留工作双向互斥。
- `cargo test --offline -- --skip allows_internal_symlinks_and_rejects_external_symlinks`：离线回归通过；未将跳过的 Windows 符号链接权限用例标为通过。
- `cargo fmt --check`、`git diff --check` 通过；未调用真实 Provider 或执行 TUI 手动验收。

证据入口：`src/agent/tool_batch.rs`、`tests/parallel_tool_scheduling.rs`，已实现能力见 [agent-runtime](capabilities/agent-runtime.md#ar-009-tool-batches-have-bounded-concurrency-and-ordered-history)。M2 还需补齐同名/异名调用和注册能力组合矩阵；M3 还需并行批次持久化/恢复、完整等待/准入观察事件及用户界面联合验收，不能以串行回归替代这些证据。

重新开始工作时，只激活一个主题，并在实现前补齐：

1. 代表性正常、失败和边界场景；
2. 可观察的退出条件；
3. 对应稳定事实来源和预计写回位置；
4. 必要的对抗性审查结论。

未满足以上条件的想法只能进入 Deferred，不得以“顺手优化”绕过启动门禁。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 0004 TUI 手动验收：随 0005 联合执行

学习者明确决定本轮暂不执行 TUI 手动测试，待 0005 一起验收。0004 的无界面验收与关闭结论保留，不将手动测试标为通过，也不以它作为 0005 开始前的门禁。

启动条件已满足：0005 已明确启动，本项已纳入其联合验收计划；在 0005 实现就绪后的 TUI 走查中由学习者执行，当前仍未验收。

验收范围：正常提问；模型等待及工具执行附近按 `Esc` 取消；重复取消；已完成结果保留且无迟到回答或重复 Output；取消后新问题正常运行；恢复已取消会话不重放旧任务；运行中 `Ctrl+C` 退出后按中断恢复。与 0005 并行工具的部分完成场景合并观察，精确竞争边界仍以确定性测试为证，不要求手工抢时机。压缩展示可按需要附加走查，不新增真实 Provider 压缩探针门禁。

退出条件：学习者反馈联合走查结果，发现的问题修正并复验；将结果写入 0005 验收记录后关闭本项。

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
| 0004 | 无界面验收完成；D 有条件延期，E 并入验收。TUI 手动验收延期至 0005 联合执行，见上方 Deferred。证据见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md) |
| 0003 与架构治理 | 已完成学习复核和既定整改；历史范围、限制及证据入口见 [阶段关闭事实快照](archive/2026-09-28-closed-stage-facts.md) |

实验来源和后续顺序见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由学习者明确选择后进入 Active，不把 Deferred 当作自动执行队列。
