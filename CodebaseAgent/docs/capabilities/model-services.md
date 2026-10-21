# model-services

## Quick Read

- **id**: `model-services`
- **name**: 可配置模型服务
- **summary**: 从单一应用配置管理SDK专项及自定义模型与独立凭据，Provider配置与模型选择独立，支持Custom草稿测试和同会话切换。
- **scope**: 自定义Chat/Responses、OpenAI API SDK、ChatGPT账号(SIWC)、DeepSeek SDK、MiMo API SDK、MiMo Token Plan SDK、独立认证、版本提交恢复、托管TUI管理修复、运行快照与失败恢复、独立验证。
- **entry_points**: F4、`/models`、`/configure`、`--config`、`config path/restore`、`--profile`、`AppConfig::resolve_model`、`ProductionModel::sample_with_usage`
- **shared_with**: `agent-runtime`、`cli-views`
- **last_verified**: 2026-10-21（第二版过程流式及中文耗时集成；全工作区 707 通过、0 失败、10 既有忽略。第一版已获用户验收，新增行为待体验，真实接入范围不扩大，见 STATUS）

## Current Rules

### Chat nullable 工具增量兼容

共享 Chat 聚合器将可选工具增量字段的 null 视为未更新，保留首片身份并继续拼接参数；最终身份、类型、JSON 与重复 ID 准入保持严格。`chat_wire::tests::nullable_tool_deltas_preserve_interleaved_calls_and_arguments`、`nullable_tool_deltas_do_not_relax_invalid_or_incomplete_batch_admission` 覆盖 Custom/SdkStrict 的合法交错和非法批次；`production::tests::fixed_provider_preview_precedes_terminal_and_keeps_every_tool_delta` 经 HTTP 流覆盖 DeepSeek、MiMo API、MiMo Token Plan。修复前已用新测试复现、修复后通过；模型定向 73/73，全库 652 passed / 0 failed / 7 ignored。

2026-10-16 真实最小探针：关闭思考时 deepseek-flash、mimo-v2.6-flash（Token Plan）均接受一个工具调用，未执行工具、未发送仓库内容；输出仅为结果类别。MiMo 默认思考的额外探针超出 120 秒观察预算，未获得验证结论。MiMo 普通 API 与 Custom 未做本轮真实服务调用，仅有共享路径离线回归。Responses 与 SIWC 不经过该 Chat 拒绝分支，不将此修复推广为其他协议的兼容性保证。

### MS-001: 启动配置决定服务和模型

服务接入类型、profile、默认选择及配置时机遵循[模型服务契约](../MODEL_SERVICE_CONTRACT.md)。SDK与自定义在同一列表管理，不按模型名推断；MiMo API与Token Plan有独立类型、默认端点和认证。新Thread创建前验证选择与认证，托管空白页不要求预先提供未使用服务的key；压缩跟随当前profile与backend。

**Evidence**: `src/app_config.rs` — `ServiceBackend`, `resolve_model`, `validate_auth`, `sdk_and_custom_are_explicit_and_old_custom_documents_keep_their_backend`；`src/model_runtime.rs` — `ModelSnapshot::prepare`；`tests/cli_views.rs` — profile错误的进程入口验证。

### MS-004: 单一配置提交与独立凭据基础

默认用户级来源不随cwd/--repo变化，`--config`选择单文件。可编辑文档区分显示名与稳定标识，缺凭据仍是结构有效配置。配置owner提供版本检查、跨实例锁、保留无关设置、有效备份与坏文件恢复；绑定仓库写入在创建辅助文件前拒绝。新密钥先取得新引用，配置失败只清理新引用；Windows使用系统Credential Manager，其他平台无明文兜底。

**Evidence**: `src/config_store.rs::tests` — 外部冲突、锁、备份恢复、崩溃残留、仓库与符号链接写保护、凭据失败回滚；`src/credentials.rs::tests` — 唯一新假凭据读/写/删除；`tests/cli_views.rs` — 显式单来源、固定用户位置和restore离线入口。

### MS-005: 托管模型管理与修复

