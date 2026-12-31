# 子 Agent 协作

## 当前能力与入口

普通受管父会话及按完整 ID 恢复的根会话通过 `SubagentTools` 使用协作工具。子方只有对父通信与等待能力。根 TUI 使用 `/agents`、`Ctrl+G` 或底部摘要[只读查看](#界面与证据)直接子方，导航见 [TUI 能力](tui-conversation.md#子方协作只读查看)。resume 仅在工作区分区查找根对话，不递归打开子 Thread。验证及用户验收见[当前状态](../docs/STATUS.md)。

| 工具 | 职责 |
| --- | --- |
| `spawn_agent` | 创建直接子方并提交初始输入；可显式 worktree 隔离 |
| `manage_worktree` | 查看受管 checkout、diff、显式合入与安全清理 |
| `send_message` | 普通消息；空闲接收方不自动执行，未加载子方不隐式恢复 |
| `followup_task` | 触发执行、追加输入或显式恢复未加载子方 |
| `list_agents` | 查看直接子方的驻留状态与可发现历史关系 |
| `wait_agent` | 等待调用方协作活动或超时 |
| `interrupt_agent` | 请求中断当前执行，保留子身份 |
| `close_agent` | 永久关闭身份；不把普通驻留卸载视为关闭 |

## 行为规则

父方按直接子 Thread ID 或名称指定 `target`。子方只能向 `parent` 或父 Thread ID 发送消息。创建和续派的接收回执、输入真正进入模型请求、协作结果通知与父方集成验收分别判断。

### 身份与创建

`spawn_agent` 要求 `task_name`、`message`，可选 `fork_turns`、`model_profile` 和 `isolation: "worktree"`。

- 子 Agent 是独立 Thread，拥有自己的 Session、Turn、History，复用公共 Agent 循环。只开放父方与多个直接子方，不开放递归创建与兄弟自由派工。
- 创建包含初始触发输入。成功表示必要的子身份、关系和初始输入记录完成，执行已交给运行时负责；不表示模型已读或业务完成。创建 Call 只有一个 Output，终结结果通过后续协作通知返回。
- 创建期间预留容量，初始化失败清理资源，不留下可调度半成品。已形成的持久事实不伪装为未发生；尚未建立持久创建协议的内部增量不得作为生产入口开放。
- 默认子方沿用父方规范化Repository Binding；显式 worktree 时改为对应隔离路径（保留子目录范围），仓库工具保持只读职责，命令继承父宿主的版本化权限策略，见[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)。父子共享监督和审批 broker，具体批准／缓存仍属各自 Session；显式配置与真实资源容量仍由各自既有机制执行。运行中切档使子方后续动作同步重审；父会话重建且资源基线变化时先关闭旧协作组，避免旧子方保留更宽权限。
- 同一父子会话组的权限持久owner是根Thread，不因子方创建／装配改成子路径；子方继续或恢复采用父方当时模式，不以旧子方副本覆盖当前父策略。根Thread保存／恢复与缺失元数据时的执行准入见[持久契约](../docs/contracts/PERSISTENCE_CONTRACT.md#thread权限模式)。
- 应用子方也装配受控 `apply_patch` 和 `get_turn_diff`，遵守[编辑规则](coding-edits.md#行为规则)。`ChildTools::prepare_in_context` 须转交真实 ToolCallContext，编辑回执与累计差异使用子方自己的Thread/Session/Turn；新Turn重新累计，不能退化为直接库调用scope。父方累计差异不自动合并子方变化；默认子方修改保留在共享磁盘，显式隔离子方修改保留在受管 checkout，须显式合入。

### 背景与模型

- 新建子方时，省略 `fork_turns` 等同于 `none`，不复制父方聊天背景；派工内容仍由 `message` 提供。显式 `all` 才继承创建时可用上下文的过滤快照，不恢复压缩前原文，不持续同步父方后续消息。既有子方保留已记录的背景。
- 保留用户消息、助手回答及有效压缩背景，过滤推理和普通工具 Call/Output；明确祖先背景与子方身份边界。背景不成为子方新授权，不携带活动工具句柄。
- 受管子会话使用父方同一受信配置来源和权限上限。委派消息无需携带凭据，同一 STDIO 服务可能有多个受管进程。MCP 目录、连接、资源引用和单次批准按各自 Session 绑定。子方恢复后重新发现当前许可的服务，调用前复核撤权。关闭或卸载时等待本会话的连接清理，不关闭父方或其他子方的连接。见 [MCP 规则](mcp-client.md#行为规则)。
- 父方[World State](world-state.md#行为规则)从祖先背景中排除；子方以自己的真实宿主来源建立状态，不把父方权限说明当作子方授权，all/none不改变此边界。
- Skills目录也由子方独立发现和同步，不复制父目录基线、刷新worker或Turn显式授权；all仍可继承方法正文/历史使用线索。具体边界见[Skills规则](skills-local-packages.md#提交恢复与子方)。
- 默认继承父方有效模型配置；允许在现有接入能力内显式选择模型及支持的推理设置，校验后装配。不提供角色注册与配置体系。

### 容量

- 应用 `config.json` 顶层[配置示例](../config.example.json)为 `"subagents": { "max_agents": 4 }`。默认 4，0禁用，必须为非负整数；父方不计入，不放进模型profile。应用启动读取并冻结，修改后重启生效；模型切换、配置重载不改变当前上限。
- 运行位计入已准入首轮、已接纳将启动的续派及实际活动轮；同一子方忙时追加不增第二席。真实终态才释放运行位，不等底层无关资源的清理回执。历史文件不占名额，恢复时仍重新准入。
- 驻留数沿用同一上限，空闲驻留仅占驻留位。触及驻留上限时，只卸载有真实持久终态、邮箱为空且没有待投递命令完成事实、未读命令输出、活命令、待审批或工具 worker 的子方；先封口并等待原 writer 退出，才恢复其他身份。卸载保原身份和历史，不等于 close。
- 真运行满返回 `SubagentCapacityReached`；有运行席但无法安全回收驻留，返回 `SubagentResidentsPinned`。均不先接收任务再隐式排队，不停止旧任务。取消等待不表示底层工具退出，遗留资源仍由原 owner 监督。

### 通信与执行

`send_message` 与 `followup_task` 接受 `target` 及 `message`。每个进程内邮箱默认128项，正文最多64KiB，消息ID最多256字节；满额明确拒绝。去重包含所有待处理ID与最近1024个已接受ID，不承诺无限期或跨重启去重。普通消息、触发输入和结果均带来源；接收、记录和进入请求是三个不同事实。

`wait_agent`无目标参数，等待自己的邮箱或已接纳用户Steer；超时仅结束等待。`timeout_ms`默认30000、最小10000（较小值上调）、最大3600000（超出拒绝）。仅编辑草稿或UI Queue不打断等待。协调Future不占仓库工作线程名额，仍受批次并发和取消规则约束。

- 普通消息空闲时保留、不启动；触发消息空闲时启动，忙时在安全边界进入当前执行。同一子方最多一个活动Turn。
- 普通消息在最终答复附近到达时留待下一次执行，不迫使重新生成。触发输入在正常安全边界纳入当前执行；极晚未进入请求的要求接续下一Turn，已记录内容不重复追加。不重放已进入失败请求的工作；实例不可执行时先关闭准入，再明确收口未履行触发。
- 创建回执给出已记录的 `trigger_id`；续派回执给出原子方 ID 和 `trigger_id`（等于 `message_id`），`delivery: admitted` 只表示接收。父方的终态通知用同一 `trigger_ids`，有证据才分别报 `recorded_trigger_ids` 和 `sampled_trigger_ids`；采样开始不表示提供商已收到或模型理解。收尾极晚的尚未采样触发接续下一轮；永久关闭中被明确放弃的触发不伪作完成。
- `list_agents` 只返回生命周期及最近终结通知的准入结果，不能据此推断业务进度或父方已读。
- 成功、失败和中断结果保留子Thread/Turn来源，通知采用尽力交付。不增加可靠消息确认、自动补投或跨重启邮箱保证；通知失败不改写执行事实。
- 子轮失败回执可保留工具可辨识的固定模型错误分类（例如 `model_rate_limited` 与 `model_quota_exhausted`）；不携带上游报文。可选 `last_persisted_tool_step` 仅标记本轮最近已完整写入工具结果的 Step（可含失败结果），不表示工具或任务完成，也不自动恢复或重放。
- 最新结构化续派在模型输入可辨为当前任务；旧任务保留在历史，其任务内限制不继续绑定新任务。文本不提升宿主权限、项目规则或身份。使用Thread、Turn与既有消息身份关联，不新增业务任务实体、另一份任务ID或任务查询系统。
- 模型和普通工具工作默认可在父子间并行；同一 Step 的受控编辑按工具能力准入，同一 Thread 的遗留执行仍保留互斥。仅显式共享容量沿用域保护。Exclusive 不等于跨 Agent 文件分工或整文件版本锁。调度冲突与补丁上下文冲突分别报告，不自动排队/重放。回读后生成新补丁属于新的模型Call。
- 子方报告属于有来源的Agent内容，不替代磁盘结果或组合检查。父方承担分工与最终集成：按实际文件及检查输出判断是否继续修正；不从“两个子方均完成”推导整体通过，不提供隐式自动合并或任务级文件锁；worktree 仅在显式 isolation 时创建，合入须显式调用。试用见[编码集成指南](../docs/guides/multi-agent-coding-testing.md)。

### 生命周期与恢复

- 父Turn正常结束或取消均不自动取消子方；子方终态结果（`kind: result`）到达空闲父方时自动启动 Regular Turn 消费协作邮箱，无需初始用户正文。普通 `message` 仍只留存、不唤醒；活动 Turn 不被打断，也不并行创建另一 Turn。已采样结果不重复唤醒，收尾时仅记录但尚未采样的结果留待空闲后处理；同一批结果的自动唤醒失败或取消不自动重试。
- TUI/直接 STDIO 的空闲执行者按上述事实自动接续。桌面在同一写入连接内沿用命令完成的空闲协调：Rust 只公布当前子结果可接续，桌面先处理原有队列、持久化中的输入和编辑，再为当前空闲会话申请；Rust 重新验证当前会话与结果事实后才接纳。正在进行的正常轮仍可自行消费它，已过期申请不会启动第二轮。换模型重建会话端口不会重试同一批已尝试结果，只有新的终态可以再次触发；记录已尝试不等于送入模型或承诺跨重启持久化。
- 切换父 Thread 时收口当前协作运行体，保留历史和身份供显式继续。应用正常退出请求停止当前协作组并有界收口；异常退出后的未完成执行如实恢复为中断或未知。
- 同一父Thread换模型保留协作组、邮箱和已有子模型，新创建按当时父配置装配。切换失败仍留原Thread时不得停止原组；实际离开父Thread或退出才收口。收件箱入队不承诺持久化，已进入接收方History的协作内容保留来源事实。
- `interrupt_agent(target)` 返回请求时的 `previous_state` 和 `interrupt_requested`，只请求停止当前执行，保留子身份；请求返回不等于清理完成。再次派工不受旧执行迟到事件污染。
- 中断空闲子方不启动执行；中断与正常完成竞争时不改写已提交结果。后续followup沿用已有输入机制，由同一驱动在旧Turn结束后串行处理，中断请求不绑定未来Turn。
- 显式关闭释放登记及运行资源，保留历史；关闭身份不再派工，需要新协作者时创建新身份。
- `close_agent(target)` 先禁止新输入，关闭中显示 `Closing`，完成驱动收口后返回 `closed: true` 并释放驻留名额，后续创建会清理旧登记；取消关闭工具的等待不撤销已接纳关闭，运行时保留收口责任。关闭等待不阻塞其他子方通信。驻留名额释放不承诺远端请求或遗留同步工具停止，遗留工作仍由共享监督域追踪；如实反映所属资源的占用和回收。
- 恢复保留已记录关系和Thread事实，显式继续才重建运行体；不静默重放旧工作，不恢复活动句柄，不保证运行时未消费邮箱跨重启存活。

### 持久关系与显式继续

- `list_agents`合并当前驻留与同仓库、同父Thread的历史关系。有效未加载子方显示`Unloaded`及`loaded: false`，不占容量；发现不修复历史、不启动模型、不重投结果。永久关闭身份不列出；已知关系的损坏历史显示`Unavailable`。
- `followup_task`恢复前重新准入容量，沿用子Thread、创建新Session，再提交本次带父方来源的触发输入，不重放旧工作。`send_message`对未加载子方返回`SubagentUnloaded`；`interrupt_agent`不加载，返回未请求中断；`close_agent`可以直接关闭未加载子方。
- 创建时保存profile、service、model、protocol及实际生效的reasoning，不保存凭据。恢复从当前配置解析原profile；缺失返回`SubagentModelUnavailable`；同profile的service/model/protocol使用当前配置，历史投影仍须有效，不凭过去模型身份拒绝合法配置更新。reasoning沿用子方保存值，重新按当前服务规则校验；不可用则拒绝，不套用基础profile默认值、后来界面偏好或父方设置，不回退到父方模型。已加载子方也在[每次真正执行新 Turn 前](model-services.md#接入生命周期与按轮刷新)重读配置与认证，忙时当前Turn保持快照，不在消息入队时冻结下一轮。审批由父宿主broker管理，各Session按本轮模型独立绑定reviewer而不取消其他会话pending；恢复创建独立审批Session，不恢复具体动作批准或缓存；正在运行的子方下一动作消费父策略版本，关闭子方撤销其待审请求，不能误取消父Turn。
- 生命周期sidecar先持久保存永久关闭意图，再停止驻留驱动。持久化失败不得报告关闭成功。关闭未加载子方先取得独占Thread锁；切换父会话与退出只卸载，不写永久关闭。关闭身份后续派工返回`SubagentClosed`。
- M1至M3日志缺少可信关闭事实，显示 `Unavailable` 及 `LegacyLifecycleUnknown`，可读历史但不可恢复；M4元数据缺失或损坏也不推定为开放身份。
- 名称对应多个可发现子方时返回`AmbiguousSubagentUseId`，调用方须使用明确子Thread ID。

### 界面与证据

协作只读界面只发现当前父Thread、同仓库的直接子方，按子Thread ID查看列表、生命周期、活动及子对话历史；名称可重复，不作为查看身份。查看不创建或恢复子Session、不占驻留名额、不消费邮箱、不触发执行或补投结果。未加载与不可用分开，读取诊断不覆盖已有实时生命周期；关闭完成的身份从列表移除，已经打开的只读内容可以保留并依据实际关闭事实标明关闭。列表缺席或读取失败本身不证明永久关闭，应保留已读快照并标记不可用及具体诊断。

初始任务来自子方自身的初始派工事实，不以继承的父背景或重复名称代替；模型信息只来自实际已知运行或保存身份。没有来源的字段省略或标为未知，不编造进度、摘要或相对活动时间。显示状态和已记录活动不证明业务完成或父方已读。

界面入口与导航归[界面契约](tui-conversation.md#read-only-collaboration-navigation)，提交水位及无修复读取归[持久契约](../docs/contracts/PERSISTENCE_CONTRACT.md#只读展示快照)。UI不提供对子方直接输入、派工、中断、关闭、恢复或模型切换；执行及跨重启显式继续仍经父方既有协作工具，查看历史不触发恢复。子Thread不列入普通用户会话目录，不能作为可独立派工的根聊天打开。新增人工控制须另行明确执行归属、确认及失败边界。多窗口及后台生命周期继续按[DEFERRED](../docs/DEFERRED.md)分别处理。

## 责任和兼容

`src/subagent_tools/view.rs`的`CollaborationView::list/read`提供父级范围内的类型化只读列表与显示快照，和工具列表共用`merge_children`。首次取得的任务可缓存，诊断失败可刷新恢复。`ThreadReadHandle`保留活跃写方的提交水位，查看不改变驻留、邮箱、审批或执行状态。相关责任见[交互架构](../docs/architecture/interaction.md#read-only-collaboration-routes)。

- `src/subagents.rs`：`SubagentRuntime` 拥有常驻子驱动，处理容量、身份、独立执行、连续派工、来源结果和运行时收口。
- `src/collaboration_input.rs`：有界收件箱、去重和活动通知；公共 Agent 独占 History 提交并在实际请求开始时反馈输入覆盖。协作记录恢复为明确来源，不显示为真人用户输入。
- `src/subagent_context.rs`：背景过滤；`src/thread_store.rs` 和 `src/thread_store/projection.rs` 处理来源与背景持久化。普通日志 schema 1 保持，子日志 schema 2 由旧二进制明确拒绝。
- `src/subagent_catalog.rs`：父子关系发现、模型身份和生命周期 sidecar。`src/subagent_tools/recovery.rs` 组合发现、模型身份校验和显式继续；运行时登记空闲恢复体后才接纳本次触发。
- `src/model_runtime.rs`：生产模型、仓库绑定与宿主权限、编辑/命令工具装配、共享工具域及 `workspace/subagents/` 受控存储。
- `src/subagent_tools.rs`：父子工具及应用协作组所有者。`src/main.rs` 按实际父 Thread 切换收口，正常或错误退出均停止协作组，关闭后拒绝迟到请求。实际模型 HTTP、压缩及文件访问仍由原模块负责。

## 验证入口与影响面

使用可控模型、请求捕获和 gate 验证异步创建、独立历史、权限、容量、失败清理、收尾竞争、迟到事件与恢复。真实模型体验不能替代确定性证据。

结果唤醒见 `src/application_host/tests.rs` 的 `collaboration_result_at_turn_finishing_wakes_once_without_duplicate_history`、`cancelled_collaboration_wake_does_not_retry_until_another_result_arrives`，以及 `src/app_server/collaboration_tests.rs` 的 STDIO 用例。

只读界面涉及`src/thread_store/read_tests.rs`的活跃水位、部分尾行、失败写入、checkpoint与无虚拟修复展示；`src/subagent_tools/view.rs`中的`unloaded_view_reads_own_task_without_loading_repairing_or_consuming_inbox`、`offline_to_resident_race_rechecks_watermark_for_list_and_detail`、`replaced_resident_writer_supersedes_a_frozen_old_handle`及具体生命周期诊断测试核对应用边界。`src/tui/collaboration_tests.rs`中的`collaboration_navigation_preserves_parent_and_is_readonly`、`collaboration_committed_snapshot_has_source_and_no_synthetic_recovery_or_running_tool`及阅读状态测试承接界面边界。此处列出代码与回归入口，不代表本轮执行通过或用户已验收；批次结果和体验状态仍归STATUS及[交付记录](../docs/archive/2026-11-10-subagent-collaboration-ui-delivery.md)。

编码集成定向入口：`src/subagent_tools/coding_tests.rs`通过本地HTTP驱动真实父子应用，验证同时运行、编辑、来源回流、父子持久Call/Output、子差异scope及followup新Turn空累计；`tests/multi_agent_patch_conflicts.rs`在库层验证相同前像冲突/回读修正、非重叠上下文和同权限快照，不能替代生产spawn继承证据。Windows显式原生`native_coding_tests::native_parent_detects_child_schema_mismatch_then_delegates_repair_and_rechecks`串联子方编辑、父MXC检查exit7、followup修正和重新检查exit0。技术结果见[交付记录](../docs/archive/2026-11-03-multi-agent-coding-validation.md)，真实模型案例、用户理解确认和覆盖限制见[体验与收口](../docs/archive/2026-11-03-multi-agent-coding-experience.md)。

`tests/subagent_creation.rs`以gate覆盖独立执行、父子取消、容量与失败清理；`src/subagents.rs`覆盖初始写入失败、启动前取消不借旧轮次、初次及后续采样 panic 保留真实轮次与触发归属；`src/agent/turn_preparation_tests.rs`核对模型请求准备和实际采样之间的取消不会误标邮箱覆盖。`src/thread_store/subagent_tests.rs`覆盖背景过滤、恢复、checkpoint、schema兼容与非法来源。`tests/model_tool_specs.rs`覆盖实际准入时的父历史上下文及旧工具兼容。

`src/subagent_tools.rs`测试通过本地HTTP gate调用ProductionModel，证明子模型尚未返回时父方已经继续、创建只有一次Output、子文件不进入普通目录，以及禁用/无效profile/关闭后创建不产生子文件。`app_config`与`model_runtime`测试覆盖容量解析与保留、独立装配、仓库和路径边界。没有调用外部收费模型；这些证据不等于用户已试用完整协作功能。

消息与等待：`tests/collaboration_input.rs`验证消息与请求覆盖、收尾和持久边界；`tests/subagent_messaging.rs`验证空闲/忙时输入、接续及失败来源；`tests/coordination_tools.rs`验证协调Future容量隔离与取消。应用测试验证父等待时子方在工具容量1下实际读文件、结果进入父方后续请求、Steer打断wait、子工具权限，以及同父保留/换父关闭。实际TUI分支与既有ModelRuntime切换/回退测试共同支撑接线，不把owner测试冒称完整UI手工验收。

修改创建ACK、工具准入、History投影、存储schema、模型配置或会话生命周期时，须复核上述测试，并保持既有单Agent回归。

中断与关闭：`tests/subagent_lifecycle.rs`固定中断后立即派工、关闭等待丢弃、重复关闭及遗留工具容量；`src/subagent_tools/lifecycle_tests.rs`通过实际模型工具循环与本地HTTP服务验证中断/追问/关闭、身份限制、历史保留和名额复用。取消关闭等待后协作组锁仍可取得，已接纳关闭继续由运行时收口。

发现与恢复：`tests/subagent_catalog.rs`覆盖发现、父归属、坏记录、占用关闭和legacy；`tests/subagent_restoration.rs`覆盖空闲恢复、容量、无自动执行与新来源。`model_runtime`测试固定profile/父子身份与恢复边界，并以未闭合Turn及未配对Call证明发现不写入、显式修复一次、真实输出保留。`src/subagent_tools/recovery_tests.rs`用本地HTTP验证重开→发现→同历史跟进→关闭不复活，以及满额拒绝、不调用模型和原profile采用新模型（`recovered_child_uses_current_configuration_for_its_saved_profile`）。

其中`recovery_preserves_effective_reasoning_instead_of_profile_default`固定基础profile为service_default、创建快照为显式推理档位，验证恢复后的真实请求仍用保存档位、保留历史且使用新Session；旧实现会返回SubagentModelChanged。另验证不受当前服务支持的保存档位不能绕过配置校验。

## 显式 Worktree 隔离

行为与操作见[受管 Worktree](../docs/guides/worktrees.md)和[持久契约](../docs/contracts/PERSISTENCE_CONTRACT.md#受管-worktree-与会话绑定)。dirty父工作区可创建；默认受限权限及命令cwd重绑定，FullAccess仍保持用户所选权限，不承诺强沙箱。无净改动子轮收尾回收，实际改动保留并结构化通知父方。后台执行尚未收束则保留。父方 `manage_worktree` 合入拒绝运行子方或未收束后台命令，保留空闲身份供续派；Git三方冲突不改变目标，真实成果不由清理入口删除。

回归：`src/worktrees/tests.rs` 与 `src/subagent_tools/worktree_tests.rs`，包括实际生产子方装配、dirty继承、编辑只发生在隔离目录、终态、合入和清理后历史/续派。
