# Practice Plan

本计划描述未来实施顺序和每阶段需要掌握的内容。完成情况以 [STATUS.md](STATUS.md) 为准。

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

建立两个小型目标仓库，具体文件树、问题和标准答案见 [fixture repositories](../tests/fixtures/repositories/README.md)：

- `rust-sample`：入口、跨模块调用、同名干扰符号；
- `cpp-sample`：头文件/实现分离、入口调用、缺失信息场景。

为 ScriptedModel 固定一个正常闭环：

```text
Step 1 → search_text
Step 2 → read_file
Step 3 → 最终回答
```

完成标准：无需真实模型，也能明确每一步输入、Call、Output 和预期答案。

本阶段不初始化 Cargo 工程，不设计完整接口集合，也不接入真实模型。

## 首个代码里程碑 M1：确定性 Harness

前置条件：M0 已确认，且 [STATUS.md](STATUS.md) 中标记为阻塞 M1 的决定均已关闭。

初始化单 package Rust CLI，实现：

- Repository Binding；
- Thread/Session/Turn/Step ID；
- 内存 History；
- ToolRegistry；
- 三个只读工具；
- ScriptedModel；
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
- 有界 Prompt 和工具结果；
- 最终回答的证据格式约束。

完成标准：同一二进制通过 `--repo` 回答至少两个不同语言仓库的问题。

真实模型接入前必须单独决定 API key 管理、网络错误、超时和重试语义。

## Milestone 3：历史与恢复

- 记录 TurnStarted、UserMessage、FunctionCall、FunctionCallOutput、AssistantMessage、TurnCompleted；
- 引入 JSONL 或另一种简单持久化；
- 退出后恢复 Thread，创建新的 Session；
- 仓库移动或消失时给出明确错误；
- 不恢复旧文件句柄或异步任务。

完成标准：能够证明恢复的是事实和绑定描述，不是旧运行现场。

## Milestone 4：真实仓库与可选适配器

按顺序验证：

1. 一个熟悉的小型业务仓库；
2. 一个较大的 C++ 或混合仓库；
3. Codex Rust workspace；
4. 按瓶颈增加 Git、CodeGraph 或 LSP 只读适配器。

完成标准：核心 Turn/Step 循环不依赖任何特定仓库或适配器。

## Milestone 5：取消与并行

先实现取消传播，再允许多个只读工具并行：

- Turn 取消传到模型和工具；
- 结束与清理职责明确；
- 并行结果按 `call_id` 配对；
- 不依赖完成顺序；
- 输出上限在并行下仍成立。

## Milestone 6：Subagent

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
