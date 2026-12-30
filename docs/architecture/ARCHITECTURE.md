# Architecture

Clew 的本地 Rust Harness 是执行与持久事实的所有者。Desktop 与 TUI 是客户端：展示、收集输入、安排客户端自己的交互，不复刻 Agent 主循环或掌握第二份历史。主要架构约束是绑定仓库和宿主权限、可测试的模型—工具因果链，以及同一 Thread 单写者。

[能力索引](../../capabilities/README.md)指向功能入口、专属行为和回归范围；[共享契约](../contracts/BEHAVIOR_CONTRACT.md)规定跨能力约束；已排入的事项见[计划](../planned/README.md)，工程进度见[状态](../STATUS.md)，重启条件见[延期](../DEFERRED.md)。本页只回答模块责任、依赖方向与事实由谁拥有。

## Module ownership

| 主题 | 所有者 | 不拥有 |
| --- | --- | --- |
| 组合入口与客户端 | `src/main.rs`、`src/application_host.rs` 装配服务与管理宿主资源寿命；`src/app_server/` 适配本机协议；`src/tui.rs`、Electron/React 持有客户端交互与可重建展示 | 不绕过会话、权限和持久边界；不直接改写模型 History |
| 运行编排 | `src/agent/` 持有 Turn/Step、输入接纳、模型请求与重试、工具批次、压缩的接纳及终态提交 | 不负责 HTTP、直接文件访问、客户端渲染或第二份 History |
| 模型配置与访问 | `src/model_management.rs` 协调模型管理命令，`src/model_management/` 分担视图、配置、凭据与目录；`src/model_runtime.rs` 持有当前选择及切换，`src/model_runtime/` 分离冻结模型快照、Skills 发现和会话装配；`src/model/` 的传输、协议投影、用量与错误归类 | 不决定 Turn 何时停止、是否重试或提交事实 |
| History 与持久化 | `src/history/` 拥有有序对话、Call/Output 与 Provider 调用关联；`src/thread_store.rs` 拥有日志、独占写者、关联验证、读回与恢复投影 | Store 不决定何时接纳输入或结束执行；展示投影不回写事实 |
| 仓库与权限 | `src/repository/` 管理绑定和单次读写视图；`src/permissions.rs` 做可执行权限判定，宿主组合当前有效权限 | 仓库身份、旧 History 和 World State 描述都不授予权限 |
| 工具与受限命令 | `src/tools/` 拥有工具身份、输入输出契约、分发与 handler；执行域监督命令生命周期和回收；应用显式装配写入和命令能力 | 工具不拥有 Turn 或 History，不在各 handler 重建同一权限规则 |
| Skills、项目规则与宿主事实 | `src/skills/` 管理有界发现、会话目录与显式使用；`src/project_instructions.rs` 管理来源、预算、轮次快照；`src/world_state.rs` 管理分区快照、纯差异和确定性投影 | 发现、规则和描述不授予权限或独立提交 History |
| 宿主出站网络 | `src/network_policy.rs` 持有宿主发现与完整目标URL选路，`src/http_client.rs` 按实际路径发送、复用连接、处理允许的重定向与失败 | 不拥有项目权限、业务认证、模型重试或浏览器/命令沙箱；见[网络契约](../contracts/HOST_NETWORK_CONTRACT.md) |
| 本地设置与观测 | `src/local_data_root.rs` 定位应用数据根；`src/application_settings/` 管理用户级设置；`src/logging/` 发布有界日志；`src/usage.rs` 提供统一用量与累计规则 | 日志和界面统计不成为执行事实；国际化文字不反推领域状态 |

Rust workspace 的主包为 `clew`。独立 crate 负责 [Responses 协议校验](../../crates/responses-protocol/)、补丁与差异（`coding-patch`）、Windows MXC 和 macOS Seatbelt。平台执行由应用适配，Windows 的应用与 helper 分开构建，避免仅 helper 使用的后端引入应用依赖图；不为目录大小继续拆 crate。

### Subagent 运行时与应用适配

