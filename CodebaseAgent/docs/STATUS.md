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
| Recommended action | 本轮整理文档交接；新 thread 根据用户具体反馈开展工程交互优化，不自动续推主线 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 新 thread 的工程交互优化；具体问题尚未指定 |
| Exit condition | 0005 已完成；新的优化切片须先明确场景与预期行为 |
| Open decision | 本切片无新增阻塞决定；同步阻塞 I/O 不提供立即终止保证，强制进程隔离不在本次范围 |

## Active

### 生产并发配置与测试交接

学习者已授权默认并行调整，并明确调度属于 application 内部机制，应从配置文件加载，不以命令行开关暴露。最终验收由学习者自行负责，Agent 仅负责逻辑测试。M3B 已提交推送为 `5ca34e1`，配置变更已提交推送为 `30ccc0a`。

- CLI、显式/托管 TUI、恢复入口统一在启动时读取当前目录 `config.json`。`tools.parallel_limit` 默认 2，1 保留串行；`tools.execution_capacity` 默认 max(2, N)，必须为正整数且不小于 N。移除原调度 CLI 开关。
- `AppConfig` 属于应用层；核心 Agent 不依赖配置文件。托管 TUI 在会话循环外创建一次执行域，新建/切换会话继续共享它。配置不从目标仓库搜索，不写入 Thread，不热加载；更改后重启生效。
- 对抗审查覆盖文件缺失、读取失败、格式错误、未知字段、零/负数/非整数/溢出和容量冲突；缺文件用默认，其余错误明确失败。已提供 `config.example.json` 和本地 Git 忽略的 `config.json`。
- 2026-09-29：`cargo test --offline --bin codebase-agent --test parallel_tool_scheduling --test tool_execution_lifecycle --test cli_views` 共 59 项通过；覆盖文件加载、配置校验、启动前拒绝、旧 CLI 开关移除、运行时及 trace 装配。格式、差异检查通过。没有调用真实 Provider 或执行手动终端验收。

2026-09-29 用户验证反馈：学习者将配置值改为 0，通过 `cargo cba tests\fixtures\repositories\rust-sample` 启动，程序报告 `invalid application config config.json: tools.parallel_limit and tools.execution_capacity must be positive integers`，以退出码 1 结束，随后确认“验证通过”。记录为无效配置启动拒绝的手动验收通过；Cargo 的进程退出提示不是编译失败。

学习者随后明确澄清“验证通过”指整组验收通过，而非仅配置为 0 的案例。以此关闭 0005 及合并的 0004 TUI 验收；此前对反馈范围的窄化解释已撤销。手动验收结论来源于用户反馈，精确并发竞争及恢复窗口仍以既有确定性逻辑测试为证，不声称用户逐项手动复现这些窗口。后续新 thread 处理工程交互优化，与主线独立，不自动进入 Subagent。

### M3B 当前切片

按用户要求，M2/M3A 已于 2026-09-29 提交并推送为 `5cb7f9a`，随后进入本切片。

观察语义沿用既定调度：`ToolQueued` 表达进入批次队列，`ToolAdmitted` 表达执行层已接纳，不将二者解释为 OS 调度时刻或持久提交。每个 Step 只有一个批次，复用现有作用域，不增加重复 batch ID。入队携带能力、1-based 位置、批次上限和执行容量，准入携带本批次在途数；迟到清理仍由执行域独立负责。对抗审查重点是取消/拒绝不能误报准入、在途数不能冒充实际线程数、ToolFinished 不能冒充耐久结果。

新断言首先因缺少 ToolQueued/ToolAdmitted 事件失败；补齐事件发布和 CLI/TUI 投影后，定向调度、串行事件序列和界面回归通过。本切片已提交推送为 `5ca34e1`；当前生产配置和验收分工见上节。

2026-09-29 验证：`cargo test --offline -- --skip allows_internal_symlinks_and_rejects_external_symlinks` 通过；Windows 符号链接权限用例未计为通过。`cargo fmt --check`、`git diff --check` 通过。CLI JSON 回归明确校验入队能力、两个容量字段、批次位置、Step 及准入计数，并保持敏感内容隔离；并行 gate 回归证明准入计数不越限，取消/拒绝无虚假准入。未调用真实 Provider。

### M3A 当前切片

