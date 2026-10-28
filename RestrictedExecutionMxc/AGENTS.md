# RestrictedExecutionMxc 工作入口

本工程独立剥离 Codex 的 Windows MXC 执行链，范围依据 [任务书](docs/codex-mxc-extraction-task.md)。遵守工作区 [WORKFLOW](../WORKFLOW.md)。

先读 [docs/STATUS.md](docs/STATUS.md) 和 [渐进式计划](docs/IMPLEMENTATION_PLAN.md)。按当前授权切片推进；不安装系统设施或改变系统权限。真实验证仅使用本工程隔离夹具，禁止 ACL 回退和静默普通执行。

Codex 参考仓库只读。存在 CodeGraph 索引的仓库先用 CodeGraph 定位，再按缺口定向读取。调查报告区分源码事实、推断、待运行验证与用户决策；给出文件和行号及版本。不能以静态分析宣称真实隔离或进程清理已验证。

代码与报告不包含凭据。子任务仅修改分配范围，主方负责接口、状态与整合。用户现已授权完成 CodebaseAgent 接入；模块代码和维护资料仍由本工程拥有，接入不开放模型 Shell 或目标仓库写入。用户已授权必要内容提交推送；按验证完成的增量交付。
