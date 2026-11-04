# Skills 本地包与上下文事实

本页描述已验证的本地包、会话准备及上下文事实核心；应用完整交互和真实模型效果不由这些离线证据证明。目标行为见[契约](../contracts/SKILLS_CONTRACT.md)，阶段和下一步只见 [STATUS](../STATUS.md)。

## 入口与职责

`skills::discover_roots` 接收 RepositoryBinding、发现目录、用户目录、LocalDataRoot 与额外根，推导用户/应用/绑定仓库祖先链内的来源，不创建目录；`LocalDataRoot::skills_dir` 统一派生应用目录。

`SkillCatalog::discover` 在条目、深度、候选数和诊断上限内发现包，以规范化 SKILL.md 身份去重。坏包隔离，同名包并存，结果区分完整与不完整。`select_name` 在清单不完整时拒绝判断唯一性；`select_path` 可以在已发现身份中精确选择。禁用和仅显式策略分别处理。

`read_main` 沿发现入口重新读取，复验身份、元信息和当前包策略，返回当前实际文本，不冻结版本。`read_resource` 先复验包，再按包相对路径读取有界文本范围；绝对路径、父目录穿越和包外链接均拒绝。规范化包目录链接可作为获准包入口，包内链接不能扩大范围。

正文和策略各默认最多 64 KiB，引用文件最多 1 MiB、单次正文输出最多 32 KiB/200 行；清单默认最多 512 项且模型候选 JSON 最多 64 KiB。所有数值由 `SkillLimits` 明确提供。会话层按最终 JSON 包装检查工具输出大小；文本上限不能替代完整 Tool Output 或 ModelRequest 容量限制。

