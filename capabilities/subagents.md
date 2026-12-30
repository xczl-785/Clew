# subagents

## 当前能力与入口

父方创建直接子方，关系与初始输入提交后即可继续，子方独立运行公共Agent循环。`SubagentRuntime`拥有常驻子驱动；受管会话由`SubagentTools`提供`spawn_agent`、`send_message`、`followup_task`、`list_agents`、`wait_agent`、`interrupt_agent`、`close_agent`，普通启动与按ID的resume使用同一协作装配。子方仅拥有对父方发送消息及等待的协作工具。根TUI另有`/agents`、`Ctrl+G`及底部摘要入口，只读查看直接子方的状态、活动与对话；执行和查看边界归[协作契约](../docs/contracts/SUBAGENT_CONTRACT.md#界面与证据)，导航见[TUI能力](tui-conversation.md#子方协作只读查看)。resume仍仅查找工作区分区中的根对话，不递归查找子目录，子Thread不能作为普通根聊天打开。验证状态与剩余验收只见[STATUS](../docs/STATUS.md)。

配置在应用`config.json`顶层设置`"subagents": { "max_agents": 4 }`，示例见[config.example.json](../config.example.json)。缺省4，0禁用，负数及非整数拒绝；启动时冻结，编辑后重启生效。包括创建中、运行中和空闲驻留子方，不包括父方和仅存历史。关闭完成释放容量，满额拒绝而不排队。

创建参数为`task_name`、`message`，以及可选的`fork_turns`（`none` / `all`，默认`none`）和`model_profile`。只在显式指定`all`时复制当前父方History中的过滤背景，保留用户和助手正文及压缩摘要，去掉普通Call/Output和推理状态，并标记祖先来源；父方后续消息不自动同步。默认不复制聊天背景，不改变子方收到的派工内容、宿主权限及项目规则；已创建的子方不受影响。profile沿用现有模型及推理设置。

`send_message`与`followup_task`接受`target`（直接子ID或名称）及`message`。前者空闲时不启动，后者触发执行；忙时在安全边界纳入，未进入请求的触发在收尾后接续。子方发送目标仅为`parent`或父Thread ID。`list_agents`返回生命周期及最近终结通知准入结果，不代表业务进度或父方已读。

`wait_agent`无目标参数，等待自己的邮箱或已接纳用户Steer；超时仅结束等待。`timeout_ms`默认30000、最小10000（较小值上调）、最大3600000（超出拒绝）。仅编辑草稿或UI Queue不打断等待。协调Future不占仓库工作线程名额，仍受批次并发和取消规则约束。

每个进程内邮箱默认128项，正文最多64KiB，消息ID最多256字节；满额明确拒绝。去重包含所有待处理ID与最近1024个已接受ID，不承诺无限期或跨重启去重。普通消息、触发输入和结果均带来源；接收、记录和进入请求是三个不同事实。自动结果通知尽力交付，父方空闲时保留到下一次执行；未消费邮箱不保证重启保留。

受管子方可使用父方配置中已启用的 [MCP 服务和工具](mcp-client.md)。委派消息不需要携带凭据。服务连接按会话独立建立，因此同一已启用的 STDIO 服务可能有多个受管进程。子方关闭或卸载时清理自己的连接。重新派工按当前配置发现工具，已撤回的权限不会因恢复历史而重新获得。

重新打开父会话后，`list_agents`只读发现同仓库、同父Thread的历史子方：未加载有效身份显示`Unloaded`、`loaded: false`，不占容量。`followup_task`重新准入后恢复同Thread与新Session，提交本次要求；不会重放旧工作或未消费邮箱。普通消息对未加载子方报`SubagentUnloaded`，中断不加载；关闭可以直接持久关闭未加载身份。永久关闭不再列出，后续派工报`SubagentClosed`。名称歧义时须改用子Thread ID。

恢复绑定创建时的profile，从当前配置解析service、model、protocol及认证；保存的模型身份说明历史，不阻止同profile采用合法新设置。配置缺失明确失败，不回退到父模型。每个新Turn实际执行前按[模型服务契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md#接入生命周期与按轮刷新)读取配置，当前Turn不刷新。保存的reasoning按当前服务规则重新校验后装配；基础profile的service_default或后来界面偏好不覆盖子方冻结设置，也不因它们与保存值不同而误报模型变化。M1至M3子日志缺少持久关闭事实，显示`Unavailable`及`LegacyLifecycleUnknown`；历史仍可读，但不能作为可恢复身份。已知子方的损坏历史或元数据也不可恢复。这里只描述源码能力，日常安装是否包含M4以STATUS为准。

## 责任和兼容

`src/subagent_tools/view.rs`的`CollaborationView::list/read`提供父级范围内的类型化只读列表与显示快照，和工具列表共用`merge_children`。初始任务从自身输入事实取得，模型从已知身份取得；首次取得的任务可缓存，诊断失败可刷新恢复。`ThreadReadHandle`保留活跃写方的提交水位，查看不改变驻留、邮箱、审批或执行状态。相关责任见[交互架构](../docs/architecture/interaction.md#read-only-collaboration-routes)。

子方可以使用应用装配的受控编辑及命令能力，仓库读取工具保持只读。`ChildTools::prepare_in_context`向底层传递真实调用上下文，单次及累计差异按子Thread/Session/Turn归属；父方get_turn_diff不汇总子方编辑，新Turn从空累计。共享工作区文件不因Turn结束而消失。

多Agent编码复用现有委派、消息、补丁与命令入口：主方安排文件分工、回读实际结果并执行组合测试。模型任务并行不意味着写入同时获准；Exclusive只约束工具Call，补丁匹配也不是整文件版本锁。不提供自动合并、任务级文件锁或每次spawn自动worktree。试用见[编码集成指南](../docs/guides/multi-agent-coding-testing.md)。

M3增加`interrupt_agent`与`close_agent`，均接受`target`（直接子ID或名称），父方共七个协作工具。中断回执含`previous_state`与`interrupt_requested`：状态在请求时取得，是否发出请求不代表取消已完成；空闲中断无副作用，保留身份、历史与驻留容量，后续followup串行继续。关闭先禁止输入，驱动退出后返回`closed: true`并释放驻留容量，保留历史；取消等待不撤销已接纳关闭。关闭中的子方显示Closing，已收口子方不再列出，后续创建会清理其登记；旧ID不能继续派工。遗留同步工具仍由应用监督，实际退出前保留所属普通执行保护。

- `src/subagents.rs`：容量、身份、独立执行、连续派工、来源结果和运行时收口。父Turn结束/取消不停止子方；应用关闭协作会话则禁止新创建并停止子方。
- `src/collaboration_input.rs`：有界收件箱、去重和活动通知；公共Agent独占History提交，并在请求实际开始时反馈输入覆盖。协作记录恢复为明确来源，不显示为真人用户输入。
- `src/subagent_context.rs`：背景过滤；`src/thread_store.rs`和`thread_store/projection.rs`：来源及背景持久化。普通日志schema 1保持，子日志schema 2由旧二进制明确拒绝。恢复重建历史投影，不恢复活动句柄或邮箱。
- `src/subagent_catalog.rs`：受仓库及父身份约束的关系发现、模型身份与生命周期sidecar。发现只读；关闭未加载身份须取得Thread锁，永久关闭在停止运行体前持久化。`src/subagent_tools/recovery.rs`组合发现、模型身份校验和显式继续；运行时登记空闲恢复体后才接纳本次触发。
- `src/model_runtime.rs`：生产模型配置、同仓库绑定与宿主权限、编辑/命令工具装配、共享工具域及`workspace/subagents/`受控存储。普通会话目录不枚举子文件。
- `src/subagent_tools.rs`：七个父工具、两个子通信工具及应用协作组所有者。`src/main.rs`按实际父Thread切换收口；同Thread换模型保留组及邮箱，切换失败不关闭原组。正常/错误退出均收口；shutdown后拒绝迟到请求。实际模型HTTP、压缩及文件访问仍由原模块负责。

## 验证入口与影响面

只读界面涉及`src/thread_store/read_tests.rs`的活跃水位、部分尾行、失败写入、checkpoint与无虚拟修复展示；`src/subagent_tools/view.rs`中的`unloaded_view_reads_own_task_without_loading_repairing_or_consuming_inbox`、`offline_to_resident_race_rechecks_watermark_for_list_and_detail`、`replaced_resident_writer_supersedes_a_frozen_old_handle`及具体生命周期诊断测试核对应用边界。`src/tui/collaboration_tests.rs`中的`collaboration_navigation_preserves_parent_and_is_readonly`、`collaboration_committed_snapshot_has_source_and_no_synthetic_recovery_or_running_tool`及阅读状态测试承接界面边界。此处列出代码与回归入口，不代表本轮执行通过或用户已验收；批次结果和体验状态仍归STATUS及[交付记录](../docs/archive/2026-11-10-subagent-collaboration-ui-delivery.md)。

编码集成定向入口：`src/subagent_tools/coding_tests.rs`通过本地HTTP驱动真实父子应用，验证同时运行、编辑、来源回流、父子持久Call/Output、子差异scope及followup新Turn空累计；`tests/multi_agent_patch_conflicts.rs`在库层验证相同前像冲突/回读修正、非重叠上下文和同权限快照，不能替代生产spawn继承证据。Windows显式原生`native_coding_tests::native_parent_detects_child_schema_mismatch_then_delegates_repair_and_rechecks`串联子方编辑、父MXC检查exit7、followup修正和重新检查exit0。技术结果见[交付记录](../docs/archive/2026-11-03-multi-agent-coding-validation.md)，真实模型案例、用户理解确认和覆盖限制见[体验与收口](../docs/archive/2026-11-03-multi-agent-coding-experience.md)。

`tests/subagent_creation.rs`以gate覆盖独立执行、父子取消、容量与失败清理；`src/subagents.rs`覆盖初始写入失败、启动前取消不借旧轮次、初次及后续采样 panic 保留真实轮次与触发归属；`src/agent/turn_preparation_tests.rs`核对模型请求准备和实际采样之间的取消不会误标邮箱覆盖。`src/thread_store/subagent_tests.rs`覆盖背景过滤、恢复、checkpoint、schema兼容与非法来源。`tests/model_tool_specs.rs`覆盖实际准入时的父历史上下文及旧工具兼容。

`src/subagent_tools.rs`测试通过本地HTTP gate调用ProductionModel，证明子模型尚未返回时父方已经继续、创建只有一次Output、子文件不进入普通目录，以及禁用/无效profile/关闭后创建不产生子文件。`app_config`与`model_runtime`测试覆盖容量解析与保留、独立装配、仓库和路径边界。没有调用外部收费模型；这些证据不等于用户已试用完整协作功能。

M2定向入口：`tests/collaboration_input.rs`验证消息与请求覆盖、收尾和持久边界；`tests/subagent_messaging.rs`验证空闲/忙时输入、接续及失败来源；`tests/coordination_tools.rs`验证协调Future容量隔离与取消。应用测试验证父等待时子方在工具容量1下实际读文件、结果进入父方后续请求、Steer打断wait、子工具权限，以及同父保留/换父关闭。实际TUI分支与既有ModelRuntime切换/回退测试共同支撑接线，不把owner测试冒称完整UI手工验收。

修改创建ACK、工具准入、History投影、存储schema、模型配置或会话生命周期时，须复核上述测试，并保持既有单Agent回归。全量回归批次与技术交付结果见STATUS。

M3验证入口：`tests/subagent_lifecycle.rs`固定中断后立即派工、关闭等待丢弃、重复关闭及遗留工具容量；`src/subagent_tools/lifecycle_tests.rs`通过实际模型工具循环与本地HTTP服务验证中断/追问/关闭、身份限制、历史保留和名额复用。取消关闭等待后协作组锁仍可取得，已接纳关闭继续由运行时收口。

M4验证入口：`tests/subagent_catalog.rs`覆盖发现、父归属、坏记录、占用关闭和legacy；`tests/subagent_restoration.rs`覆盖空闲恢复、容量、无自动执行与新来源。`model_runtime`测试固定profile/父子身份与恢复边界，并以未闭合Turn及未配对Call证明发现不写入、显式修复一次、真实输出保留。`src/subagent_tools/recovery_tests.rs`用本地HTTP验证重开→发现→同历史跟进→关闭不复活，以及满额拒绝、不调用模型和原profile采用新模型（`recovered_child_uses_current_configuration_for_its_saved_profile`）。

其中`recovery_preserves_effective_reasoning_instead_of_profile_default`固定基础profile为service_default、创建快照为显式推理档位，验证恢复后的真实请求仍用保存档位、保留历史且使用新Session；旧实现会返回SubagentModelChanged。另验证不受当前服务支持的保存档位不能绕过配置校验。
