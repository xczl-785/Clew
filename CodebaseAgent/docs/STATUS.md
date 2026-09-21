# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前阶段、唯一推荐动作和重新进入实践条件的唯一入口 |
| State | `completed / practice-0003 / no active slice` |
| Truth sources | 实践 0003-A；当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 学习者与后续负责持久恢复、checkpoint 和同 Turn 自动压缩实验的 Agent |
| Current exit condition | 已满足：同 Turn 自动压缩的成功、请求失败、无有效缩减、缩减后仍超限及崩溃恢复均有确定性证据；生产组合根已接入真实模型摘要；学习者已复述控制流和状态责任 |
| Post-exit disposition | 实践 0003 核心与已激活扩展均已收口；未完成候选集中列在本文“0003 接手入口”，只有被明确选中或满足启动条件时才重新激活 |

## Current action

日常启动入口已简化为 `cargo cba <repository-path>`。该项目内 Cargo alias 等价于 `cargo run -- --repo <repository-path>`，保留原始命令并且不修改全局 `PATH`。

64K 小容量验收配置已收回到显式 `--debug-compact` 开关；默认恢复 1M/64K/800K 正常 profile，调试时使用 64K/4K/50K，并且不跨进程保留状态。

### 0003 extension 2 recovery projection (completed)

恢复已有 Thread 时，Agent 现在从实际恢复后的 model-visible History 生成只读界面投影，并用当前 provider adapter 对完整请求重新估算上下文。TUI 在首个新 Turn 前即可显示恢复消息、checkpoint 替代旧上下文的边界、当前 Session 边界以及 Estimated 容量仪表。界面不读取 JSONL、不解析 checkpoint，也不把 checkpoint 前原文误称为当前上下文。完整的 checkpoint 前事实审计仍属于后续阶段 3。

### 0003 extension 3 continuous durable timeline (completed)

恢复后的 Conversation 现在是一条由 Thread store 提供的连续持久时间线：默认停在末尾，向上滚动可直接查看旧 Session 与 checkpoint 前的用户/助手消息；checkpoint 以“历史已压缩”长分割线留在原始事件位置。未交付助手消息、失败 Turn、Interrupted 与 `CallOutcomeUnknown` 使用明确状态展示，未知工具结果不会被表示为成功或自动重试。模型可见 History 仍只从最新 checkpoint 重建，与完整显示时间线保持职责分离。TUI 缓存当前宽度下的换行结果，只有内容数量或窗口宽度变化时重新布局。

交互验收修正：Conversation 滚动条支持鼠标左键点击轨道定位、按住拖动以及松开结束拖动；拖动中横向离开轨道仍保持捕获。小容量验收 profile 现由显式 `--debug-compact` 控制，不再替换默认生产配置。

### 0003 后续小清单

- [x] 阶段 1：补齐压缩开始、成功、失败、checkpoint 安装和继续采样的低敏感 Trace/TUI 投影，并展示压缩前后 token/History 计数。
- [x] 阶段 1B：在 TUI 顶部常驻展示当前 token、输入容量、自动压缩阈值、容量百分比、`estimated/hybrid` 来源以及接近阈值/压缩状态。
- [x] 阶段 2：展示当前 checkpoint 基线和恢复时使用压缩历史的提示。
- [x] 阶段 3：在同一条连续滚动时间线中提供旧 Session 历史与 checkpoint 前事实，明确未知 Call 未自动重试。
- [x] 阶段 4A：用真实 Provider usage 校准 DeepSeek adapter 的初始请求估算；完整自动压缩闭环仍由 `--debug-compact` 交互验收与确定性测试共同覆盖。
- [x] 阶段 5：依据校准结果完成 tokenizer 决策：不接入无法证明与当前模型及 chat template 同构的 tokenizer，Provider usage 继续作为权威锚点，adapter 估算继续作为保守门禁。
- [x] 阶段 6：用无工程数据的真实模型探针评价摘要保留目标、决策、证据、未完成事项、不确定性和失败信息。
- [x] 阶段 7：用 500 Turn、5 Session、5 checkpoint 的确定性压力测试验证完整展示时间线与压缩后模型 History 分离。

