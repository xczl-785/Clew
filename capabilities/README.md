# Clew 能力索引

按任务选择下表中的能力。对应文档维护该能力已实现的行为、必须守住的专属规则、使用入口和回归范围。多项能力共同遵守的约束见[共享契约](../docs/contracts/BEHAVIOR_CONTRACT.md)，模块归属见[架构](../docs/architecture/ARCHITECTURE.md)。修改规则时同步核对测试，引用共享要求即可。

测试入口只说明如何验证。实际待验见[当前状态](../docs/STATUS.md)，尚未启动的工作见[已计划事项](../docs/planned/README.md)或[延期事项](../docs/DEFERRED.md)。

| ID | 能力摘要 | 入口 | 共享关系 | 文档 |
| --- | --- | --- | --- | --- |
| `project-instructions` | 全局和项目规则的发现、冻结与请求投影 | 用户配置、项目 AGENTS.md | 会话权限、模型请求与恢复 | [项目规则](project-instructions.md) |
| `file-references` | 输入框路径候选与文本插入 | TUI 输入框 `@` | 只读访问、草稿与消息交付 | [文件路径引用](file-references.md) |
| `world-state` | 分区宿主状态、追加式上下文、持久恢复与压缩重建；验证状态见STATUS | ToolExecutor::world_state、Agent请求准备 | 复用History/model/Thread store；子方隔离父状态 | [宿主状态](world-state.md) |
| `web-retrieval` | 公开搜索、URL正文、Session内存续读/定位与来源 | web_search、web_open、web_find；库显式注入 | 复用权限、受监督执行、History与Session装配 | [网页检索](web-retrieval.md) |
| `restricted-commands` | 三档权限、人工／模型审批、Windows MXC／Mac Seatbelt及显式无沙箱命令、续接／停止与回收 | `/permissions`、`run_command`、`wait_command`、`read_command_output`、`poll_command`、`stop_command` | 审批先于Worker；可续接命令独立受监管，receipt不恢复授权 | [命令与权限审批](restricted-commands.md) |
| `coding-edits` | 受控Add/Update/Delete/Move多文件Patch、实际部分结果及有界Turn净差异 | 应用会话 `apply_patch`、`get_turn_diff`；库显式 `with_file_editing` | 复用权限、Worker/Exclusive、Call/Output与恢复；界面投影原结果 | [文件编辑与差异](coding-edits.md) |
| `skills-local-packages` | 有界发现/读取、原生监控与刷新接纳、宿主目录同步、选择权限及使用事实 | `SkillCatalog`、`SkillsSession`、UI/Agent安全边界 | 复用WorldState、受监督执行、容量与持久恢复；具名证据见正文 | [本地 Skills 包](skills-local-packages.md) |
| `internationalization` | 简繁英、显式语言快照、设置与安装器本地化 | `--lang`、`/settings`、`/language` | 独立用户偏好、消息资源与渲染边界 | [国际化](internationalization.md) |
| `subagents` | 直接子方创建、通信、连续派工、结果回流、等待、中断、持久关闭、显式恢复及只读查看 | 普通受管会话七个协作工具；`/agents`、`Ctrl+G` | 复用执行循环、模型配置、持久存储与共享工具域；TUI只读展示 | [subagents.md](subagents.md) |
| `local-diagnostics` | 全体系关键边界本地结构化日志、安全字段、关联、轮转清理及退出健康查询 | 默认业务 CLI、`--log-filter`、`logs` | 消费生命周期事实，不控制领域状态；LocalDataRoot 集中默认路径 | [local-diagnostics.md](local-diagnostics.md) |
| `model-services` | 接入配置、认证、目录资料、工作选择及跨重启偏好 | `/models`、`/configure`、桌面「模型与接入」、`--config`、`--profile` | `model-protocols`承接请求；终端与桌面共享服务配置 | [model-services.md](model-services.md) |
| `model-protocols` | 完整响应、工具身份、思考状态与跨协议历史投影 | `ProductionModel`、Responses `Session` | `agent-runtime`调度，`durable-thread-recovery`保存事实，`tui-conversation`展示 | [model-protocols.md](model-protocols.md) |
| `agent-runtime` | 确定性执行 Model—Tool 循环与批次内有界工具并行，组装并约束供应商无关 ModelRequest，并维护 Call/Output 因果、上下文容量边界、生命周期 Trace 和进程内实时观察投影 | `Agent::run_turn`、`Model::sample`、`Agent::with_run_observer` | 使用 `bounded-repository-access` 执行获准工具；将提交事实交给 `durable-thread-recovery`；由 `cli-views` / `tui-conversation` 展示结果 | [agent-runtime.md](agent-runtime.md) |
| `bounded-repository-access` | 在调用目录和宿主权限内提供四个有界只读工具及分页，缺省绑定仓库 | `RepositoryBinding::new`、`ToolRegistry::execute` | 由 `agent-runtime` 调度；`durable-thread-recovery` 复用绑定并在恢复时复验 | [bounded-repository-access.md](bounded-repository-access.md) |
| `durable-thread-recovery` | 追加消息与 Turn 终态等持久 Thread 事实，通过显式 checkpoint 改变模型投影，并为新 Session 重建运行态 History 与仓库绑定 | `JsonlThreadStore::create`、`JsonlThreadStore::open`、`JsonlThreadStore::compact`、`Agent::with_thread_store` | 接收 `agent-runtime` 的提交顺序；复用 `bounded-repository-access`；由 `cli-views` 创建、查看、压缩和恢复 | [durable-thread-recovery.md](durable-thread-recovery.md) |
| `cli-views` | 开发构建安装、普通受管入口、会话归档/恢复与 Thread 创建、查看、显式压缩 | `scripts/package-tui.ps1` / `.sh`、`tui`、`thread`、`config`、`logs` | 消费 `agent-runtime` 与 `durable-thread-recovery` | [cli-views.md](cli-views.md) |
| `tui-conversation` | 实时/恢复对话、工作过程、权限审批呈现、子方只读查看、文件路径补全、Queue/Steer 与会话管理 | 托管启动、`tui`、`/agents`、`Ctrl+G`、`/permissions`、`@路径片段`、Enter/Tab/Esc、会话命令 | 消费 `agent-runtime`、`durable-thread-recovery`及`subagents`；模型管理归 `model-services` | [tui-conversation.md](tui-conversation.md) |
| `app-server-stdio` | 显式同用户跨进程调用，按 ID 独立应答，有序事实与安全审批路由 | `app-server --stdio`，Rust `Client` | 复用宿主、存储与原 broker；供桌面执行会话，默认 TUI 不改线 | [本机 App Server](app-server-stdio.md) |
| `mcp-client` | 用户登记的外部工具发现、单次审批、真实调用及会话回收 | `mcp.servers`、根会话与受管子会话 | 复用 Rust 工具监督、审核和持久历史 | [通用 MCP](mcp-client.md) |
| `local-plugins` | Desktop 管理内置插件和外部包，根会话可诊断、同版修复、恢复前版和重试清理 | Desktop 与 TUI 共享 Skill、授权工具与根会话维护入口 | 外部包支持本地目录、GitHub 仓库与静态注册表。恢复前版后需重新授权服务 | [本机扩展与插件](local-plugins.md) |
| `desktop-local` | 本地项目、会话、审批、设置、Git 工作树审阅、本机终端和网页预览 | Desktop → 本机 stdio、受限数据入口 | 共用 Rust、配置与持久会话；界面状态独立 | [本地桌面能力](desktop-local.md) |
| `desktop-peer-threads` | 已登记项目间的平级委派与有条件回传 | Desktop 顶层会话 | 独立会话与权限，不提供写入隔离 | [跨会话编排](desktop-peer-threads.md) |
