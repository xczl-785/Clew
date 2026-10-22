# subagents

## 当前能力与入口

M1内部能力：父方创建直接子方，关系与初始输入提交后即可继续，子方独立运行公共Agent循环。`SubagentRuntime`拥有运行体；应用内部`SubagentTools`提供`spawn_agent`适配。日常CLI/TUI暂不注册该工具，消息、结果回流、等待及日常会话切换接线在M2完成；专用协作界面延期。目标语义见[协作契约](../contracts/SUBAGENT_CONTRACT.md)，进度只见[STATUS](../STATUS.md)。

配置在应用`config.json`顶层设置`"subagents": { "max_agents": 4 }`，示例见[config.example.json](../../config.example.json)。缺省4，0禁用，负数及非整数拒绝；启动时冻结，编辑后重启生效。包括创建中、运行中和空闲驻留子方，不包括父方和仅存历史。关闭完成释放容量，满额拒绝而不排队。

创建参数为`task_name`、`message`、`fork_turns`（none/all，默认all）及可选`model_profile`。profile沿用现有模型及推理设置，不新增独立角色配置。背景来自当前父方History，保留用户、助手及压缩摘要，去掉普通Call/Output和推理状态，并标记祖先来源；后来父方消息不自动同步。

## 责任和兼容

- `src/subagents.rs`：容量、身份、独立执行、失败回收和运行时收口。父Turn结束/取消不停止子方；应用关闭协作会话则禁止新创建并停止子方。
- `src/subagent_context.rs`：背景过滤；`src/thread_store.rs`和`thread_store/projection.rs`：来源及背景持久化。普通日志schema 1保持，子日志schema 2由旧二进制明确拒绝。新实现可重建背景，但M4前不宣称可恢复整个协作组。
- `src/model_runtime.rs`：生产模型配置、同仓库只读绑定、共享工具域及`workspace/subagents/`受控存储。普通会话目录不枚举子文件。
- `src/subagent_tools.rs`：工具上下文快照与一次创建Output，shutdown后拒绝迟到请求。实际模型HTTP、压缩及文件访问仍由原模块负责。

## 验证入口与影响面

`tests/subagent_creation.rs`以gate覆盖独立执行、父子取消、容量与失败清理；`src/subagents.rs`覆盖初始写入失败。`src/thread_store/subagent_tests.rs`覆盖背景过滤、恢复、checkpoint、schema兼容与非法来源。`tests/model_tool_specs.rs`覆盖实际准入时的父历史上下文及旧工具兼容。

`src/subagent_tools.rs`测试通过本地HTTP gate调用ProductionModel，证明子模型尚未返回时父方已经继续、创建只有一次Output、子文件不进入普通目录，以及禁用/无效profile/关闭后创建不产生子文件。`app_config`与`model_runtime`测试覆盖容量解析与保留、独立装配、仓库和路径边界。没有调用外部收费模型；这些证据不等于用户已试用完整协作功能。

修改创建ACK、工具准入、History投影、存储schema、模型配置或会话生命周期时，须复核上述测试，并保持既有单Agent回归。全量回归批次与技术交付结果见STATUS。
