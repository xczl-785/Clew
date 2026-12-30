# Skills 本地包、目录同步与上下文事实

使用 `$` 精确选择本地方法，或让模型通过 `read_skill` 读取允许隐式调用的包。技能目录、成功读取的正文、压缩后保留的使用线索是三种不同的事实。实机和用户验收见[当前状态](../docs/STATUS.md)，范围取舍见[历史功能比较](../docs/archive/skills/skills-scope-comparison.md)和[延期事项](../docs/DEFERRED.md)。

## 行为规则

按[来源与身份](#默认来源与身份)发现包，按[输入框显式引用](#输入框显式引用)绑定草稿。选择权限只在当前 Turn 有效；[目录刷新](#发现监控与刷新接纳)不能续权。[压缩](#压缩与失效清理)保留历史线索，后续读取按当前身份和文件重新验证。

## 来源、发现与读取

### 默认来源与身份

默认来源包括用户 `~/.agents/skills`、绑定仓库范围内的 `.agents/skills`、应用数据根的 `~/.clew/skills/`，以及应用自带的 `~/.clew/skills/.system/`；应用根由 `LocalDataRoot` 解析。额外来源通过显式配置接入。系统来源与作者维护的应用来源分开，不改变用户、应用、项目和额外来源的既有范围与同名规则。

`skills::discover_roots`接收RepositoryBinding、发现目录、用户目录、LocalDataRoot与额外根，推导系统内置/用户/应用/绑定仓库祖先链内的来源，不创建目录。发现目录随Thread保存，恢复遇到目录缺失或边界改变明确失败，不静默切换。

`SkillCatalog::discover` 对扫描设置深度、条目和诊断上限，隔离坏包并保留完整性及诊断。按规范化的 SKILL.md 路径去重；不同身份同名并列，不能按名称静默换包。不完整扫描不能证明名称唯一性，精确路径也须按当前观察和策略验证。`read_main`、`read_resource` 复验身份、权限、当前文件和包内路径。包内链接不扩大访问范围，仓库工具仍受 RepositoryBinding 约束，读取 Skill 不授权 Shell、安装、写入或任意文件读取。

`SkillLimits`默认正文与策略各64KiB，引用文件1MiB，单次正文输出32KiB/200行，候选512项，目录JSON 64KiB；发现另有深度、条目及诊断上限。正文输出和目录预算不替代完整Tool Output或ModelRequest容量门禁。YAML复用锁定的`serde_yaml_ng`，不手写子集。

### 系统内置包

CLI、TUI 和 Desktop sidecar 共用 Rust 二进制内置的 `clew-docs`。产品介绍、对话与协作、配置定制、排障四类说明和入口位于 `assets/system-skills/clew-docs/`，由 `src/skills/system.rs` 的 `include_bytes!` 清单显式列入。使用无需开发仓库、单独下载或复制。包内参考文档通过 `read_skill_resource` 按需读取。

纯来源推导不写盘。`SkillCatalog::discover` 在系统来源扫描前调用 `skills::system::install_at`。托管目录为 `LocalDataRoot/skills/.system`，以专属 marker 标识所有权和内置内容指纹；内容未变时不重写，版本变化或托管文件缺失时从二进制恢复。初始化以本机文件锁串行化，先准备完整暂存内容，再替换自有缓存；进程退出释放锁。未标记目录、非本程序 marker、链接或写入失败只令系统来源本次不可用，并沿既有目录诊断反馈，不删除外部内容、不阻断普通 Skill 或普通任务。不承诺对抗同用户恶意路径替换；不在用户/仓库包中安装或修复内容。

应用来源扫描排除该托管目录和暂存目录，规范身份只发现一次并保留 `System` 来源。不同包即使也叫 `clew-docs` 仍并列，裸名称歧义失败；精确路径选择及按路径禁用沿现有规则。系统包不是更高权限的指令，也不覆盖用户同名方法。目录仅展示元信息，用户显式选用或模型调用既有 `read_skill` 后才读取正文；不会每轮强制注入。

## 界面

### 输入框显式引用

`agents/openai.yaml` 可选 `interface.display_name` 与 `interface.short_description` 只用于界面展示及候选搜索。缺失或去除首尾空白后为空时分别回退到 SKILL.md 的 name/description；类型必须为字符串，长度分别不超过 128/512 个 Unicode 字符，不接受正文内控制字符。非法值报告 InvalidInterface 并沿既有坏包诊断隔离，修正后刷新恢复。文件继续受原大小上限和包内路径校验约束。

展示字段不进入 SkillSelection 的身份/策略快照，不改变规范化路径、插入的 `$name`、模型方法描述或旧历史。有效展示字段更新后刷新候选即可使用，不要求取消原身份选择。创建/更新由作者编辑文件完成，程序不生成、回写或同步 SKILL.md；其他 UI 元信息及依赖审批见[延期事项](../docs/DEFERRED.md)。

输入框对技能名称及展示名按原模糊规则不区分大小写搜索。无匹配的全大写查询不接管输入框按键；代码、引号、转义等示例不触发候选。这不改变手打引用的提交解析。

`$` 候选选择直接插入可见 `$name`，引用元素与规范化身份共同属于草稿。Tab/Enter 接受候选时不发送消息；Esc 关闭候选并保留文字。整体删除引用同时撤销绑定，编辑其他文字必须保持绑定位置。普通粘贴不凭名称自动取得路径绑定。

提交提取仍存在的绑定，已绑定的名称优先使用该身份，不能再用同名搜索覆盖或制造歧义；无绑定的名称仍按现有规则解析。提交前失败恢复原编辑器快照；Queue/Steer 携带结构化身份，恢复为可见引用，不留下输入框外的隐藏选择。启用/禁用、文件变化不允许静默替换已选身份；实际加载仍沿安全边界复验。

Desktop 的 `desktop-data` 只读查询 `skills`，不传递正文。草稿和待发队列在可见引用旁保留不透明身份，Rust 在 `start` / `steer` 时核对本次绑定的目录；目录弹窗快捷插入普通名称只允许唯一可用名称，提交与手打相同。「清除草稿技能引用」只移除仍匹配绑定范围的引用，保留普通文本。目录按完整身份启停，与 TUI 共用策略，拒绝配置版本不匹配，不连带禁用同名包。

`/skills` 打开输入补全，`/skills manage` 在界面内管理启用/禁用；列表不作为反复输出的聊天正文。展示路径可去掉 Windows 展示噪声，底层规范化身份不变。图标、完整 UI 元信息与通用引用框架见[延期事项](../docs/DEFERRED.md)。

空白页提交后创建的正式Agent拥有独立SkillsSession；自动首条消息和队列启动必须等该Session的首次后台扫描结束，再执行提交预检，等待期间保持UI可交互且不消费待提交输入。已有目录的后台刷新不阻塞自动提交；首次扫描不完整或失败后仍按现有预检规则反馈，不绕过完整性和身份检查。

### 显式选择失败

显式指定的方法无法加载时停止后续模型采样并提示修正，不降级为无该 Skill 的继续分析。输入提交前发现未知、歧义或禁用时保留草稿，不启动 Turn。已接纳输入在实际处理时失败，则记录输入和失败事实并结束该 Turn；此前已提交事实不回滚。Steer 仍在已有安全边界处理，不撤销正在执行的工具，后续输入按既有收尾规则处置。多选全部成功后才提交这一组新正文；未提交内容不宣称已注入。

自主读取失败仍作为对应 Call 的失败 Output，由模型修正或解释；这不允许模型绕过用户当前显式要求。压缩失效清理若发现当前显式方法已经失效，采用同样的停止后续采样与提示规则。仅临时无法验证时明确失败原因，不把它伪装成删除。

## 刷新接纳与监控

TUI 和 Desktop 共享目录来源。界面可显示上次完整扫描的结果，但实际读取必须核对当前文件。

### 发现、监控与刷新接纳

`SkillsSession` 分别维护最新观察、`last_complete_catalog`、发现 revision 和 Turn 授权 generation。来源失效、手动强制刷新及启停更新发现 revision。`discover` 捕获 Session 身份和 revision，`install` 只接纳仍匹配的结果。刷新不撤销已提交事实，不授予或延长选择权限。未成功接纳不消耗待刷新意图；`needs_refresh` 也不消费标志。UI 轮询 `discovery_revision` 和 `catalog_revision`，未变化不重复扫描或复制目录。

同一 `SkillsSession` 的 `refresh` 一次只在 ToolExecutionRuntime 中运行一个发现任务；并发请求合并等待，取消或丢弃等待者后，实际worker及其刷新许可仍由执行域持有至退出。每个新Turn完整核对来源以补偿静默丢事件；普通Step只在有失效意图时刷新，Steer及压缩准备沿安全边界核对。普通模型请求重试冻结已有请求，不再扫描或注入新目录。

应用中的根会话、受管子会话和空白工作区在发现时重读已保存的禁用列表，目录及对应策略一起接纳。读取失败沿用上次策略，迟到的扫描不得覆盖本会话刚保存的选择。安装或更新插件后，下一普通回合按当前包身份发现技能，禁用的技能不会因换版本而自动开启。内置插件停用后，旧目录里的技能即使还未刷新也不能再读。参见 `src/model_runtime/tests.rs` 的 `existing_parent_and_child_follow_installed_plugin_skills_and_saved_choices`。

所属 Thread 的普通 Exclusive 占用或显式 Worker 容量不足时，刷新返回 Deferred 并保留意图；已交付的续接命令不是 Exclusive 占用。不能依据稍后的执行域快照猜测拒绝原因，也不能绕过保护或每 tick 循环提交失败任务。协调续接可以暂用保留视图，显式包加载和资源读取仍受原Worker与权限校验。

监控是应用装配的显式能力，纯库创建SkillsSession不自动启动。应用 SkillEnvironment/SessionFactory 为普通、恢复及子方来源通过 `skills/watch.rs` 启用 notify 8.2.1 原生监控；事件在约200ms窗口内合并，只标记发现失效，不在回调读包、安装目录、写History或启动Turn。观察来源根、已发现包入口及相关父层；缺失路径观察最近存在祖先，目录创建、删除和链接替换后调整观察布局。need_rescan及监控错误触发完整核对；监控启动失败记诊断，不把已经成功扫描的目录降为失效，仍保留每Turn核对和手动刷新。退出通过弱回调和关闭标志收回观察线程；不承诺任意文件系统实时无遗漏。

整个来源集合完整后才替换last-good。扫描不完整时保留最后完整视图并标为unverified，按当前明确禁用立即过滤，不用本次partial缺项证明旧包删除；首次没有完整视图则为unavailable，普通任务可继续，但不能伪装完整空目录，当前显式Skill要求仍沿失败停止规则。当前实际读取依据最新观察及真实文件校验，保留展示不是读取授权。

TUI `/skills refresh`强制请求绕过已有发现缓存，`/skills`命令提示和管理界面r/R提供入口。`SkillsRefreshUi` 空闲时持有单个可取消刷新Future并轮询，输入不等待扫描；活动Turn交Agent安全边界处理。忙时提示排队，开始后提示后台刷新，只有Installed/Unchanged实际接纳后提示完成；不完整/失败明确反馈，同revision不会每tick重试。切换、重新绑定或提交时取消旧UI任务，迟到回执不能投给新Session，实际资源仍由共享runtime监督回收。候选/管理保留last-good，未就绪与未核实有简繁英独立提示。

Desktop 的目录重读只更新展示。「刷新当前会话技能」在空闲时使用原会话执行域刷新，运行中等待下一个安全边界。策略保存成功但会话更新失败时显示「已保存、当前会话未采用」。

## 宿主历史、压缩与子方

### 两份清单与实际可见性

- 当前可用清单：现在可发现且符合选择策略的方法；属于可重建环境状态。

`Agent::current_world_state` 将当前目录通过[World State](world-state.md#行为规则)的skill_catalog分区进入宿主历史。首次完整建立保留基线，不变不新增，变化在历史末尾追加该分区整体替代；不再临时投影为历史前面的UserMessage。分区与其他宿主状态共同经过完整请求容量、取消及持久接纳边界，恢复和压缩按保留基线重建；显式Skill正文准入也使用同一目录投影。目录不是用户提交或成功读取事实，不承诺服务端缓存命中。

`render_catalog` 按规范路径身份稳定排序，包含来源、名称、描述和调用策略，仅列当前启用且允许隐式调用的项；仅显式包仍可从UI精确选择。正文及仅展示用interface元数据不进入该目录。目录JSON预算优先保身份再分配描述，必要时省略尾部身份并用omitted计数；complete/status表达发现可信度，不以预算省略冒充删除或发现不完整。即使完整扫描得到空目录也明确发布空状态。目录预算不能替代整个ModelRequest的token和字节门禁。

- 历史使用清单：此前成功读取过正文的方法线索；不表示仍然适用、仍然可用、正文仍在上下文或任务已成功。

使用清单按资源身份登记，只接受实际成功读取并由 Agent 接纳为事实的结果，显式加载和自主读取采用相同规则。只有发现、选择、发出读取请求、读取失败或被取消的迟到结果，均不构成成功使用记录。继承的使用线索保留祖先来源，不伪造子方实际读取事件。

清单只保存身份、名称、来源及最近使用顺序等必要信息，不保存旧正文的恢复指针，不绑定 Skill 版本。按身份去重并有条数和序列化大小上限；超限保留最近使用项，标明使用线索已裁剪，不声称列出了全部历史。身份和名称必须安全序列化，不能被解释为新的宿主指令。普通请求不为目录刷新重投影旧使用清单的可用性，也不改写历史前缀；当前可用性由新的目录状态说明，压缩时再形成经过核对的替代使用清单。

### 压缩与失效清理

压缩不专门固定、重注入或原样保留 Skill 正文。正文与其他历史内容一起参与已有摘要流程；摘要可能保留有关信息，但不保证完整方法仍然存在。宿主以结构化元信息保留有界使用清单，不能依赖摘要模型自行记全或从任意摘要文字推断成功读取。

准备压缩替代内容时刷新发现、核对使用项：

1. 已确认删除、禁用、格式失效或不再属于配置来源的项从可重用使用清单移除，不改写旧历史。
2. 临时 I/O 失败、根目录不可访问或扫描不完整不能被当成“已确认删除”；相关项标为当前不可用/未能核实，不允许冒称仍可正常读取。
3. 若失效项是用户当前明确要求的方法，必须提示具体失效并停止后续采样，不得静默清理后假装已经满足要求。
4. 清理不重新按名称绑定资源、不自动读取所有正文，也不重新执行 Skill 所述步骤。

压缩后的请求明确告知模型：使用清单是历史线索，完整正文未保证保留；若继续依照其中某个 Skill 工作，应重新读取。正文可见性和去重状态必须随压缩替代内容更新，不能用压缩前的 `loaded` 状态阻止重读。

### 按需读取最新版

模型根据当前任务决定是否重读，不要求将使用清单全部加载。实际重读取得当前文件，并复验身份、格式、启用/隐式策略和资源访问边界；不从旧历史或专门版本仓库取回旧版正文作为重读结果。

历史使用不构成新的选择权限。仅显式包的后续读取仍要求有效显式选择，禁用包不能凭历史使用绕过限制。当前明确的方法要求不会因压缩而自动撤销，但也不会因历史清单而永久扩展到无关任务。

显式选择权限以当前活动 Turn 为界：同一 Turn 的 Steer、Step 和压缩保留已经接纳的选择；新 Turn 必须重新显式选择仅显式包，不能凭先前正文或使用清单取得读取权限。恢复会按既有规则结束被中断的 Turn，不恢复其执行现场或临时选择权限；下一次提交启动新 Turn。旧正文若仍在背景中则继续可见，这不等于续授权限。

文件更新后后续读取可采用新方法；旧正文保留在原历史事实中，既有工具结果和已完成步骤不自动重做。无需建立版本冻结、内容寻址存储或旧正文回放机制。普通请求重试仍使用同一个请求快照，不能把“读最新”解释为每次网络重试都重读文件。

仅名称、描述或策略等目录元信息变化也可以产生目录更新，但不会自动重读或重注入已经出现过的方法正文。刷新不撤回原正文事实；后续显式选择/实际读取继续复验身份与策略，已绑定选择不因元信息变化被静默换包。

### 提交、恢复与子方

摘要、使用清单、完整World State及其他原有保留信息共同构成压缩替代内容，完整参与容量检查。compactor可以读取准备阶段的旧候选；最终使用清单 `compacted_skill_usage` 刷新/核对后，单次捕获`current_world_state`用于replacement计量、checkpoint和运行态安装，不继续使用压缩前候选目录。checkpoint持久成功后才替换内存投影；取消与持久化失败沿用既有提交边界，不得出现“内存里有清单、恢复后清单丢失”的两套事实。管理式 compact 保留已有状态，不访问当前来源。

恢复按已有 Thread 规则重建历史和使用清单，再核对当前来源；不会恢复旧执行现场或自动重放读取/脚本。旧日志没有使用元信息时按未知/空清单处理，不从助手声称“已使用”推断成功事实。

新程序继续读取原有schema 1/2日志；Skills事实使用明确事件标签。`skill_contexts`原子保存一组显式正文，`skill_function_call_output`保存真实成功读取回执；结构化输入及发现目录分别使用`skill_user_message_submitted`、`skills_discovery_directory`。目录同步复用`world_state`，存在宿主状态时由`world_state_compaction_checkpoint`同条提交摘要、使用清单、待采样协作输入及完整状态，仍读取原`skills_compaction_checkpoint`等旧格式。旧程序遇到不能识别的新事件/分区必须拒绝读取，不能静默丢元信息后继续。没有Skills事实的旧日志保留原语义。

`fork_turns=all` 只继承父方当前可见背景：若正文已被压缩，传递带来源的使用线索，不从旧日志捞回正文。`none` 不继承这些线索；两种方式均可按子方自身候选与策略重新读取当前文件。父方历史使用、子方实际读取和工具能力分别判断。

父World State包含的旧目录不进入祖先背景；子方从自身SkillsSession来源与独立发现revision建立目录，新恢复/重建后重新核对来源，不继承父方显式授权或刷新worker。来源和权限继承仍服从既有SessionFactory与[子方规则](subagents.md#行为规则)。

## 验收场景

- 成功的显式/自主读取均进入清单；失败、未提交或取消迟到结果不登记。
- 多次压缩使用清单不因正文被摘要而意外归零；去重、有界裁剪及缺失提示正确。
- 压缩后仅保留方法线索，不强制携带完整正文；后续读取不被旧 loaded 状态拦截。
- V1 读取后文件改为 V2，压缩后重读得到 V2；旧记录仍保留 V1，既有动作不重放。
- 删除、禁用、坏包移除；临时读取失败及扫描不完整与删除区分；同名新包不接替旧身份。
- 当前显式要求失效有可见反馈；仅显式策略不被历史使用绕过。
- checkpoint 写入失败、取消及重启保持现有事实提交语义；旧日志仍可读取。
- fork all/none、Chat/Responses 请求捕获验证模型实际可见内容；真实任务验证是否及时重读，不用 mock 冒充模型行为效果。

## 证据入口与限制

以下为回归入口，具体执行和验收状态见[当前状态](../docs/STATUS.md)。

- `src/skills/system.rs`：干净home发现、按需正文、同名/按路径禁用、重复启动不写、版本/缺失恢复、并发初始化、无权限/外部占用隔离与链接拒绝测试。
- `tests/system_skills.rs`：实际Agent工具调用前只有元数据，`read_skill`后正文成为工具事实，`read_skill_resource`后参考文档才成为工具事实；显式`$clew-docs`按原链路加载；JSONL恢复不伪造第二次读取。`src/model_runtime.rs::system_skills_share_cli_tui_desktop_factory_and_survive_reopen_and_child_creation`覆盖共同Factory、恢复和子代理入口；`src/desktop_extensions.rs`覆盖GUI元数据投影与同名来源。
- `src/skills/session.rs`：`refresh_revision_rejects_stale_catalog_without_consuming_dirty_request`、`discovery_revision_is_independent_of_turn_authorization_and_session_identity`、`incomplete_scan_preserves_last_complete_model_view_and_current_disable`、`no_complete_view_is_unavailable_rather_than_empty_complete`、`catalog_budget_keeps_identity_before_description_and_marks_omission_separately`、`shared_capacity_defers_refresh_without_accepting_and_retries_after_reclamation`及取消/扫描许可测试。
- `src/skills/watch.rs`：`native_add_edit_rename_delete_invalidate`、`missing_root_appears_is_deleted_and_recreated`、`access_is_ignored_error_and_rescan_invalidate_and_late_callback_is_inert`、`burst_is_coalesced_and_drop_discards_pending_notification`及根/链接重建测试；平台条件以源码cfg为准。
- `tests/skills_sync.rs`：`catalog_changes_append_host_state_and_leave_prior_prefix_untouched`、`native_watcher_updates_the_next_step_without_injecting_new_body`。
- `tests/skills_runtime.rs`与`tests/skills_compaction.rs`：显式选择、完整容量、Turn授权、重读最新版、压缩保线索、显式失效停止及来源不可核实；`src/thread_store/skills_tests.rs`与`world_state_tests.rs`守住事实、checkpoint和恢复。
- `src/model/history_projection_tests.rs`：方法正文/线索及宿主状态的Chat/Responses实际wire投影；`src/subagent_context.rs`守住父状态过滤与正文/使用线索继承。
- `src/tui/skills_interaction.rs`：后台poll后接纳、活动Turn排队、重绑定取消、同revision不完整抑制重试、繁忙执行域和首次未就绪测试；`src/model_runtime.rs`可定位监控装配。

历史人工样本只覆盖当时接入和输入交互。取消不保证立即中断宿主I/O；普通本地文件系统非对抗性并发变化假设未扩大为防恶意路径替换能力。动态ToolSpec、远端Skills、脚本安装/执行、角色策略仍由各自延期项管理。