子 Agent 的执行席位、驻留驱动与消息输入归运行时。关系发现与永久关闭元数据归目录；持久遗留事实与独占写权仍归 Thread Store。卸载会话不等于永久关闭身份；普通消息不隐式恢复。视图使用只读协作 facade，不消费邮箱、派工或启停执行。应用工具的参数解析、分派与模型选择在 `src/subagent_tools/`，运行席位和会话生命周期仍由同一协调所有者管理。见[子 Agent 能力](../../capabilities/subagents.md)、[交互展示架构](interaction.md#read-only-collaboration-routes)。

### 持久化、执行与凭据的落点

- `JsonlThreadStore` 拥有持久日志、排序、锁及修复；`thread_store::projection` 只重建投影，不读写文件。内部 `record`、`recovery`、`file_io` 分别拥有记录表示、修复判定与文件进入边界；记录与修复仍由同一 Store 以原顺序接纳和提交。只读句柄只看已提交水位，不获得 writer 权限，展示不把虚拟修复当作已提交事实。恢复重新校验绑定，不尝试恢复旧连接、工具进程或 Session；见[持久恢复契约](../contracts/PERSISTENCE_CONTRACT.md)。
- `ToolExecutionRuntime` 拥有未退场的工作及资源许可；掉线、取消或界面切会话不等于底层已经退出，迟到结果不能改写已提交 Output。审批 broker 决定准入，客户端只呈现请求，不从历史重放授权。执行后端按平台报告回收范围，不能以同一布尔值抹平平台区别；见[命令能力](../../capabilities/restricted-commands.md)。
- `LocalDataRoot` 只解析 `~/.clew` 并派生存储位置，不授予读写或迁移数据。会话目录服务拥有工作区分区与命名，不自行构造持久事件；显式配置位置与默认根互不替代，模型凭据独立于对话日志。见[本地数据指南](../guides/local-data.md)。
- `SessionPort` 拥有单个 Agent 与观察、审批生命周期。客户端不持有原始执行对象；切换会话不在旧 Agent 中改写 History，运行投影不作为恢复输入。i18n 与设置由 `src/i18n/` 和 `src/application_settings/` 持有，只改变展示与应用偏好，不参与模型事实。
- `coding-patch` 消费注入的文件视图；工具层拥有应用内编辑投影。跨 Turn 的迟到事件不更新新 Turn 的累积差异，恢复不重放补丁；见[编辑架构边界](../../capabilities/coding-edits.md#行为规则)与[来源记录](../../crates/coding-patch/UPSTREAM.md)。

### 跨模块交接

- **模型请求**：Agent 固定当前轮规则和请求快照；模型层按供应商协议投影并返回限额、错误和实际用量；Agent 决定重试、压缩与接纳时机。压缩先验证替换候选，再提交 checkpoint，成功后才替换运行态 History。详见[模型接入](model-access.md)、[模型协议](model-protocols.md)、[运行时能力](../../capabilities/agent-runtime.md)。
- **输入与执行**：客户端仍未提交的输入、已接纳输入、模型可见输入和持久输出不可混同。句柄只对当前活动入口授权，不能代写 History 或自行启动执行。显式终态由 Agent 提交；观察事件不控制执行。详见[共享消息生命周期](shared-message-lifecycle.md)、[输入契约](../contracts/INTERFACE_CONTRACT.md)。
- **工具与文件**：ToolRegistry 使用宿主装配的有效权限和受控访问视图，显式 cwd 只改变本次视图，不重绑仓库或扩权；补丁产生的操作回执与显式 Turn 差异不可互代。详见[授权执行](../contracts/PERMISSION_EXECUTION_CONTRACT.md)、[编辑规则](../../capabilities/coding-edits.md#行为规则)。
- **规则与宿主状态**：规则加载不混入授权事实；Skills 成功接纳与 World State 的提交按实际采纳事实进入持久流程，而不是由监控或缓存替代。详见[规则](../../capabilities/project-instructions.md#行为规则)、[Skills](../../capabilities/skills-local-packages.md#行为规则)、[World State](../../capabilities/world-state.md#行为规则)。

## Dependency direction

客户端 → 本机 app-server / 组合入口 → Agent。Agent 使用模型、History、Thread Store 和工具执行契约；组合入口注入传输、工具、权限与存储实现，适配器不反向拥有 Agent。[桌面拓扑](desktop.md)负责窗口、Electron IPC、侧栏、预览和本地宿主分工；[交互展示](interaction.md)负责输入与终端展示生命周期。

## Lifecycle model

Thread 是长驻身份；Session 是绑定仓库和服务的当前执行体；一个 Session 有多个 Turn，Turn 包含多个 Step；一次 Step 采样可以产生多个 Call。工具可有界并行，完成观察与写入顺序分离，模型采样在前一批次收口后继续。展示、目录与实时观察允许可重建副本，但不得形成第二个独立写入事实源。

## Sources of truth

| 事实 | 唯一所有者 |
| --- | --- |
| Turn/Step、何时接纳事实 | Agent |
| 内部 CallId / 供应商调用身份 / 两者映射 | Agent / 模型适配层 / 已接纳的 History |
| 活动输入、终态、压缩 checkpoint 的持久记录 | Thread Store 存储事实；Agent 决定何时提交 |
| 授权、路径绑定及实际访问 | 宿主有效权限、仓库与执行后端，各按所属契约 |
| 源规则、Skills 及 World State | 各自来源负责观察；Agent 负责接纳；History/Thread Store 记录已接纳事实 |
| 显示和使用反馈 | 客户端根据已知事实渲染，不能逆推持久或模型事实 |

Clew 独立于外部参考工程；历史选型与仓库变迁见[归档索引](../archive/README.md)。可替换的方向不代表当前实施承诺；以后续真实需求与 [Deferred](../DEFERRED.md) 为准。
