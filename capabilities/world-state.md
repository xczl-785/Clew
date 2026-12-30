# 宿主状态（World State）

宿主按分区向模型提供当前环境、权限和可用能力。状态说明不能授予执行权限。核心循环见[共享行为契约](../docs/contracts/BEHAVIOR_CONTRACT.md)，持久格式见[宿主状态与 checkpoint](../docs/contracts/PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)。

## 当前范围与责任

`src/world_state.rs`拥有environment、permissions、capabilities、skill_catalog和工具目录的快照、差异判断及合法性检查。`ToolExecutor::world_state`提供有效权限和工具上下文，`Agent`组合Skills目录，并为支持增量投影的模型窗口捕获实际声明。已有文字说明保持原格式。`/permissions`模式变更由审批宿主生效并在后续快照反映，见[权限来源](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)。

`Agent::project_world_state` 准备候选，`accept_prepared_world_state` 负责接纳。`thread_store` 保存更新和 checkpoint，`model/history_projection` 与 Chat 适配器负责历史投影，`agent/turn_context` 负责压缩时重建，`SubagentOrigin` 隔离父方状态。

## 行为规则

### 状态来源与范围

World State 描述宿主当前可核实的环境、限制和可用能力。宿主继续决定工具执行资格。状态包含 environment、permissions、capabilities、skill_catalog，以及适用时的结构化工具目录和旧窗口的 MCP 可用性提示。

