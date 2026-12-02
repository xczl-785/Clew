# Skills 本地包、目录同步与上下文事实

本页描述当前接线及可定位的证据入口；执行验证、安装和用户验收状态只看[STATUS](../STATUS.md)，不从源码或测试入口存在推导完成。稳定行为见[Skills契约](../contracts/SKILLS_CONTRACT.md)，宿主载体见[World State契约](../contracts/WORLD_STATE_CONTRACT.md)。

## 来源、发现与读取

`skills::discover_roots`接收RepositoryBinding、发现目录、用户目录、LocalDataRoot与额外根，推导系统内置/用户/应用/绑定仓库祖先链内的来源，不创建目录。发现目录随Thread保存，恢复遇到目录缺失或边界改变明确失败，不静默切换。

`SkillCatalog::discover`在系统来源扫描前调用`skills::system::install_at`，从二进制内嵌文件初始化`LocalDataRoot/skills/.system`；正常不变不写盘，托管失败产生非致命诊断并继续其他来源。之后沿原有有界发现、坏包隔离、规范化SKILL.md身份去重，同名不同资源并列。扫描结果保留完整性及诊断；不完整时不能凭名称判断唯一性，精确路径选择仍经过当前观察和包策略。`read_main`及`read_resource`沿发现入口复验身份、权限、当前文件和包内路径，不冻结正文版本，包内链接不扩大访问范围。Skill读取不授予命令、安装或写入权限。

`SkillLimits`默认正文与策略各64KiB，引用文件1MiB，单次正文输出32KiB/200行，候选512项，目录JSON 64KiB；发现另有深度、条目及诊断上限。正文输出和目录预算不替代完整Tool Output或ModelRequest容量门禁。YAML复用锁定的`serde_yaml_ng`，不手写子集。

`agents/openai.yaml`的可选display_name/short_description用于候选与管理展示及搜索，缺失/空值回退到SKILL.md字段；类型、长度和控制字符非法进入坏包诊断。展示更新不改变精确选择身份、插入的$name或模型方法描述；程序不生成或回写作者文件。剩余字段仍归S24-D。