阶段 1 已完成：runtime 现在依次发布 `CompactionStarted`、`CompactionSucceeded` 或带稳定原因的 `CompactionFailed`；成功事件包含压缩前后 History 条目数、token/字节计数与 checkpoint sequence，后续 `ModelRequested` 自然表达继续采样。Trace/TUI 只投影这些元数据，不包含 prompt、History、摘要或 Provider 原始诊断。后续阶段 2–7 也已完成，当前开放项只看本文末尾的“0003 接手入口”。

阶段 1B 已完成：TUI header 在首次容量测量前显示等待状态，随后常驻显示类似 `Context 650.0K / 936.0K input · 69.4% · compact at 800.0K · Hybrid · Approaching`。状态由 runtime 的计量和压缩事件驱动，TUI 不读取 History 或自行决定是否压缩；`/new` 创建的新 TUI 状态不继承旧仪表。确定性测试覆盖普通、接近阈值、压缩中、压缩成功后的数值重置以及完整 header 渲染。

交互复验发现中文输入光标曾按 Unicode 字符数量定位，而终端渲染按显示列定位，导致宽字符越多偏差越大。现已统一按终端显示列计算，并在输入超过可用宽度时保留完整字符组成的可见末尾；光标不会落到右边框或宽字符中间。原复现文本 `可以，你深入看看` 的确定性断言从旧错误偏移 8 固定为正确的 16 列。

当前扩展切片已实现第一轮：公共 `Model` 契约通过 `ModelSample`/`TokenUsage` 显式携带可选 Provider usage，并把完整请求估算留给具体 adapter；Agent 使用“最近一次实测 input tokens + 后续请求估算增量”的 hybrid 逻辑，在下一 Step 前判断 token 阈值。DeepSeek adapter 映射 `genai` 已捕获的 usage，并局部实现与官方字符/token 比例一致的保守估算；这不是精确 tokenizer，且没有进入 Agent 公共逻辑。

生产 profile 当前为 1M context window、64 Ki token 输出预留、800K 自动压缩阈值；16 MiB 规范请求字节限制只作为异常体积硬保护。Trace/TUI 只展示 token 数、阈值及 `estimated`/`hybrid` 来源，不包含 prompt、History、摘要或 Provider 原始诊断。确定性测试证明首个请求使用完整估算，Provider 返回 70 input tokens 后，下一请求以 70 加估算增量得到 110 hybrid tokens。

当前验证：全套测试除 Windows 缺少符号链接权限的既知用例外全部通过；token 计量、0003 自动压缩、持久恢复与界面投影相关测试通过。学习者已完成复核：能够说明 Provider adapter 产生原始 usage、Agent/Harness 拥有 usage 锚点及其生命周期；checkpoint 替换旧请求结构后必须清除旧锚点并重新估算；更换 Provider 主要替换 adapter，并由 composition root 换入对应模型 profile，而不修改公共 Agent 控制流。该扩展切片已收口；精确 DeepSeek tokenizer 的后续条件见“0003 接手入口”。

已按学习者指令激活实践 0003-A“持久事实、检查点与恢复边界”。静态核对确认已有追加式 Thread 日志、显式 checkpoint、新 Session 恢复、`Interrupted` 与 `CallOutcomeUnknown` 修复符合本阶段目标；未发现需要修改产品实现的缺口。三项高区分度证据已补强：

1. 连续 checkpoint 最终选择最新有效 checkpoint，并只重放其后事实；
2. checkpoint 后已有完整 Turn，退出再恢复时得到 replacement history 加 post-checkpoint Turn；
3. 悬空 Call 恢复时工具执行次数为零。