`SkillsSession` 维护目录快照和结构化选择，`prepare_explicit` 只在整组读取成功时返回正文，不提前发布权限；`accept_explicit` 校验快照代数后接纳。`read_skill` / `read_skill_resource` 共享包读取边界；仅成功的主正文读取附带使用回执，引用资源读取不冒充方法正文已加载。授权作用域与失败规则以[契约](../contracts/SKILLS_CONTRACT.md#按需读取最新版)为准。

`HistoryEntry::SkillContext` 和成功 `FunctionCallOutput::skill_use` 保存接纳事实；`skill_usage_manifest` 按身份导出最多 128 条、32 KiB 的最近使用线索，并保留裁剪及祖先来源。`JsonlThreadStore` 能原子保存显式正文组、真实工具回执和同时包含使用清单/协作输入的 checkpoint；旧日志不从助手文字猜测使用。Chat/Responses 将正文和清单投影为带标签的方法文本。独立新事件的兼容策略见[契约](../contracts/SKILLS_CONTRACT.md#提交恢复与子方)。

`SubagentOrigin` 的 all 快照提取当前可见方法正文及带祖先来源的使用线索；压缩后不从旧日志复原正文。none 快照不继承。继承背景没有子方 Call/Output，子方压缩后仍能保留来源线索。

应用入口在首次提问前支持 `$` 补全和 `/skills` 打开候选。名称与简述在输入框附近显示，Tab/Enter 接受候选而不发送；可见引用绑定精确身份，整体删除撤销绑定。`/skills manage` 提供启用/禁用、插入和刷新，旧编号命令兼容但不维护独立隐藏选择。预检失败恢复编辑快照，实际读取仍由 Agent 在安全边界复验；Queue/Steer 保留结构化身份，界面恢复保留引用。配置仅保存额外根和按身份禁用覆盖，不改安装包。发现目录随 Thread 保存，恢复时目录缺失或边界改变会报错，不静默切换。

刷新会同步当前候选；请求投影重新核对已有使用清单，不把重启前的 Available 状态当成现在可用。原始历史不改写。管理命令直接压缩 Thread 时没有运行时目录清单，只保留 Unverified 线索，后续 Agent 请求再核验。

## 验证与限制

`agents/openai.yaml` 的 `interface.display_name` / `interface.short_description` 提供可选候选和管理展示，支持按中文显示名或真实名称搜索；插入仍使用真实 `$name`。作者创建/编辑文件后显式刷新，缺失/空字段回退到 SKILL.md，类型/长度/控制字符错误进入发现诊断。展示变更不改变既有结构化选择或模型方法描述。其余元数据保持 [S24-D](../SKILLS_DEFERRED.md) 延期边界。

本机已执行 `cargo test --lib skills:: --offline`，32 项通过，覆盖发现/选择、权限、资源复验、使用清单边界与安全序列化。Windows junction 包入口与包内逃逸有实际测试；Unix 文件符号链接只在对应平台执行，本机未验证。

已执行 `cargo test --lib thread_store --offline`，15 项通过，包括显式/工具正文恢复、压缩后只留线索、checkpoint 失败保留内存、协作输入与清单同条提交、祖先来源、旧日志与故障回归。稳定证据位于 `src/thread_store/skills_tests.rs` 的 `explicit_context_and_tool_receipt_survive_recovery_and_checkpoint`、`skill_checkpoint_commits_pending_collaboration_in_same_record`、`fork_inherits_successful_skill_output_and_compacted_clues_without_child_reads`。

已执行 `cargo test --lib history --offline`，27 项通过；`src/model/history_projection_tests.rs::skill_context_and_usage_are_visible_as_method_text_in_both_protocols` 捕获 Chat/Responses 请求，验证正文和重读提示确实可见，身份元信息安全序列化且不生成虚假工具结果。既有调用因果、原生协议投影及持久失败测试一并通过。

`tests/skills_runtime.rs` 的 8 项测试已通过，覆盖显式与自主请求、取消迟到结果、整组容量拒绝、Steer 失败与后续输入、授权 Turn 边界，以及重启后清理失效线索。`tests/skills_compaction.rs` 的 3 项测试通过真实 Agent 自动压缩控制流验证两次压缩后读取 V2、显式方法删除后停止和来源暂不可用时保留 Unverified 线索。

应用测试覆盖首次输入前目录、保存发现目录、身份策略、输入补全及草稿恢复，批次结果见[输入交互交付](../archive/2026-10-26-skills-composer-delivery.md)；后续元数据与公共消息验证由[实践收口](../archive/2026-10-27-skills-practice-closure.md)路由。阶段批次不作为持续更新的“最新测试总数”。以上为离线行为证据，人工体验及真实样本的边界保留在交付记录。取消拒绝接纳迟到结果，不保证立即中断宿主 I/O。普通本地文件系统非对抗性并发变化的安全假设与现有仓库读取一致，未实现防恶意路径替换的目录句柄能力。

获准的人工恢复样本有/无 Skill 真实对照已通过：同一 gpt-6.1-sol 的两组均给出正确核心事实，有 Skill 组增加一个恢复通知丢失窗口，也多调用两次工具。该单样本只证明真实接入可用及本次观察，不证明稳定质量收益；完整证据见[交付记录](../archive/2026-10-26-skills-integration-delivery.md)。

YAML 采用 `serde_yaml_ng 0.10.0`，新增依赖及其 `unsafe-libyaml 0.2.11` 已锁定；不手写 YAML 子集。[解析器文档](https://docs.rs/serde_yaml_ng/0.10.0/serde_yaml_ng/)只作为使用依据，不作为包策略或工程契约的事实所有者。

### 当前目录的最小缓存友好投影

Skill目录在模型请求中作为环境消息固定放在会话历史之前（CompactionSummary存在时紧随其后），不随工具循环移到新尾部；显式正文准入和压缩容量检查使用相同顺序。目录仍由当前环境重建，不增加持久事件；真实目录变化会使前缀变化。服务端命中效果需独立对照，目录持久基线与变化追加等增强见[延期事项](../SKILLS_DEFERRED.md)。