2026-09-29 学习者认可 Exclusive 队首规则，经本地 Codex 对照后同意保留严格输入顺序并继续。M2 学习复核完成，与 M3A 验收一起提交推送为 `5cb7f9a`。

本轮先完成持久恢复证据，沿用已确认契约，不修改调度策略。正常路径验证并行取消后按序落盘和新 Session 恢复；中断路径验证 B 虽已完成但未落盘时仍恢复为未知；失败路径验证有序 Output 前缀写入后发生错误，Session 停止且后缀恢复为未知。对抗审查重点是不能把 ToolFinished/内存结果当作持久事实，也不能把协作取消模拟成崩溃。观察事件扩展、生产并发配置与联合 TUI 验收作为后续 M3 切片。

M3A 验证（2026-09-29）：

- `parallel_cancellation_persists_real_results_and_recovers_without_replay`：A/B 真正重叠，B 完成后取消；新 Session 保留 A 中断、B 真实结果、C 未启动取消的有序 Output，继续提问不重放工具，重复打开无修复。
- `losing_parallel_agent_memory_recovers_even_completed_b_as_unknown`：确认 B 已被接收、C 已补位且日志仍无 Output 后，直接丢弃持有 Agent 的异步任务。A/B/C 均恢复为未知，恢复不采样，重复修复不改变日志。此为内存丢失模型，不是实际 OS 强杀或断电实验。
- `parallel_output_write_failure_preserves_only_the_durable_prefix`：分别在 A、A/B Output 落盘后注入写入失败。所有工具已执行，但仅真实前缀保留，后缀恢复为未知；原 Session fail-stop，恢复幂等。
- 并行调度文件 11 项、前缀写入失败单元测试 1 项、既有持久/崩溃恢复与取消回归 28 项通过；格式与差异检查通过。新增用例验证既有行为，没有修改产品逻辑，不声称经历了产品缺陷的红到绿修复。

M2/M3A 已提交推送为 `5cb7f9a`。TUI 手动验收仍未执行；不将整个 M3 或 0005 标记完成。

### M2 当前切片

生命周期补充已在 `8929bae` 提交并推送。按学习者要求进入 M2，沿用既定 Shared/Exclusive 和输入顺序准入契约，本轮先补验收，不增加新的调度策略。

- 正常：两个显式 Shared 调用可重叠，工具同名或异名都如此。
- 默认与边界：未声明能力默认 Exclusive，同名或异名都不能重叠；未知名称沿用默认能力，由工具注册表报告 UnknownTool。
- 公平性：A、B 为 Shared，C 为 Exclusive，D、E 为 Shared。B 完成后必须等 A，不能因有空位先启动 D；C 完成后 D、E 才可同时启动。
- 对抗审查：工具名称不是资源隔离证明；同名互斥和异名并行的推断都错误。仅看最终输出不能证明门禁，测试须用独立调用闸门与准入时活动计数约束执行。
- 写回位置：测试为 `tests/parallel_tool_scheduling.rs`，行为与能力事实沿用 BEHAVIOR_CONTRACT 和 AR-009；本文件只维护进度与复核。

M2 验证（2026-09-28）：

- `registered_capabilities_control_same_and_different_tool_names` 覆盖同名/异名 × 显式 Shared/未声明默认 Exclusive 四种组合，通过注册规格的默认查询路径验证。Shared 必须在任何闸门释放前启动两项；Exclusive 在 prepare 准入点断言前项已退出。
- `exclusive_barrier_waits_for_both_shared_calls_then_reopens_parallel_admission` 验证 A、B → C → D、E，完成顺序 B、A、C、E、D，但 History 及下一次模型请求仍按 A、B、C、D、E。C 成功和普通失败两种结果均覆盖；准入断言阻止越过前置调用，不靠短暂等待推断没有执行。
- `cancellation_skips_a_waiting_exclusive_and_every_call_behind_it` 验证 B 完成时取消：A 中断未确认、B 保留、C/D/E 未启动取消，且没有下一次采样。
- 并行调度测试文件 9 项、执行层单元测试 6 项、未知工具拒绝专项 1 项均通过；`cargo fmt --check`、`git diff --check` 通过。本轮只增加验收和证据，未修改产品调度代码，未重复全量回归或调用真实 Provider。