F4与模型命令进入同一工作选择器，Provider配置与选择分离，不通过F2/F3互相跳转或打开旧向导；当前选择与文件默认分离，共享服务密钥也纳入影响确认。Provider表单版本冲突保留草稿，明确重载可重放修改字段并采用最新未改字段；本机密钥遮蔽、不回填。首次无默认不隐式云端回退；坏JSON和读取错误仍可进入独立文件修复子页，未知内容不允许盲覆盖，返回保持Provider草稿。首次提问缺凭据保留未发送草稿且不创建Thread。旧高级表单、裸管理列表和专属命令退役，文件中的高级设置继续有效。

**Evidence**: `src/model_management.rs::tests` — 默认/当前、稳定ID、共享密钥、表单版本、读取错误、编辑器只读边界、`switching_mimo_api_and_token_plan_requires_an_explicit_new_credential`、`provider_save_updates_custom_target_and_preserves_other_profiles`、`provider_target_and_failed_secret_save_leave_all_configuration_untouched`；`src/tui/provider_configuration.rs::tests` — `explicit_reload_rebases_modified_fields_and_retains_latest_hidden_settings`、`sdk_form_has_only_masked_key_and_retains_legacy_service_fields`；`src/tui/model_management.rs::tests` — `overlay_shortcuts_and_provider_esc_do_not_cross_into_selection`、`file_repair_returns_to_the_same_draft_and_exit_checks_unsaved_input`、`file_repair_confirmation_and_mouse_preserve_parent_and_cancel_before_return`；`src/tui/config_files.rs::tests` — 恢复/新建确认及取消；`src/tui.rs` — 管理覆盖与未发送草稿投影；`tests/cli_views.rs` — managed修复生命周期与普通无默认拒绝。

### MS-002: 显式协议保留完整响应和工具批次

