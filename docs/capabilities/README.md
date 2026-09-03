# Capability Index

本索引只负责把“工程当前已经实现并验证了什么”路由到对应能力文档。稳定行为要求仍以 [Behavior Contract](../BEHAVIOR_CONTRACT.md) 为准，模块所有权以 [Architecture](../ARCHITECTURE.md) 为准，进行中的工作和候选方案以 [Current Status](../STATUS.md) 为准。

| ID | 能力摘要 | 入口 | 共享关系 | 文档 |
| --- | --- | --- | --- | --- |
| `agent-runtime` | 确定性执行 Model—Tool 循环，组装供应商无关 ModelRequest，并维护 Call/Output 因果、请求预算和生命周期 Trace | `Agent::run_turn`、`Model::sample` | 使用 `bounded-repository-access` 执行获准工具；由 `cli-views` 展示结果 | [agent-runtime.md](agent-runtime.md) |
| `bounded-repository-access` | 将所有文件操作约束在绑定仓库内，并提供三个有界只读工具 | `RepositoryBinding::new`、`ToolRegistry::execute` | 由 `agent-runtime` 调度 | [bounded-repository-access.md](bounded-repository-access.md) |
| `cli-views` | 将最终回答与结构化执行 Trace 分成互不混杂的命令视图 | `codebase-agent ask`、`codebase-agent trace` | 消费 `agent-runtime` 的结果和 TraceRecord | [cli-views.md](cli-views.md) |
| `deepseek-provider` | 通过 `genai` 将通用 Model 请求映射为 DeepSeek 流式工具调用，并执行分层超时与稳定错误分类 | `DeepSeekModel::sample`、`--provider deepseek` | 由 `agent-runtime` 设置总期限；向 `cli-views` 提供真实模型结果 | [deepseek-provider.md](deepseek-provider.md) |