相关验证：`cargo test --test m3_3_context_compaction --test m3_2_crash_recovery`，15 个测试通过；`cargo fmt --check` 与 `git diff --check` 通过。学习者已正确复述持久日志、最新 checkpoint 投影、新 Session 恢复和悬空 Call 不自动重试的原因，0003-A 已收口。

0003-A 已完成。0003-B 的控制面、确定性第一轮和真实模型压缩均已完成；历史重展示等 TUI/CLI 扩展也已在后续切片落地。阶段结论与既有测试覆盖仍可追溯至[阶段总结](archive/2026-09-07-stage-closure.md)。

### 0003-B 已确认的控制面草案（历史第一轮）

- 容量依据：对下一次完整 `ModelRequest` 使用确定性的规范大小计量；达到或超过明确阈值才触发，低于阈值不因“接近”而提前压缩。Provider token 校准不纳入第一轮。
- 成功顺序：确定性 Compactor 生成 replacement history，验证有效缩减且可以容纳，持久化 checkpoint，替换 Session History，原 Turn 继续下一 Step。
- 压缩请求失败：当前 Turn 失败；保留既有持久事实，不写 checkpoint，不替换 History。
- 无有效缩减：以稳定的 `IneffectiveCompaction` 语义终止，不类比为外部副作用未知，也不重复压缩。
- 缩减后仍超限：以稳定的 `ContextLimitExceededAfterCompaction` 语义终止。
- 有界性：第一轮每个容量检查点最多尝试一次自动压缩，不复制 Codex 当前同一 Task 可多次自动压缩的产品策略。
- 持久化原则：CodebaseAgent 延续显式 checkpoint 的“持久事实先于运行投影”；checkpoint 写入失败时不得替换运行态 History。

学习者已确认该草案，并确认“需要下一 Step”由模型返回工具调用后继续 loop 表达；当前简化模型没有额外持久标志位。对抗性审查发现活跃 Turn 内 checkpoint 必须同时调整 Thread store 的校验与重放规则，避免只修改运行循环却生成无法恢复的日志。该切片随后完成并收口。

第一轮实现与确定性证据已完成：Agent 在工具结果导致的后续 Step 前执行至多一次 Compactor，拒绝空摘要、无有效缩减和缩减后仍超限，先持久化 checkpoint 再替换运行态 History；Thread store 可以从活跃 Turn checkpoint 后的崩溃中恢复。

真实摘要核心已接入：`ModelCompactor` 保留当前 instructions 与完整 History，追加 Codex 原版压缩 prompt，以空工具列表调用独立 Model，只接受最终文本；CLI、显式 TUI 与托管 TUI 均组装独立 DeepSeek 压缩实例。该核心完成时使用 256 KiB 规范字节阈值；当前扩展切片已由 token profile 取代该压缩触发依据。

验证证据：`tests/m3_4_auto_compaction.rs` 的 6 个用例覆盖确定性成功、压缩请求失败、无有效缩减、缩减后仍超限，以及真实 Model Compactor 的无工具 prompt 请求和异常 ToolCalls 拒绝；`tests/m3_2_crash_recovery.rs` 覆盖活跃 Turn checkpoint 后崩溃。排除当前 Windows 无符号链接权限用例后的全套测试全部通过，`cargo fmt --check` 与 `git diff --check` 通过；真实 Provider 线上调用不作为确定性核心证据。

学习者已完成核心复核：能够区分工具 `FunctionCall/FunctionCallOutput`、压缩模型请求、checkpoint 与运行态 History；能够解释下一 Step 的判断、持久化先于运行态替换、失败分类、活跃 Turn 崩溃恢复，以及同一容量检查点不连续重试而后续 Step 仍可再次压缩的有界语义。实践 0003 于此收口。

## 0003 接手入口

### 当前结论

