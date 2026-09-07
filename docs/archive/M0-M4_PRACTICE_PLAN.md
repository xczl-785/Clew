# M0-M4 历史实践计划

| 字段 | 值 |
| --- | --- |
| Role | 首轮实践的计划基线快照，保存原顺序、完成标准与研究候选 |
| State | closed / traceback-only |
| Truth source | 2026-09-07 阶段收束前的 PRACTICE_PLAN |
| Downstream target | 比较原计划与实际覆盖范围 |
| Exit condition | 学习者确认 M1-M4 机制理解，转入已自行安排的 Codex 学习 |
| Post-exit disposition | 保留原计划正文，不据此开启旧门禁或宣称所有标准测试完成 |

后续实践路径看 [PRACTICE_PLAN](../PRACTICE_PLAN.md)，实际阶段收束与测试范围看 [阶段总结](2026-09-07-stage-closure.md)。以下为历史正文，其中“当前”“未来”均指归档前语境。

本计划描述实施顺序和每阶段需要掌握的内容。当前阶段与完成情况以 [STATUS.md](../STATUS.md) 为准；已经结束的 M1-M3 验收回顾见只用于追溯的 [M1-M3 Recap](M1-M3_RECAP.md)。

## Working method

采用“行为契约由学习者决定、AI 生成小块候选、确定性测试验证、再与 Codex 对照”的循环：

```text
确定一个场景和预期事件序列
  ↓
定义最小类型或接口
  ↓
AI 或学习者实现一个小模块
  ↓
解释状态、输入、输出和失败路径
  ↓
运行确定性测试
  ↓
记录与最小模型或 Codex 的差异
```

关键控制代码不要求逐字手写，但必须能够解释、修改和验证。

## 准备里程碑 M0：fixture 和行为剧本

前置条件：稳定目标和第一版行为边界已有候选版本。

建立两个小型目标仓库，具体文件树、问题和标准答案见 [fixture repositories](../../tests/fixtures/repositories/README.md)：

- `rust-sample`：入口、跨模块调用、同名干扰符号；
- `cpp-sample`：头文件/实现分离、入口调用、缺失信息场景。

为测试专用确定性 Model 替身固定一个正常闭环：

```text
Step 1 → search_text
Step 2 → read_file
Step 3 → 最终回答
```

完成标准：无需真实模型，也能明确每一步输入、Call、Output 和预期答案。

本阶段不初始化 Cargo 工程，不设计完整接口集合，也不接入真实模型。

## 首个代码里程碑 M1：确定性 Harness

前置条件：M0 已确认，且 [STATUS.md](../STATUS.md) 中标记为阻塞 M1 的决定均已关闭。

初始化单 package Rust CLI，实现：

- Repository Binding；
- Thread/Session/Turn/Step ID；
- 内存 History；
- ToolRegistry；
- 三个只读工具；
- 测试专用确定性 Model 替身；
- 串行 `run_turn`；
- 生命周期 tracing；
- Behavior Contract 中的第一批测试。

完成标准：离线、确定性地完成“搜索—读取—回答”闭环，并通过路径与因果测试。

M1 自己定义并验证 Harness 的 TraceEvent、生命周期归属和事件顺序，只以内存记录和 CLI JSONL 作为验证载体；文件写入、异步投递、OpenTelemetry 和其他外部 Trace 后端不属于本里程碑。

## Milestone 2：真实模型

保留内部 Model 契约，接入一个真实 Tool Calling API：

- 运行时参数解析与校验；
- 非致命失败反馈；
- 一次 Provider 响应中的多工具调用批次，并以并行上限 1 串行执行；
- 由 Agent 将稳定 instructions、模型可见 History 和当前 ToolSpec 组装为每个 Step 的 ModelRequest；
- instructions 与 History 分离，由 Provider adapter 映射为供应商的 system message；
- 保持工具结果的硬上限；第一版单 Turn 发送完整 History，容量判断与显式 checkpoint 在 M3 实践；Provider 精确 token 计量和自动压缩另行研究；
- 基于仓库证据回答的最低原则，不强制固定回答层级或逐句引用格式。

完成标准：同一二进制通过 `--repo` 回答至少两个不同语言仓库的问题。

真实模型接入前必须单独决定 API key 管理、网络错误、超时和重试语义。

M2 只建立明确的上下文组装点，不实现自动压缩或通用 ContextManager。History 是已经发生的事实；ModelRequest 中的上下文是某个 Step 实际看到的投影。M2 阶段的单 Turn CLI 发送完整 History，多 Turn 后的选择和容量策略留给后续 M3。

