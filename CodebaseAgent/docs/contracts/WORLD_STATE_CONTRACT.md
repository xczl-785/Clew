# World State Contract

本文拥有宿主状态的同步、身份与接纳语义；核心循环见[行为总入口](BEHAVIOR_CONTRACT.md)，持久格式与checkpoint见[持久恢复契约](PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)。当前实现与验证入口见[能力说明](../capabilities/world-state.md)，活动进度及用户验收只看[STATUS](../STATUS.md)。

## 状态来源与范围

World State 描述宿主当前可核实的环境、限制和可用能力。宿主继续决定工具执行资格。状态包含 environment、permissions、capabilities、skill_catalog，以及适用时的结构化工具目录和旧窗口的 MCP 可用性提示。

- environment当前只包含绑定工作区和宿主平台。绑定工作区不等于shell当前目录；当前没有完整发布shell、cwd、日期或任意环境变量。
- permissions来自当前有效权限，包含原摘要及readwrite、readonly、denied完整路径清单和include_temp。不能只用条目数量判断路径变化；网络等已有权限含义继续由原权限来源决定。
- capabilities保留原工具上下文中的网页引用/外部资料边界、编辑和命令能力说明，不因迁移载体删掉这些指导。ToolSpec仍由原工具装配提供。
- skill_catalog由Agent组合当前SkillsSession的稳定目录视图；完整性、last-good、当前禁用、预算省略和刷新语义唯一见[Skills契约](SKILLS_CONTRACT.md#发现监控与刷新接纳)。目录是元信息，不自动携带或重注入方法正文。
- 工具目录捕获模型可见的工具名、说明和参数 schema，按稳定名称比较。初始基线声明当前目录，后续只提交新增、同名声明变化和撤回。声明顺序与发来的目录顺序无关。一次提交同时保存当前完整目录及本次增量，重放以持久基线复核增量。

固定编码instructions不再拼接这些动态说明。[项目规则](PROJECT_INSTRUCTIONS_CONTRACT.md)仍经instruction_context独立投影，尚未迁入World State。Skills来源监控仅使目录失效，不引入宿主权限配置热加载或权限切换。无有效权限但仍提供旧permission_context的库执行器将该说明作为permissions发布；完全没有状态来源且没有保留基线时不增加空bootstrap。

## 分区更新与保留基线

当前快照、保留上下文中的基线和模型可见说明是不同对象。基线取保留History中最近一次已接纳状态的完整快照，表示已纳入本地上下文，不表示HTTP成功或模型已读。

首次有来源而无基线时发布完整状态；后续只追加变化分区，每个列出的分区以完整新值替代其旧值。未列出分区保持原状态；明确移除的分区用null撤回；全部状态撤回后已知为空仍区别于未知基线。不变时没有新条目，既有历史仍随普通请求保留。来源暂不可观测不能冒充删除，来源所有者负责保留最后可确认状态及可信度；Skills分区可发布带unverified/unavailable的视图，不能把扫描缺项直接当撤回。

生成的分区顺序稳定，文本使用带标签的确定性JSON并转义标签分隔字符。宿主说明表达当前环境、约束和能力，嵌入路径与引用的外部文字仍是数据。当前采用分区整体替代，不实现字段级diff；每次更新同时保留完整快照用于恢复，模型正文只包含本次变化。

## 请求准备与接纳

新Step在准备完整ModelRequest时采集来源，将候选追加到请求历史末尾，保留先前状态、固定instructions、既有工具声明和已记录Call/Output。候选参加完整请求的token估算和规范字节门禁，模型计量包含实际渲染正文与工具增量。

容量检查通过且接纳前取消检查通过后，先持久化同一候选，再追加运行态History。无持久store的库入口直接安装运行态事实。容量拒绝、接纳前取消或写入失败不推进基线；写入失败沿用Session fail-stop。已成功接纳的状态在随后请求失败、取消或中断中保留，不回滚成“未发送”。同一Step普通重试复用冻结请求，不重新采集；见[重试契约](TURN_CONTROL_CONTRACT.md#model-request-retry)。

## 模型身份与派生上下文

History使用专用WorldState条目，不能伪造UserMessage、工具Call/Output或助手回答，也不展示为用户发言。Responses映射为developer消息，Chat按现有兼容映射为system消息，均保持在其历史位置。原生Responses项及工具因果对保持原顺序，不能把状态插入未完成的工具调用批次中间。

Responses 增量窗口把工具定义作为 `additional_tools` 输入项，撤回用宿主追加通知。重复采样保留这些项目的原位置。旧窗口保留已知的顶层工具基线，新工具继续追加。该基线中的工具发生同名声明变化时，追加撤回并拒绝该工具的调用。原定义恢复时追加重新可用的通知，更新后的定义在新窗口声明。已保存的历史更新按各自接纳时的格式回放。

采用固定 MCP 入口的窗口保留 `call_mcp_tool` 顶层声明，将当前 MCP 目录的新增、同名变更和撤回作为宿主消息投影。每次调用须匹配当前请求已发布的工具和运行时目录，并沿用原审批与执行路径。没有原生追加能力或固定入口的已有窗口保留有序基线，通过宿主提示说明新增或变化工具须在新模型窗口声明。自动压缩建立新模型窗口时，按当前目录重建基线。 [MCP 运行时约束](MCP_CONTRACT.md)

compactor可读取已准备请求中的候选状态；生成摘要后，Agent先完成最终Skills使用清单的刷新/核对，再单次捕获当前World State并重建全量状态。该同一快照用于replacement计量、checkpoint和运行态安装，不继续采用压缩前候选，也不在这三个提交步骤之间再次采集。状态置于摘要及已有Skills清单之后，待采样协作输入之前，并与它们共同校验容量。持久checkpoint原子接受这些部分，成功后再替换运行态。管理式显式compact只保留已接纳状态，不采集现场宿主；恢复后下一真实Step再比较当前来源。详见[持久恢复契约](PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)。

自动压缩模型可读取准备候选以生成replacement；这不代表其中新状态已经接纳。压缩请求无执行工具，checkpoint拒绝或失败时不推进状态基线。普通Agent模型采样仍必须在同一候选接纳后开始。

父World State不进入子方祖先背景。子方使用自己的实际宿主装配与保留基线建立状态；背景all/none不改变权限。见[子方契约](SUBAGENT_CONTRACT.md#背景与模型)。新程序读取旧日志但不从旧自然语言猜测精确基线；新事件不承诺被旧二进制识别。

字段级更新与持久快照存储优化分别由[Deferred](../DEFERRED.md#world-state字段级更新)管理；Skills目录按其契约消费通用机制，项目规则迁入及其他来源监控仍由各自专题决定，不随Skills接线而完成。