- environment当前只包含绑定工作区和宿主平台。绑定工作区不等于shell当前目录；当前没有完整发布shell、cwd、日期或任意环境变量。
- permissions来自当前有效权限，包含原摘要及readwrite、readonly、denied完整路径清单和include_temp。不能只用条目数量判断路径变化；网络等已有权限含义继续由原权限来源决定。
- capabilities保留原工具上下文中的网页引用/外部资料边界、编辑和命令能力说明，不因迁移载体删掉这些指导。ToolSpec仍由原工具装配提供。
- skill_catalog由Agent组合当前SkillsSession的稳定目录视图；完整性、last-good、当前禁用、预算省略和刷新语义唯一见[Skills规则](skills-local-packages.md#发现监控与刷新接纳)。目录是元信息，不自动携带或重注入方法正文。
- 工具目录捕获模型可见的工具名、说明和参数 schema，按稳定名称比较。初始基线声明当前目录，后续只提交新增、同名声明变化和撤回。声明顺序与发来的目录顺序无关。一次提交同时保存当前完整目录及本次增量，重放以持久基线复核增量。

固定编码instructions不再拼接这些动态说明。[项目规则](project-instructions.md#行为规则)使用独立的类型化版本身份字段；正文只在运行期按经过验证的历史位置作为独立 user 投影，不是宿主 sections，不将正文写进记录。Skills来源监控仅使目录失效，不引入宿主权限配置热加载或权限切换。无有效权限但仍提供旧permission_context的库执行器将该说明作为permissions发布；完全没有状态来源且没有保留基线时不增加空bootstrap。

### 分区更新与保留基线

当前快照、保留上下文中的基线和模型可见说明是不同对象。基线取保留History中最近一次已接纳状态的完整快照，表示已纳入本地上下文，不表示HTTP成功或模型已读。

首次有来源而无基线时发布完整状态；后续只追加变化分区，每个列出的分区以完整新值替代其旧值。未列出分区保持原状态；明确移除的分区用null撤回；全部状态撤回后已知为空仍区别于未知基线。不变时没有新条目，既有历史仍随普通请求保留。来源暂不可观测不能冒充删除，来源所有者负责保留最后可确认状态及可信度；Skills分区可发布带unverified/unavailable的视图，不能把扫描缺项直接当撤回。

生成的分区顺序稳定，文本使用带标签的确定性JSON并转义标签分隔字符。宿主说明表达当前环境、约束和能力，嵌入路径与引用的外部文字仍是数据。当前采用分区整体替代，不实现字段级diff；每次更新同时保留完整快照用于恢复，模型正文只包含本次变化。

### 请求准备与接纳

新Step在准备完整ModelRequest时采集来源，将候选追加到请求历史末尾，保留先前状态、固定instructions、既有工具声明（除下述明示工具基线替换）和已记录Call/Output。候选参加完整请求的token估算和规范字节门禁，模型计量包含实际渲染正文与工具增量。

容量检查通过且接纳前取消检查通过后，先持久化同一候选，再追加运行态History。无持久store的库入口直接安装运行态事实。容量拒绝、接纳前取消或写入失败不推进基线；写入失败沿用Session fail-stop。已成功接纳的状态在随后请求失败、取消或中断中保留，不回滚成“未发送”。同一Step普通重试复用冻结请求，不重新采集；见[重试契约](../docs/contracts/TURN_CONTROL_CONTRACT.md#model-request-retry)。

### 模型身份与派生上下文

History使用专用WorldState条目，不能伪造UserMessage、工具Call/Output或助手回答，也不展示为用户发言。Responses映射为developer消息，Chat按现有兼容映射为system消息，均保持在其历史位置；项目规则版本独立按 user 角色投影，不提升权限。原生Responses项及工具因果对保持原顺序，不能把状态插入未完成的工具调用批次中间。

增量资格由已解析的模型接入决定，见[模型服务管理规则](model-services.md#配置和选择)。它只改变声明编码；不会赋予、撤销或恢复执行权限，不替代现有执行目录与授权校验。

Responses 增量窗口把工具定义作为 `additional_tools` 输入项，撤回用宿主追加通知。重复采样保留这些项目的原位置。旧窗口保留已知的顶层工具基线，新工具继续追加。该基线中的工具发生同名声明变化时，追加撤回并拒绝该工具的调用。原定义恢复时追加重新可用的通知，更新后的定义在新窗口声明。已保存的历史更新按各自接纳时的格式回放。07a 的五个已注册内置文件工具兼容新增可选 `cwd`；旧顶层工具表在最终请求原槽位使用当前声明，不改写已接纳快照、不新增同名第二条，其他固定声明仍按原规则。

采用固定 MCP 入口的窗口保留 `call_mcp_tool` 顶层声明，将当前 MCP 目录的新增、同名变更和撤回作为宿主消息投影。每次调用须匹配当前请求已发布的工具和运行时目录，并沿用原审批与执行路径。在没有原生追加能力/固定入口的已接纳直声明窗口，实际发布的 MCP 新增、撤回或同名变更为顶层工具建立新基线，保留非 MCP 声明和既有 Call/Output 的顺序，不要求用户先压缩。更新必须由同一候选明确标记并通过持久层的单一布局重算。由其他路由继承的混合增量窗口仍沿其历史编码与已知冲突规则；自动压缩则按当前目录建立完整窗口。 [MCP 运行时约束](mcp-client.md#行为规则)

compactor可读取已准备请求中的候选状态；生成摘要后，Agent先完成最终Skills使用清单的刷新/核对，再单次捕获当前World State并重建全量状态。该同一快照用于replacement计量、checkpoint和运行态安装，不继续采用压缩前候选，也不在这三个提交步骤之间再次采集。状态置于摘要及已有Skills清单之后，待采样协作输入之前，并与它们共同校验容量。持久checkpoint原子接受这些部分，成功后再替换运行态。管理式显式compact只保留已接纳状态，不采集现场宿主；恢复后下一真实Step再比较当前来源。详见[持久恢复契约](../docs/contracts/PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)。

自动压缩模型可读取准备候选以生成replacement；这不代表其中新状态已经接纳。压缩请求无执行工具，checkpoint拒绝或失败时不推进状态基线。普通Agent模型采样仍必须在同一候选接纳后开始。

父World State不进入子方祖先背景。子方使用自己的实际宿主装配与保留基线建立状态；背景all/none不改变权限。见[子方规则](subagents.md#背景与模型)。新程序读取旧日志但不从旧自然语言猜测精确基线；新事件不承诺被旧二进制识别。

字段级更新与持久快照存储优化分别由[Deferred](../docs/DEFERRED.md#模型接入协议与上下文候选)管理；Skills目录按其契约消费通用机制，规则正文与权限/目录采用不同留存和投影策略，其他来源监控由各自专题决定，不随Skills接线而完成。

## 回归证据入口

以下是源码中可定位的测试，不在本页宣称已执行或通过数量：

- `src/world_state.rs`：`bootstrap_is_full_and_unchanged_is_noop`、`changed_added_and_withdrawn_sections_are_reported_once_in_order`、`unknown_empty_and_known_empty_have_different_behavior`及渲染/严格反序列化测试。
- `tests/world_state.rs`：`changing_host_state_preserves_fixed_instructions_and_prior_history`、`removal_is_an_explicit_retraction_and_does_not_repeat`、`ordinary_retry_uses_frozen_state_and_next_turn_observes_change`、`capacity_rejection_does_not_accept_candidate_or_advance_baseline`、`accepted_state_survives_failed_turn_recovery_without_becoming_user_content`。
- `src/model/history_projection_tests.rs`：`world_state_is_host_authored_in_actual_custom_and_sdk_wire_requests`、`world_state_changes_append_without_rewriting_wire_prefix_or_tool_declarations`、`world_state_counts_toward_canonical_and_projected_request_capacity`及原生调用因果测试。
- `src/agent/tests/persistence_faults.rs`：`world_state_commit_failure_never_samples_or_installs_the_candidate`；`src/thread_store/world_state_tests.rs`覆盖失败/取消/中断恢复、部分写入、非法作用域与未声明分区变化、原子checkpoint及显式重复压缩。
- `tests/world_state_lifecycle.rs`：自动压缩重建/重开和管理式compact后新Session变化；`src/subagent_context.rs`：`parent_world_state_does_not_become_child_authorization_or_background`。
- `tests/skills_sync.rs`：目录变化追加宿主分区、保持历史前缀，以及原生watch到下一Step的目录更新不注入新正文；Skills的具体证据由其能力页路由。

这些入口证明需要守住的确定性边界；真实模型的缓存指标或人工体验不由离线测试替代。
