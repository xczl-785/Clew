# RestrictedExecutionMxc 模块工作入口

本模块是 CodebaseAgent workspace 的内置 crate，维护从 Codex 提取的 Windows MXC 请求、受管执行与 helper。遵守 [CBA Agent 规则](../../AGENTS.md)和工作区 [WORKFLOW](../../../WORKFLOW.md)。目录归属不改变 SDK 无关宿主接口与 helper 原生实现之间的边界。

当前阶段、授权范围及下一步只看 [CBA STATUS](../../docs/STATUS.md)，实施次序见 [CBA 实践计划](../../docs/PRACTICE_PLAN.md)。[原剥离任务书](docs/codex-mxc-extraction-task.md)、[原实施计划](docs/IMPLEMENTATION_PLAN.md)和交付报告用于追溯，不能据其旧状态自动启动任务。

- 调用方决定权限；模块不拥有 Agent/Turn/History 或审批产品行为。禁止 ACL 回退和静默普通执行。
- 不安装系统设施或改变系统权限；真实验证仅使用明确的隔离夹具。调查与报告区分源码事实、推断和原生验证，不以静态检查宣称隔离有效。
- Codex 参考仓库只读；存在 CodeGraph 索引时先用它定位。复制来源需同步 [SOURCES](docs/SOURCES.md)、版权和许可记录。
- 构建共用 CBA 锁文件。应用与 helper 使用两次 Cargo 调用；不得以一次全 workspace/all-features 构建混合宿主与 SDK feature。操作见 [README](README.md)。
- 子任务只修改分配范围，主方负责接口、状态、集成和提交；代码与报告不得包含凭据。