- 0003-A 与 0003-B 的核心均已完成并通过学习者复核；当前没有活动切片。
- 已完成的关联扩展包括：真实 `ModelCompactor`、Provider usage/hybrid token 计量、压缩 Trace 与上下文仪表、checkpoint 基线提示、连续持久历史浏览、中文输入光标与鼠标滚动条修正、显式 `--debug-compact` 验收 profile、真实 token 校准、单样本摘要质量探针，以及 500 Turn/5 Session/5 checkpoint 恢复测试。
- 当前 DeepSeek 请求估算是有意保守的 adapter 局部近似，不是精确 tokenizer；真实 usage 才是后续 hybrid 计量锚点。校准数据和判断依据见 [上下文计量、摘要质量与历史规模验证快照](archive/2026-09-21-context-calibration.md)。
- 下表项目均不阻塞 0003 完成，也不是自动排期。后续 Agent 只有在用户明确选择，或表中启动条件实际出现时，才将一项改为 active slice。

### 尚未完成的 0003 候选

| 候选 | 当前已有证据 | 尚缺内容 | 启动条件 |
| --- | --- | --- | --- |
| 真实 Provider 自动压缩端到端探针 | 确定性测试覆盖完整控制流；真实 compactor 已调用成功；`--debug-compact` 已人工验收 | 一个可重复运行的线上场景，自动完成“真实模型工具调用 → 越过阈值 → 真实摘要 → checkpoint → 同 Turn 最终回答”，并输出不含正文的判定结果 | 更换模型/profile、真实交互出现闭环疑问，或用户要求强化线上证据 |
| 系统化摘要质量评测 | 虚构样本已检查目标、决策、证据、待办、不确定性和失败信息，结果 6/6 | 中文/英文/代码/工具混合样本、冲突或撤销决策、噪声历史、连续多次摘要的信息退化，以及稳定评分方法 | 修改压缩 prompt、模型或 replacement 结构，或真实恢复暴露遗漏 |
| 超大历史 TUI 性能与虚拟化 | 500 Turn、5 Session、5 checkpoint 的存储恢复与投影正确性已验证 | 数千至数万消息的启动耗时、内存、连续滚动延迟基准；只有测得瓶颈后才决定分页或虚拟化 | 实际大 Thread 出现可感知卡顿，或用户主动选择性能专题 |
| 精确 DeepSeek tokenizer | 三个真实样本已证明当前近似偏保守；Provider usage 锚点已工作 | 与当前服务端模型版本及 chat template 可证明同构的官方 tokenizer/encoding；接入位置必须保持在 DeepSeek adapter | 获得可验证匹配的官方资产，或保守估算产生不可接受的提前压缩 |
| 恢复修复详情展示 | 时间线已显示 `Interrupted`、`CallOutcomeUnknown`、失败 Turn 和未交付消息 | 面向用户汇总本次恢复实际执行的尾部截断、补写和损坏诊断 | 用户需要诊断损坏 Thread，且现有状态标记不足以定位原因 |
| Session 列表诊断信息 | 已能创建、切换和删除 Session，恢复历史可连续查看 | 创建时间、最近活动时间、消息数量和损坏状态 | Session 数量增长后，选择或排查 Thread 变得困难 |
| 显式手动压缩 | 已有自动压缩、显式持久 checkpoint 和上下文仪表 | 用户主动触发摘要压缩的命令、确认反馈、失败语义及与自动压缩的并发边界 | 用户确有提前压缩需求；不得由 UI 私自改写 History |
| 超限前主动新建会话提示 | 已有 approaching 状态和 `/new` | 将接近阈值提示与新建会话操作连接，同时明确新会话不会继承未持久运行态 | 自动压缩不适合当前任务，或用户希望主动隔离主题 |

### 明确不属于 0003

- Provider 通用重试与取消传播属于实践 0004。
- 真正并行工具调度属于实践 0005。
- Fork/Revert 完整语义、向量记忆、history search、数据库迁移和分布式一致性不因技术相关而并入 0003。

重新激活 0003 时，先从上表选择单一候选，更新 `State` 和退出条件，再固定代表性场景。不得把历史快照当作当前指令，也不得让 TUI 成为容量、恢复或压缩事实的第二来源。