内置文件清单位于`src/skills/system.rs`，入口及四份包内参考文档位于`assets/system-skills/cba-docs/`，通过`include_bytes!`进入Rust产物。现有CLI安装与Desktop sidecar构建都携带该二进制，不需独立下载或复制包目录；加入新内置资源时必须显式加入清单。当前包提供CBA产品介绍、对话与协作、配置定制及排障四类按需说明；入口不依赖开发仓库路径，实际可用能力仍以当前工具和宿主状态为准。托管所有权、失败和并列语义见[系统内置包契约](../contracts/SKILLS_CONTRACT.md#系统内置包)。

## 刷新接纳与监控

`SkillsSession`分开保存latest observation、last_complete_catalog、发现revision和Turn授权generation。`discover`给结果盖Session/revision标记，`install`拒绝过期结果。`refresh`合并同Session扫描，复用ToolExecutionRuntime；取消等待后实际worker持有扫描许可至退出。Exclusive或共享容量拒绝返回Deferred并保留失效意图。`needs_refresh`不消费标志；UI用discovery_revision/catalog_revision轮询，未变化不重新复制目录或扫描。

完整发现才替换last-good；不完整时模型/展示保留last-good并标unverified，当前明确禁用即时过滤；从未完整发现则为unavailable，不冒充完整空目录。保留展示不是读取授权，工具仍以当前观察和真实文件复验。`render_catalog`按规范身份排序，先容纳身份再分配描述，省略身份单独计omitted；发现完整性与显示预算分开。

`skills/watch.rs`复用notify 8.2.1原生监控，约200ms窗口合并事件，只使发现失效。观察现有根及包入口，缺失根观察最近现有祖先，父层/链接入口支持根重建及链接替换；need_rescan和错误要求重扫。弱回调、关闭标志及拥有型线程负责退出。纯库构造不启监控，应用SkillEnvironment/SessionFactory显式为普通、恢复、子方来源启用；监控不可用记诊断，仍保留手动刷新和每Turn完整核对，不承诺所有平台/文件系统实时无遗漏。

Agent每Turn补扫、失效后的Step边界刷新及压缩最终核对服从同一执行域；普通模型重试冻结请求。目录元信息变化不会自动重注入方法正文，历史使用清单也不在每次请求被重新投影或改写。当前显式方法失效仍遵守停止采样规则。

## 宿主历史、压缩与子方

`Agent::current_world_state`把目录组合为SkillCatalog/skill_catalog分区，移除了临时UserMessage目录前缀。首次建立状态、不变无新增、变化追加分区替代；使用原WorldState容量、取消、持久成功后安装的边界。目录只包含元信息，成功正文仍以SkillContext或真实工具Output形成事实。

压缩可以让compactor读取旧prepared候选；最终`compacted_skill_usage`刷新/核对后单次捕获current_world_state，replacement容量、checkpoint和运行态共同使用该快照。WorldStateCompactionCheckpoint同条保留摘要、使用清单、待采样协作输入及目录状态。管理式compact保留已有状态，不访问当前来源。恢复后重新核对来源；父WorldState从祖先背景排除，all只继承当前正文或使用线索，子方目录与授权独立建立。

## 界面

`$`补全与`/skills`保留精确身份；Tab/Enter只插入，Esc不丢草稿，Queue/Steer保留结构化选择。`/skills manage`管理启停，r/R及命令提示可发现强制刷新。

`SkillsRefreshUi`持有单个可取消Future，空闲tick轮询而不await扫描；活动Turn交Agent处理，忙时排队。只有实际接纳后提示完成，不完整/失败同revision不反复提交；切换、重绑定及开始Turn取消旧UI任务，runtime继续监督worker。last-good、not-ready和unverified状态及刷新反馈有简繁英文案。新会话自动首条与队列启动在首次目录扫描完成后再预检，已有目录的后台刷新不阻塞自动提交；不完整扫描仍按原错误处理。

Desktop `desktop-data` 的 `skills` 查询走相同 catalog，不返回正文。输入框 `$` 候选携带精确身份；目录弹窗的普通 `$name` 快捷插入仅允许唯一可用名称，两者不能混称。目录内按完整身份启停并写入 TUI 同一策略，配置版本不匹配拒绝；同名包不会一起禁用。「清除草稿技能引用」只移除仍与已绑定范围匹配的引用，普通文本保留。目录重读不代表会话接纳；「刷新当前会话技能」在空闲时使用原会话执行域刷新，运行中记为待安全边界采用，不假报完成。保存策略成功但会话更新失败时明确显示「已保存、当前会话未采用」，不假称回滚。见[桌面设置对齐证据](evidence/desktop-tui-parity-settings.md)。

## 证据入口与限制

以下列出实现与测试身份，不宣称本轮执行结果或测试数量：

- `src/skills/system.rs`：干净home发现、按需正文、同名/按路径禁用、重复启动不写、版本/缺失恢复、并发初始化、无权限/外部占用隔离与链接拒绝测试。
- `tests/system_skills.rs`：实际Agent工具调用前只有元数据，`read_skill`后正文成为工具事实，`read_skill_resource`后参考文档才成为工具事实；显式`$cba-docs`按原链路加载；JSONL恢复不伪造第二次读取。`src/model_runtime.rs::system_skills_share_cli_tui_desktop_factory_and_survive_reopen_and_child_creation`覆盖共同Factory、恢复和子代理入口；`src/desktop_extensions.rs`覆盖GUI元数据投影与同名来源。本轮外部对照和实际运行限制见[系统Skill证据](evidence/system-skills.md)。
- `src/skills/session.rs`：`refresh_revision_rejects_stale_catalog_without_consuming_dirty_request`、`discovery_revision_is_independent_of_turn_authorization_and_session_identity`、`incomplete_scan_preserves_last_complete_model_view_and_current_disable`、`no_complete_view_is_unavailable_rather_than_empty_complete`、`catalog_budget_keeps_identity_before_description_and_marks_omission_separately`、`shared_capacity_defers_refresh_without_accepting_and_retries_after_reclamation`及取消/扫描许可测试。
- `src/skills/watch.rs`：`native_add_edit_rename_delete_invalidate`、`missing_root_appears_is_deleted_and_recreated`、`access_is_ignored_error_and_rescan_invalidate_and_late_callback_is_inert`、`burst_is_coalesced_and_drop_discards_pending_notification`及根/链接重建测试；平台条件以源码cfg为准。
- `tests/skills_sync.rs`：`catalog_changes_append_host_state_and_leave_prior_prefix_untouched`、`native_watcher_updates_the_next_step_without_injecting_new_body`。
- `tests/skills_runtime.rs`与`tests/skills_compaction.rs`：显式选择、完整容量、Turn授权、重读最新版、压缩保线索、显式失效停止及来源不可核实；`src/thread_store/skills_tests.rs`与`world_state_tests.rs`守住事实、checkpoint和恢复。
- `src/model/history_projection_tests.rs`：方法正文/线索及宿主状态的Chat/Responses实际wire投影；`src/subagent_context.rs`守住父状态过滤与正文/使用线索继承。
- `src/tui/skills_interaction.rs`：后台poll后接纳、活动Turn排队、重绑定取消、同revision不完整抑制重试、繁忙执行域和首次未就绪测试；`src/model_runtime.rs`可定位监控装配。

历史人工样本及原交互交付保留于[真实接入记录](../archive/2026-10-26-skills-integration-delivery.md)、[输入交互记录](../archive/2026-10-26-skills-composer-delivery.md)，不作为本轮同步机制已验收的证据。取消不保证立即中断宿主I/O；普通本地文件系统非对抗性并发变化假设未扩大为防恶意路径替换能力。动态ToolSpec、远端Skills、脚本安装/执行、角色策略仍由各自延期项管理。