## Milestone 3：历史与恢复

- 记录 ThreadCreated、TurnStarted、UserMessage、FunctionCall、FunctionCallOutput、AssistantMessage、TurnCompleted、TurnFailed，以及恢复产生的 Interrupted 和 CallOutcomeUnknown 事实；SessionId 只作为这些事实的来源与局部 ID 作用域，不把 Session 运行对象持久化；
- 引入 JSONL 或另一种简单持久化；
- 退出后恢复 Thread，创建新的 Session；
- 仓库移动或消失时给出明确错误；
- 不恢复旧文件句柄或异步任务。
- 固定持久 Thread 日志、Session 运行态 History 与模型可见上下文投影的边界，并为上下文超限定义简单、确定性的处理；
- M3.3 先以稳定错误处理上下文超限，并在同一切片增加显式 compaction checkpoint；不自动生成摘要，也不实现 Fork、Revert 或多分支历史。

按以下薄切片推进：

1. M3.1：持久事件、Thread 范围顺序、正常退出后的新 Session 恢复，以及 Repository Binding 复验；
2. M3.2：崩溃尾部识别、Interrupted、CallOutcomeUnknown、独占写入与幂等恢复；
3. M3.3：容量判断和显式 compaction checkpoint，旧日志仍完整保留。

完成标准：能够证明恢复的是事实和绑定描述，不是旧运行现场。

## Milestone 4：真实仓库与可选适配器

先完成一个为真实仓库走查服务的启用切片：

0. M4.0 本地观测交互面：在不改变 Agent 生命周期所有权的前提下，让同一 Session 可以连续接收 Turn，并实时呈现低敏感控制面事件、当前作用域、资源边界和恢复结果；用户问题与最终回答属于交互投影，不混入核心 Trace。允许为实际走查提供托管启动、按 workspace 管理持久会话和基础滚动；不引入编辑器、Shell、Provider token 流、取消或产品化终端框架。

M4.0 完成后，按顺序验证：

1. M4.1 一个熟悉的小型业务仓库；
2. M4.2 一个较大的 C++ 或混合仓库；
3. M4.3 Codex Rust workspace；
4. M4.4 按瓶颈增加 Git、CodeGraph 或 LSP 只读适配器。

完成标准：核心 Turn/Step 循环不依赖任何特定仓库或适配器。

M4.1-M4.3 是当前实践主线的压力测试。M4.4 不是预定交付物：只有 Trace 和回答质量证明基础工具已成为具体瓶颈时，才实现一个最小适配器。完成本里程碑后先做阶段复盘，不自动进入后续扩展。

阶段复盘整理真实仓库样本、回答质量、证据获取成本、失败边界和待研究问题。随后学习者返回 Codex Harness 学习，再带着具体问题回到本工程实践；不在 M4 后安排额外的必修产品化里程碑。

## 当前必修主线与未来研究候选

当前实践主线到 M4 的真实仓库压力测试为止：M2 验证真实模型和上下文组装，M3 验证历史事实与新 Session 恢复，M4 验证最小 Harness 能否迁移到真实仓库。每个里程碑完成后，围绕一个具体差异问题静态对照 Codex，而不是复制其模块结构。

取消、真正的并行工具和 Subagent 不属于当前主线。它们保留为学习相应 Codex 机制后的独立研究候选；后续 Agent 不得仅因编号存在就自动实施 M5 或 M6。

## Future study 5：取消与并行

先实现取消传播，再允许多个只读工具并行：

- Turn 取消传到模型和工具；
- 结束与清理职责明确；
- 并行结果按 `call_id` 配对；
- 不依赖完成顺序；
- 输出上限在并行下仍成立。

## Future study 6：Subagent

最后加入：

- 独立子 Thread；
- Repository Binding 继承或显式收窄；
- 父子消息；
- wait、interrupt、completion；
- 状态汇总和资源回收。

此时再系统对照 Codex 多 Agent 生命周期，避免先记实现路径后补语义。

## AI delegation boundary

### 可以交给 AI

- Cargo 和模块骨架；
- serde、CLI、日志和外部库接入；
- fixture 文件和测试数据候选；
- 已定义契约下的机械实现；
- 编译错误解释和静态审查；
- 反例、路径攻击和大文件场景建议。

### 必须由学习者确认

- 生命周期和状态所有权；
- Repository Binding 与路径安全；
- Call/Output 顺序；
- Turn 继续和结束条件；
- 错误分类与重试；
- 历史和恢复语义；
- 测试究竟证明什么。