ConfiguredModel按显式协议使用私有HTTP/SSE聚合路径。Chat保留同帧多个调用和跨帧JSON参数；Responses使用公共协议核心的ResponsesOff模式，以完整completed output为权威，并核对增量一致性；增量可省略item ID，不接纳SIWC原生收尾或思考。两者保留ProviderCallId往返及usage，坏身份、重复ID、畸形JSON和缺终态失败，不返回部分批次。协议边界见模型服务契约。none认证不发送Authorization，loopback不走系统代理。所有生产HTTP客户端共用代理入口，Windows分协议设置、环境优先及绕过来源遵循[服务契约](../MODEL_SERVICE_CONTRACT.md#chatgpt账号接入siwc)。

固定接入流式回归已运行通过：`production::tests` 的 `fixed_provider_preview_precedes_terminal_and_keeps_every_tool_delta`、`fixed_provider_stream_rejects_partial_or_contradictory_facts` 和 `fixed_provider_request_fields_preserve_frozen_sdk_policy`。离线协议验证不代替所有真实服务验收。

SDK配置名称保持兼容，固定接入推理HTTP由工程承接：所有采样统一单次原始SSE，Chat严格聚合每条delta的全部调用并校验成功终态与完整批次；OpenAI复用ResponsesOff Session。genai保留共享转换类型，不再执行生产请求。统一ProductionModel契约隔离类型，SDK错误与自定义错误都按稳定分类进入Agent，不改变重试/取消所有权。

**Evidence**: `crates/responses-protocol/tests/modes.rs` — 两模式ID、收尾、思考/queued、done比较、矛盾/EOF与SDK完整体；`src/http_client.rs::tests` — 分协议、环境覆盖、系统及NO_PROXY绕过与真实HTTP/CONNECT回归；`src/model/configured.rs`、`chat_wire.rs`、`responses.rs`；`configured_wire_tests.rs`与`responses_wire_tests.rs` — 认证、完整批次/历史ID、usage、终态及矛盾增量回归；`chat_wire::tests` — CRLF/UTF8/任意字节分块；`production::tests` — SDK实际请求、冻结认证、关闭思考、History身份、完整多工具、压缩、401分类与缺失/矛盾终态。

### MS-003: 托管TUI空闲切换模型

通过`/models`、`/model`或F4本地选择profile；切换及更新语义遵循模型服务契约。日常选择按用户接入名称分组并搜索，模型/思考后Enter直接回原对话，Esc保持旧选择；偏好只在root选择成功后记忆并跨重启恢复，不改启动默认或文件原reasoning。自动检测与重载只接受配置，不自动换活跃实例；同ID运行参数更新通过选择器Enter明确应用。运行owner重建同Thread的新Session，失败按原冻结快照回退；双重失败保留Thread身份。整个Turn共享一次解析的配置与认证；原工具执行域、草稿及历史阅读继续保留。

**Evidence**: `src/model_management.rs::tests` — `file_poll_accepts_new_valid_settings_without_publishing_a_new_running_model`, `external_deletion_blocks_next_question_and_stale_confirmation_checks_the_actual_file`；`src/model_runtime.rs::tests` — 同Thread成功、候选失败回退、双重失败、认证只解析一次、`sdk_and_custom_keep_the_same_thread_and_failed_switch_restores_the_frozen_backend`；`src/tui/model_selector.rs::tests` — 版本化模型/思考选择、取消保持旧选择、详情列宽省略；`src/tui.rs` — 草稿/历史/共享执行域回切测试。

历史不兼容原因经`ModelErrorReason`、`SessionPreparationError`、`ModelSelectionError`传至选择器，区分候选失败后恢复成功和双重失败；未分类错误保守展示，恢复失败不宣称原模型可用。用户已验收错误反馈；`native_history_projection_admission_keeps_durable_facts`、`selection_feedback_renders_reasons_and_actual_recovery_outcome`已在最新离线回归通过。历史投影及验证边界见[收束记录](../archive/2026-10-16-conversation-and-model-closure.md)。

### MS-006: Custom草稿连接验证

验证作用域、期限、取消与结果有效性遵循[模型服务契约](../MODEL_SERVICE_CONTRACT.md)。管理owner记录带revision的Custom草稿连接结果；旧已保存profile的问答/工具测试任务及结果投影退役。测试不改变当前模型、默认或研究Thread。新key在草稿探针中只存在内存，认证准备仅冻结一次。工具调用的协议能力仍由正式请求与wire测试覆盖。

**Evidence**: `src/model_probe.rs::tests` — `probe_question_and_tool_roundtrip_use_the_real_wire_without_research_tools`, `probe_cancellation_and_outer_deadline_discard_delayed_wire_answers`；`src/model_management.rs::tests` — `draft_probe_refuses_external_file_change_before_network_start`、`draft_probe_uses_ephemeral_key_and_leaves_configuration_and_credentials_untouched`、`draft_probe_freezes_credentials_once_and_binds_scope_to_the_wire_key`、`draft_probe_queued_result_is_rejected_after_cancel_version_or_credential_change`；`src/tui/provider_configuration.rs::tests` — `custom_buttons_dispatch_draft_probe_and_save_with_unique_revisions`、`configured_check_stays_green_when_selected_and_old_probe_result_is_hidden`。

### MS-007: 明确声明的Chat思考与状态续接

DeepSeek SDK和明确声明的DeepSeek兼容自定义Chat支持关闭、服务默认、开启及low/high/max；MiMo API/Token Plan SDK和MiMo兼容自定义Chat仅启停。完整助手响应携带明文思考状态，与工具批次原子提交并恢复；缺少续接必需字段时在执行工具前失败。同方言SDK/custom可切换，不兼容或缺失旧状态的历史拒绝应用；Responses开启仍拒绝。思考选项由有效配置、同作用域SDK目录的effort元数据或标明来源的官方回退派生，旧高级能力刷新任务移除。

**Evidence**: `src/model/reasoning.rs::tests` — 策略优先级、方言与旧历史拒绝、容量包含状态及SSE完整批次；`src/model/production.rs::tests` — SDK明文捕获与缺失字段拒绝；`src/model_runtime.rs::tests::reasoning_history_switches_between_compatible_sdk_and_custom_and_rejects_old_or_incompatible_threads`；`src/model_capabilities.rs::tests` — 精确模型元数据及测试专用wire探测；`src/model_catalog.rs::tests` — 目录元数据、认证和期限；`src/model_management.rs::tests::sdk_catalog_effort_drives_selector_and_rejects_obsolete_remembered_levels` — 目录优先级、旧偏好档位与凭据轮换；`src/tui/model_selector.rs::tests` — 实际思考选择与确认应用。全套及云端结果另见STATUS与人工测试记录。

### MS-008: Provider配置与后台目录补全

`/configure`独立打开SDK/Custom分类的Provider入口，已配置项末尾绿色勾选。SDK只有API key输入，Custom精简表单提供模型ID、显式协议及容量；空容量以灰色默认提示采用256k/4k初始预算，纯数字覆盖。保存或关闭直接回对话，不进入目录或发布工作选择。后台目录补齐按真实模型ID与元数据添加缺失SDK profile，不覆盖已有参数、默认或可见性；无模型的SDK可在`/models`按F5显式重试。旧高级目录/参数向导移除，高级参数通过配置文件设置。默认值不冒充服务实际容量。

**Evidence**: `src/model_management.rs::tests` — `sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing`、`sdk_provider_save_runs_background_directory_and_adds_profiles_without_apply`、`explicit_sdk_directory_retry_adds_profiles_without_configuration_overlay`及目录过期回归；`src/tui/provider_configuration.rs::tests` — `custom_capacity_defaults_are_empty_placeholders_and_numbers_override`、`multiprofile_custom_requires_explicit_target_and_keeps_all_choices`、`provider_wheel_moves_viewport_immediately_and_form_background_is_inert`；`src/tui.rs::tests::provider_modal_routes_custom_mouse_buttons_to_management_commands`；`src/tui/model_selector.rs` — F5发现命令及提示回归。

### MS-009: 跨重启模型接入记忆

最后成功工作模型、思考选择与接入目录保存到独立、可重建sidecar；托管启动explicit→default→有效last，既有思考恢复规则不变。目录含真实rich/id-only资料，作用域包括配置来源、端点/backend和认证指纹；偏好另含稳定profile/service身份、模型ID/协议/声明及文件原reasoning。不同配置来源、凭据轮换、身份或策略变更不沿用旧资料，显示改名保持同一身份。取消/失败不提交，损坏与写失败不破坏有效配置或模型；验证结果仍进程内。

**Evidence**: `config_store::tests::model_memory_commit_is_separate_conflict_checked_and_readonly_guarded`；`model_management::tests::memory_survives_restart_but_scopes_key_endpoint_backend_source_and_model_identity`（临时文件/fake凭据，含取消、失败、原reasoning修改、配置字节不变）；`memory_corruption_and_write_failure_do_not_break_configuration_or_model_selection`。持久文件检查不含fake明文key/认证引用或ModelAuth。

**启动恢复补充证据**: `startup_restores_last_success_without_default_but_explicit_and_default_have_priority`，无默认重启、明确选择优先、删除last不任选。

### MS-010: 接入操作的安全错误提示

SDK、Custom Chat/Responses保留有界HTTP状态或稳定网络类别，经Agent到实时TurnError；正式TUI/ask、Custom草稿及目录按操作统一生成安全中文提示。只有精确官方SDK端点获得厂商细分语义：402余额、MiMo401密钥/端点配对、Token Plan429频率或套餐限额；Custom和覆盖地址保守。403不直接等同密钥错误，404不直接等同模型不存在，目录404不证明生成不可用。诊断不解析、保存或透传错误body/message；Trace/History及重试语义保持。选择器显示选中已有模型服务的后台目录失败，SDK资料的显式重试见MS-012，不跳转配置。

配置提交/恢复在实际producer生成typed类别，共享确认携带影响项，不由文案猜测。冲突保留草稿并提示Provider的Ctrl+R或文件页的r；凭据存储、落盘、读取、锁和备份问题分别解释。清理失败附加告警保留主要类别；SDK保存和目录失败继续独立。同草稿保存错误优先于旧测试，实际修改后恢复revision过滤；长影响列表页内可滚动。共享确认按模型服务契约绑定当前草稿，实际编辑或显式重载后重新确认，未变化输入及导航保留确认。

**Evidence**: `src/model/failure_facts.rs` — 网络安全事实；`src/model/production.rs::tests::sdk_wire_http_facts_preserve_classification_and_do_not_expose_error_bodies`；`tests/model_retry.rs::safe_facts_reach_turn_error_without_changing_trace_or_history`；Custom/Responses wire事实回归；`src/access_diagnostics.rs::tests` — 官方作用域、HTTP歧义、目录404；`src/tui.rs::access_feedback_regression` — 实际实时错误投影；`src/model_probe.rs::tests::draft_http_failure_keeps_status_and_does_not_expose_body_or_guess_model_missing`；`src/model_catalog.rs::tests::catalog_http_failure_preserves_status_and_safe_repair_guidance`；`src/tui/model_selector.rs::tests::existing_service_models_still_expose_catalog_failure_without_unavailable_retry`；`src/main.rs::ask_diagnostic_matches_live_generation_and_ignores_raw_error_text`。

**配置反馈证据**：`config_store::tests::commit_failures_have_typed_causes_and_keep_disk_untouched`、`credential_failures_are_safe_and_cleanup_keeps_primary_cause`、`recovery_failures_are_backup_errors_and_blocked_write_is_write_failure`；`model_management::tests::invalid_save_and_reload_have_typed_causes_and_preserve_accepted_configuration`、`sdk_save_success_is_separate_from_safe_catalog_preparation_failure`；`tui/provider_configuration::tests::ordinary_shared_word_error_never_grants_shared_confirmation`、`typed_shared_confirmation_lists_affected_models_without_closing`、`shared_feedback_scrolls_all_affected_items_without_moving_form_focus`、`save_failure_overrides_probe_only_until_actual_draft_change`、`shared_confirmation_is_invalidated_by_keyboard_paste_and_protocol_edits`、`shared_confirmation_survives_navigation_and_unchanged_input`、`shared_confirmation_after_edit_requires_prompt_before_persisting`、`explicit_reload_rebases_modified_fields_and_retains_latest_hidden_settings`；文件页操作提示、确认及既有事务/作用域回归。

### MS-011: 模型适用性与预算资料

目录身份只用id，name/display_name用于展示；实际模态、effort按认证/地址作用域读取，三态资料分别表达文本输入/输出、工具、思考和Chat。精确官方SDK端点/ID的官网资料补缺并记录来源，不给Custom或代理推定厂商保证，不生成未发现权限。明确音频任务保留完整目录但不自动补工作profile；未知ID仍可选并标记，已有不适用profile保留并拒绝新候选，不强停当前实例。旧cache缺metadata仍读取last与偏好。

SDK新profile采用可靠模型窗口及精确官方非思考默认输出，按已知限制收窄；资料不足采用262144/8192客户端兜底。Custom的256k/4k不套SDK，服务最大输出不直接当请求默认。输出预留与压缩阈值保持合法；已有profile始终保护，包括恰等于默认的用户值。选择器保留三字段详情，空闲提示行区分预算/上限及目录、官网参考、未确认；错误优先，窄窗口按列宽省略。

**Evidence**: `model_metadata::tests` — 精确资料、覆盖端点、音频字段证据、真实旧sidecar兼容；`model_catalog::tests::catalog_display_name_does_not_replace_execution_id`；`model_management::tests::mixed_catalog_keeps_unknown_profiles_and_preserves_existing_audio_configuration`、`modality_evidence_isolated_by_key_endpoint_and_backend_keeps_current_instance_running`、`sdk_initial_budgets_use_limits_without_overwriting_existing_defaults`、`sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing`；`model_budget::tests` — 实际字段优先、精确容量、未知/较小/不可能容量；`tui::model_selector::tests::capacity_notice_distinguishes_sources_and_never_overrides_errors` — 来源、错误优先级和窄窗口。

### MS-012: SDK资料显式刷新与成功时间

选中已有SDK模型可F5刷新所属服务，Custom不增加刷新入口，缺模型SDK仍可显式获取。相同服务获取中不重复请求，保存新接入版本取代同服务旧任务。成功快照记录客户端接受时间；失败、取消、配置/凭据/端点变化保留旧资料与时间。旧cache缺时间保持未知、last和偏好保留；相对时间与官网核对日期分开显示，时钟倒退不伪装刚更新，小窗口仍优先错误。

刷新只补适用/未知的新成员，不改旧预算、可见性、默认或当前模型；成功空目录不删profile，新快照缺字段不沿用旧字段冒充本次资料。完成时重读文件，坏/不可读配置拒收且不隐式修复。多服务队列仅传播自身成功补profile事务的版本推进，外部修改与认证/地址保护继续有效；Provider草稿版本不推进。

**Evidence**: `model_management::tests::explicit_existing_sdk_refresh_gets_new_members_without_changing_working_settings`、`own_catalog_population_does_not_expire_other_completed_or_pending_services`、`owned_version_advance_does_not_override_changed_credentials_or_old_success_time`、`sdk_save_replaces_same_service_foreground_refresh_with_one_background_job`、`snapshot_refresh_replaces_missing_fields_and_empty_catalog_without_deleting_profiles`、`external_file_change_cannot_be_rebased_as_owned_catalog_population`、`bad_or_unreadable_config_never_accepts_refresh_or_repairs_it_implicitly`；原目录失败/取消/作用域回归；`model_metadata::tests::old_catalog_cache_preserves_preferences_and_last_selection`；`tui::model_selector::tests` — 刷新目标、重复获取、时间、旧cache、时钟倒退、来源/错误优先级与小窗口。

### MS-013: 可选字段隔离与来源差异

模型数组及ID错误仍拒绝整份目录；坏容量、模态、展示名和effort只隔离相应字段，保留有效模型/字段。alias有效值一致时保留、冲突时未知；坏默认不丢有效档位，默认缺乏有效档位可核验时未确认。坏模态未知，不当不支持；合法上下文1保留事实并跳过该自动工作模型，全部成员容量不足时明确提示原因。

缺失字段仍可精确官网补缺，损坏/冲突后的未知字段不自动补成可信资料。合法目录与官网不同采用目录，只派生提示；实际问题以有界类别缓存，不含错误原值，官网差异不写回实际缓存。旧cache缺issues仍读取last和偏好，问题范围/重复/类别校验保持。所选模型问题可PgUp/PgDn逐条查看，不改模型或搜索；正常高度保留预算、问题及时间，错误优先。

**Evidence**: `model_catalog::tests::optional_catalog_damage_does_not_discard_valid_members_or_fields`、`all_capacity_aliases_are_checked_and_invalid_values_do_not_mask_valid_ones`、`identity_and_array_failures_still_reject_whole_directory`及标签/partial effort回归；`model_metadata::tests::damaged_fields_block_only_their_own_official_fallback_and_valid_fields_stay_actual`；`model_memory::tests` — 问题往返、旧字段省略/偏好、无界/重复/派生差异拒收；`model_management::tests::partial_refresh_keeps_profiles_and_replaces_issues_without_reviving_old_fields`、`all_insufficient_directory_is_cached_and_reported_without_creating_profiles`及原身份失败/作用域/时间保护；`tui::model_selector::tests::field_issues_cycle_without_editing_search_or_model_and_keep_time_visible`、`missing_sdk_with_only_insufficient_models_explains_why_no_profile_was_added`。

### MS-014: OpenAI API SDK与Responses工具恢复

完整 Responses 响应的 `commentary` 独立保存为过程回复，不与最终正文拼接；公共 Session 保留较早事件已确认的 phase，terminal 省略 phase 不会把过程正文变成最终回答。只有 commentary、无工具或有效最终回答时拒绝。离线证据：`responses_wire_tests::process_reply_off_commentary_is_not_part_of_final_answer`、`process_reply_off_preserves_early_commentary_when_terminal_omits_phase`；用户可见投影见 `cli-views` 的 CV-009，实际供应商产出频率仍待体验。

明确 commentary 通过公共 Session 的 `process_preview` 提供源消息快照，独立于最终候选；模型适配层在完整响应校验后提供正式过程消息映射，不将应用 History 编号规则放进协议 crate。Custom Responses、固定 OpenAI 接入和 SIWC Native 共用此路径。离线 HTTP gate 证据：`process_stream_off_commentary_arrives_before_terminal_and_survives_tools`、`fixed_openai_process_stream_precedes_completed_response`、`native_preview_separates_process_messages_and_hides_reasoning`；协议多消息、晚 phase、工具并存及终态正文替换由 `session::process_tests` 验证。Chat 保持第一版行为，不能因 Responses 通过就声明所有协议都提供过程流式。

`/configure`提供OpenAI API SDK的现有密钥表单，普通API认证与订阅登录分开。工程sdk_stream拥有单次原始SSE请求，主模型/压缩仍用同一冻结配置；目录补缺profile采用Responses/Off，应用不换默认或当前模型。精确官网资料与未知三态、旧预算保护和认证/端点缓存作用域沿既有规则。

原始SSE的完整终态校验全部output，不用SDK删掉未知项后的视图替代事实；不完整、拒绝、未知及加密状态原子失败。函数工具、结果身份、usage和工具前助手文字完整回传，Thread恢复仍重建本地历史，不依赖服务端存储。GPT-4.1精确无思考模型省略思考参数，其他ID要求none且不保证服务器接受；Responses思考不开放。

**Evidence**: `production::tests::openai_sdk_preserves_tool_batches_wire_ids_usage_and_stateless_budget`、`openai_sdk_non_reasoning_model_omits_reasoning_parameters`、`openai_sdk_rejects_incomplete_unknown_and_opaque_output_atomically`、`openai_sdk_runs_repository_tools_persists_and_replays_a_fresh_session`；`app_config::tests::openai_sdk_uses_responses_and_keeps_explicit_auth_and_reasoning_boundary`；`model_management::tests::openai_sdk_catalog_profiles_use_responses_and_preserve_existing_settings`；`model_metadata::tests::openai_evidence_is_protocol_specific_exact_and_endpoint_scoped`；`tui::provider_configuration::tests::openai_sdk_entry_uses_existing_key_form_without_custom_fields`。

### MS-015: Responses有序状态与显式新上下文摘要

原生状态准入与回放规则归[模型服务契约](../MODEL_SERVICE_CONTRACT.md#responses有序状态基础)，持久恢复与显式摘要边界归[持久恢复契约](../PERSISTENCE_CONTRACT.md)。SIWC复用该准入；普通Chat、Custom Responses-Off及OpenAI API SDK不能隐式丢掉状态。摘要从完整合法输入生成，仅明确支持的新上下文模型/Compactor可安装`model_context=new_context`并在原Turn继续；旧状态和真实工具事实仍可审计，工具不重放。

**Evidence**: `src/history/responses.rs` — `ResponsesReplyState`；`src/model/responses_state.rs` — `accept_responses_reply`、`replay_responses_history`；`src/thread_store.rs` — `compact_new_model_context`；`tests/responses_state.rs` — 原生有序状态、真实工具/重开、错配零执行、未交付final保护、`local_summary_explicitly_starts_new_context_and_continues_the_same_turn`；`src/model/siwc/tests.rs` — `actual_http_summary_starts_new_context_then_continues_original_turn`、`actual_http_summary_failure_keeps_native_facts_and_installs_no_checkpoint`、`actual_http_cancel_during_summary_preserves_outputs_without_a_checkpoint`。

### MS-016: ChatGPT账号授权与生产模型接入

账号注册、授权/令牌生命周期、目录与思考选择、额度错误行为归[SIWC服务契约](../MODEL_SERVICE_CONTRACT.md#chatgpt账号接入siwc)；管理交互归[界面契约](../INTERFACE_CONTRACT.md)。配置保存注册引用，账号令牌使用Windows DPAPI记录，网络任务在管理页后台运行；生产模型使用同一注册的有效令牌，复用原Agent与只读工具，不引入外部Agent运行时。账号列表只接纳已签发client和已验证身份的注册，失败/取消attempt保留代数但不作为账号；UI编号明确区分身份。技术回归不代替真实OAuth和订阅资格验收。

流式处理调用[公共Responses协议库](../../crates/responses-protocol/README.md)的单一Session并显式选择Native模式；普通Custom与OpenAI固定接入均选择ResponsesOff模式。Pi转换基线只保留在独立移植实验，生产库无兼容特性、请求转换器或JS JSON层，不并行归约或生成便利快照。空completed.output按全部真实done项收尾，原生事实经领域准入保存；普通Responses-Off保留独立应用映射。模块独立测试与生产HTTP工具/恢复场景共同证明接入，不能仅以小模块单独通过视为已装配。层级与职责归ARCHITECTURE。

**Stream evidence**: `crates/responses-protocol/tests/native_session.rs` — raw有序项/usage、queued、缺项/重复/矛盾、done后迟到added、仅done/仅终态、交错正文/思考与错误脱敏；`crates/responses-protocol/src/lib.rs` — 生产公开面编译拒绝回归；`src/model/siwc/stream.rs` — 直接Session调用与领域准入；`src/model/siwc/tests.rs::actual_http_empty_terminal_preserves_streamed_answer_tools_and_resumed_state` — 原实测格式的工具执行/回传/重开；`tests/responses_state.rs::nullable_phase_and_empty_probability_metadata_preserve_native_final_and_replay` — 合法空字段无损保留。

**Evidence**: `src/siwc_auth.rs` — `SiwcConnection::begin_login`、`access_token`、`disconnect`；`src/siwc_auth/oidc.rs` — `verify`；`src/siwc_auth/tests.rs` — `siwc_cancelled_lease_wait_keeps_completed_rotation_and_serializes_other_connection`、账号签名/身份/权限与真实loopback/DPAPI场景；`src/model/siwc/tests.rs` — `actual_http_tool_cycle_and_fresh_session_preserve_native_state_and_frozen_wire`、`actual_http_shared_usage_errors_are_safe_and_classified_without_hidden_retry`、`actual_http_token_threshold_summarizes_and_capacity_rejects_before_network`；`src/app_config.rs::tests::siwc_configuration_is_account_bound_and_supports_thinking_without_changing_api`；`src/model_catalog.rs::tests::siwc_catalog_uses_only_visible_slugs_in_server_order_and_actual_effort`；`src/tui/siwc_configuration.rs::tests` — 未验证编号隐藏、缺邮箱身份标签及登录动作；`src/siwc_auth/tests.rs` — discovery403和初次取消不产生可选账号、断开注册保留；manager/controller/selector账号回归；`tests/cli_views.rs::siwc_cli_refuses_account_storage_inside_bound_repository_before_creating_auxiliary_files`覆盖实际ask及resume入口的零辅助写入。

## Impact Surface

| 修改 | 回归 |
| --- | --- |
| 配置、选择或启动装配 | MS-001；CLI、managed空白/恢复及token容量 |
| 请求、认证、SSE或工具身份 | MS-002、MS-016；wire与model/tools核心循环 |
| OpenAI SDK、Responses配置或协议适用性 | MS-014、MS-002、MS-011；正式工具/恢复、完整raw终态、Off参数、目录/预算、旧cache和密钥表单 |
| 模型身份展示 | cli-views；F3信息投影 |
| 文件接受、确认应用、运行快照或切换恢复 | MS-003、MS-004、MS-005；manager/runtime/UI与共享执行域回归 |
| 独立测试、取消、结果作用域 | MS-006；probe真实本机wire、manager凭据/版本、UI按键 |
| 错误事实、官方作用域和用户提示 | MS-010；SDK/custom/目录wire、原retry、Agent/Trace/History、TUI/ask/probe |
| 思考策略、能力元数据或附属状态 | MS-007；SDK/custom捕获回传、工具前拒绝、原子持久恢复、容量与表单来源 |
| Responses原生状态、接受/回放与压缩保护 | MS-015、MS-007、MS-014；顺序/ID/phase/namespace、批次对应、嵌套与空final、整批持久、重开、旧后端零网络、旧checkpoint拒绝 |
| 目录适用性、资料补缺或新profile预算 | MS-011、MS-007、MS-008、MS-009；精确作用域、三态、完整目录、旧配置/缓存与选择器提示 |
| SDK资料刷新、时间或任务版本推进 | MS-012、MS-009、MS-010；真实本机GET、完整快照、旧设置/成功时间保护、坏文件/认证及多服务队列 |
| 可选资料字段解析、部分接受或来源差异 | MS-013、MS-011、MS-012；身份失败、alias/effort/模态、未知与补缺边界、缓存、旧设置及资料问题阅读 |

## Uncertainties

- Strata真实Chat样本已取得工具闭环证据，但没有完成满256K窗口质量评测。
- 普通API/Custom Responses仍限定关闭思考；SIWC支持受限原生reasoning/message/function_call状态，其他输出类型明确拒绝，不宣称所有模型兼容。
- OpenAI API SDK仅离线验证；用户之后填写key，真实模型目录/生成尚未执行。未知ID不推断协议、工具、容量或none支持；精确官网资料不增加账号权限。用户已反馈SIWC真实登录通过，首次线上协议错误已离线复现/修复，用户确认修复后验证通过，进度归STATUS；首版使用本地摘要建立新上下文，远端压缩Deferred。
- 用户已报告MiMo自定义测试通过，并确认共存及首项调整验收通过；此前MiMo Token Plan SDK工具与同Thread回切真实通过，严格391问答样本未通过。MiMo API SDK和DeepSeek SDK不宣称真实生成验收；本轮思考云端样本以人工测试记录为准，满窗口质量未完成。

运行步骤见[人工测试流程](../model-service-testing.md)，结束的真实样本见[验收归档](../archive/2026-10-10-model-access-closure.md#真实服务样本原文)，进度只看STATUS。