M2 已完成学习复核。Codex 对照区分了锁申请顺序与 Call 输入顺序；本工程继续显式按输入顺序准入，不因外部实现采用读写锁而更换设计。后续进度以 M3A 为准。

### M1 复核补充：执行生命周期

学习者已理解问题并要求先提交推送现状、补齐生命周期缺口后再次推送，再进入 M2。原实现检查点为 `99ff695`，已推送。

- 当前正常路径为启动工作线程并在 Agent 内部 await 一次性结果通道；不向模型返回任务句柄，也没有后续轮询工具。取消令牌确实传入工具，工具在检查点协作退出；同步 fs::read/read_dir 等底层操作不能因此承诺立即停止。
- `ToolExecutionRuntime` 的监督线程持有工作句柄和许可，正常退出或 panic 后 join，再释放容量和投递结果。取消后仍持有工作；迟到结果仅更新清理计数，不修改历史。
- 托管 TUI 在会话循环外持有共享执行域，替换 Agent 不再重置容量。库用户通过 `with_tool_execution_runtime` 在第一次 Turn 前注入同一实例。
- 批次上限与实际容量分别命名和约束。默认实际容量保留 max(2, N) 的兼容配置，显式 Runtime 可设为 1；跨会话测试用容量 1 证明取消后的旧工作确实阻止新工作，退出后才可再次准入。

证据：`src/tools/execution.rs`、`src/main.rs::run_managed_tui`、`tests/tool_execution_lifecycle.rs`。工具仍为一次性结果接口，不新增模型可见后台句柄或轮询工具。

### 已完成实现与验证范围

学习者已在本对话表达并复核取消当前 Turn、保留真实结果、区分运行中和未启动调用、有序提交及取消后不再采样的语义，并要求继续。M0/M1、M2/M3A 均已推送，当前推进 M3B。范围为现有四个只读工具的并行调度；不增加业务工具、工具自动重试或 Subagent。0004-E 已并入既有验收，0004-D 仍有条件延期。

M0 场景与写回计划见 [实践计划](PRACTICE_PLAN.md#0005-m0-契约准备)。新测试初次运行时，串行 gate 基线通过，三个并行场景因 UnsupportedParallelToolCallLimit 预期失败；该失败只证明配置尚未放开，不冒充调度路径已经验证。既有离线回归（排除新增预期失败及 Windows 符号链接权限用例）通过。

M1 复用独立 ToolJob，以 Agent 私有阶段收集并提交结果。遗留工作持续占用实际执行容量；批次上限单独约束当前调用。上限 1 保留逐项提交，较大上限整批收集后按序提交；崩溃仅恢复已持久事实。能力声明随 M1 引入，未声明默认 Exclusive；完整能力门禁矩阵已在 M2 验证，当前 CLI/TUI 配置见上节。

M1 验证（2026-09-28）：

- `cargo test --offline --test parallel_tool_scheduling`：6 项通过，覆盖真实重叠、补位、普通失败、完成/历史顺序、取消前后补位、上限 1/2/3 及基本独占队首；测试以 gate 控制顺序，10 秒仅为死锁看门狗。
- `cargo test --offline --lib tools::runner_tests`：6 项通过，覆盖本地能力声明、实际许可释放、遗留工作双向互斥、panic 回收和最后一个 Runtime 句柄释放后的清理。
- `cargo test --offline --test tool_execution_lifecycle`：跨 Agent 替换保留容量、迟到结果隔离及退出后重新准入通过。初次测试因缺少共享 Runtime API 失败，补齐实现后通过。
- `cargo test --offline -- --skip allows_internal_symlinks_and_rejects_external_symlinks`：离线回归通过；未将跳过的 Windows 符号链接权限用例标为通过。
- `cargo fmt --check`、`git diff --check` 通过；未调用真实 Provider 或执行 TUI 手动验收。

证据入口：`src/agent/tool_batch.rs`、`tests/parallel_tool_scheduling.rs`，已实现能力见 [agent-runtime](capabilities/agent-runtime.md#ar-009-tool-batches-have-bounded-concurrency-and-ordered-history)。M2 验收结果见上节；M3 还需并行批次持久化/恢复、完整等待/准入观察事件及用户界面联合验收，不能以串行回归替代这些证据。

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

本项已随 0005 整组验收获用户确认通过，生命周期已关闭；以下保留原验收范围供追溯。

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
