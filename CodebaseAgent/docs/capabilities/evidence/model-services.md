# model-services 实现与回归定位

本页供修改后的证据定位与回归选择使用，按[能力正文](../model-services.md)的稳定规则分组；当前行为与影响面由正文拥有。本页保留既有测试名称、执行记录及其限制，列出测试不表示本次已运行。涉及真实服务或终端的验证范围仍按原记录判断。

## 配置与启动

对应规则：MS-001: 启动配置决定服务和模型

**Evidence**: `src/model_management.rs` — `apply_debug_model`；`src/app_config.rs` — `ServiceBackend`, `resolve_model`, `validate_auth`, `sdk_and_custom_are_explicit_and_old_custom_documents_keep_their_backend`；`src/model_runtime.rs` — `ModelSnapshot::prepare`；`tests/cli_views.rs` — profile错误的进程入口验证。

## 模型切换与回退

对应规则：MS-003: 托管TUI空闲切换模型

**Evidence**: `src/model_management.rs::tests` — `file_poll_accepts_new_valid_settings_without_publishing_a_new_running_model`, `external_deletion_blocks_next_question_and_stale_confirmation_checks_the_actual_file`；`src/model_runtime.rs::tests` — 同Thread成功、候选失败回退、双重失败、认证只解析一次、`sdk_and_custom_keep_the_same_thread_and_failed_switch_restores_the_frozen_backend`；`src/tui/model_selector.rs::tests` — 版本化模型/思考选择、取消保持旧选择、详情列宽省略；`src/tui.rs` — 草稿/历史/共享执行域回切测试。

## 配置事务与凭据

对应规则：MS-004: 单一配置提交与独立凭据基础

**Evidence**: `src/config_store.rs::tests` — 外部冲突、锁、备份恢复、崩溃残留、仓库与符号链接写保护、凭据失败回滚；`src/credentials.rs::tests` — 唯一新假凭据读/写/删除；`tests/cli_views.rs` — 显式单来源、固定用户位置和restore离线入口。

## 管理修复与草稿

对应规则：MS-005: 托管模型管理与修复

**Evidence**: `src/model_management.rs::tests` — 默认/当前、稳定ID、共享密钥、表单版本、读取错误、编辑器只读边界、`switching_mimo_api_and_token_plan_requires_an_explicit_new_credential`、`provider_save_updates_custom_target_and_preserves_other_profiles`、`provider_target_and_failed_secret_save_leave_all_configuration_untouched`；`src/tui/provider_configuration.rs::tests` — `explicit_reload_rebases_modified_fields_and_retains_latest_hidden_settings`、`sdk_form_has_only_masked_key_and_retains_legacy_service_fields`；`src/tui/model_management.rs::tests` — `overlay_shortcuts_and_provider_esc_do_not_cross_into_selection`、`file_repair_returns_to_the_same_draft_and_exit_checks_unsaved_input`、`file_repair_confirmation_and_mouse_preserve_parent_and_cancel_before_return`；`src/tui/config_files.rs::tests` — 恢复/新建确认及取消；`src/tui.rs` — 管理覆盖与未发送草稿投影；`tests/cli_views.rs` — 受管配置修复生命周期与文件恢复入口无默认拒绝。

## 管理弹窗呈现

对应规则：MS-005: 托管模型管理与修复

实现：`src/tui/modal.rs`及各管理页面的`presentation`/`draw`；证据：`management_modal_retains_dimmed_conversation_and_draft_at_supported_sizes`，`export_modal_text_renderings`导出的TestBackend字符网格。当前体验验收见STATUS。

## 搜索、鼠标与终端光标

对应规则：MS-005: 托管模型管理与修复

实现：`tui/model_selector.rs`的`mouse`/`draw_search`、管理页事件转发及TUI光标样式切换；证据：`search_draw_exposes_native_cursor_and_edits_immediately`、`mouse_uses_rendered_scrolled_rows_and_hover_never_applies`、`single_line_viewport_scrolls_past_service_heading_and_arrows_still_move_candidates`、`long_unicode_search_keeps_cursor_visible_and_paste_is_single_line`、`mouse_model_then_thinking_matches_keyboard_application_and_unavailable_stays_open`及`model_modal_routes_paste_hover_wheel_and_click_without_touching_background`。光标闪烁由支持相应指令的宿主终端执行，TestBackend不验证宿主终端的闪烁行为。

## OpenAI API SDK 接入

对应规则：MS-005: 托管模型管理与修复

证据：`app_config::tests::openai_sdk_uses_responses_and_keeps_explicit_auth_and_reasoning_boundary`、`model_management::tests::openai_sdk_catalog_profiles_use_responses_and_preserve_existing_settings`、`model_metadata::tests::openai_evidence_is_protocol_specific_exact_and_endpoint_scoped`、`tui::provider_configuration::tests::openai_sdk_entry_uses_existing_key_form_without_custom_fields`。

## Custom 草稿验证

对应规则：MS-006: Custom草稿连接验证

**Evidence**: `src/model_probe.rs::tests` — `probe_question_and_tool_roundtrip_use_the_real_wire_without_research_tools`, `probe_cancellation_and_outer_deadline_discard_delayed_wire_answers`；`src/model_management.rs::tests` — `draft_probe_refuses_external_file_change_before_network_start`、`draft_probe_uses_ephemeral_key_and_leaves_configuration_and_credentials_untouched`、`draft_probe_freezes_credentials_once_and_binds_scope_to_the_wire_key`、`draft_probe_queued_result_is_rejected_after_cancel_version_or_credential_change`；`src/tui/provider_configuration.rs::tests` — `custom_buttons_dispatch_draft_probe_and_save_with_unique_revisions`、`configured_check_stays_green_when_selected_and_old_probe_result_is_hidden`。

## Provider 保存与目录补缺

对应规则：MS-008: Provider配置与后台目录补全

**Evidence**: `src/model_management.rs::tests` — `sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing`、`sdk_provider_save_runs_background_directory_and_adds_profiles_without_apply`、`explicit_sdk_directory_retry_adds_profiles_without_configuration_overlay`及目录过期回归；`src/tui/provider_configuration.rs::tests` — `custom_capacity_defaults_are_empty_placeholders_and_numbers_override`、`multiprofile_custom_requires_explicit_target_and_keeps_all_choices`、`provider_wheel_moves_viewport_immediately_and_form_background_is_inert`；`src/tui.rs::tests::provider_modal_routes_custom_mouse_buttons_to_management_commands`；`src/tui/model_selector.rs` — F5发现命令及提示回归。

## 接入记忆与作用域

对应规则：MS-009: 跨重启模型接入记忆

**Evidence**: `config_store::tests::model_memory_commit_is_separate_conflict_checked_and_readonly_guarded`；`model_management::tests::memory_survives_restart_but_scopes_key_endpoint_backend_source_and_model_identity`（临时文件/fake凭据，含取消、失败、原reasoning修改、配置字节不变）；`memory_corruption_and_write_failure_do_not_break_configuration_or_model_selection`。持久文件检查不含fake明文key/认证引用或ModelAuth。

**2026-11-12存储拆分**：`model_state_uses_new_filename_and_ignores_legacy_memory`、`model_state_and_cache_have_independent_versions`覆盖新路径、旧文件忽略、独立CAS与保护路径；`corrupt_or_missing_catalog_cache_preserves_model_state_and_salt`、`catalog_cache_without_its_state_is_not_adopted`覆盖salt和用户状态边界；`lifecycle_delete_retries_cache_failure_after_state_cleanup`、`custom_deletion_rebuilds_corrupt_cache_without_losing_unrelated_state`覆盖部分清理和坏缓存恢复。脚本夹具见`scripts/tests/storage-maintenance.Tests.ps1`；实际交付与平台边界见[交付记录](../../archive/2026-11-12-model-access-storage-delivery.md)。

## 启动选择优先级

对应规则：MS-009: 跨重启模型接入记忆

**启动恢复补充证据**: `startup_restores_last_success_without_default_but_explicit_and_default_have_priority`，无默认重启、明确选择优先、删除last不任选。

## 网络与操作错误

对应规则：MS-010: 接入操作的安全错误提示

**Evidence**: `src/model/failure_facts.rs` — 网络安全事实；`src/model/production.rs::tests::sdk_wire_http_facts_preserve_classification_and_do_not_expose_error_bodies`；`tests/model_retry.rs::safe_facts_reach_turn_error_without_changing_trace_or_history`；Custom/Responses wire事实回归；`src/access_diagnostics.rs::tests` — 官方作用域、HTTP歧义、目录404；`src/tui.rs::access_feedback_regression` — 实际实时错误投影；`src/model_probe.rs::tests::draft_http_failure_keeps_status_and_does_not_expose_body_or_guess_model_missing`；`src/model_catalog.rs::tests::catalog_http_failure_preserves_status_and_safe_repair_guidance`；`src/tui/model_selector.rs::tests::existing_service_models_still_expose_catalog_failure_without_unavailable_retry`。

## 配置提交与共享确认

对应规则：MS-010: 接入操作的安全错误提示

**配置反馈证据**：`config_store::tests::commit_failures_have_typed_causes_and_keep_disk_untouched`、`credential_failures_are_safe_and_cleanup_keeps_primary_cause`、`recovery_failures_are_backup_errors_and_blocked_write_is_write_failure`；`model_management::tests::invalid_save_and_reload_have_typed_causes_and_preserve_accepted_configuration`、`sdk_save_success_is_separate_from_safe_catalog_preparation_failure`；`tui/provider_configuration::tests::ordinary_shared_word_error_never_grants_shared_confirmation`、`typed_shared_confirmation_lists_affected_models_without_closing`、`shared_feedback_scrolls_all_affected_items_without_moving_form_focus`、`save_failure_overrides_probe_only_until_actual_draft_change`、`shared_confirmation_is_invalidated_by_keyboard_paste_and_protocol_edits`、`shared_confirmation_survives_navigation_and_unchanged_input`、`shared_confirmation_after_edit_requires_prompt_before_persisting`、`explicit_reload_rebases_modified_fields_and_retains_latest_hidden_settings`；文件页操作提示、确认及既有事务/作用域回归。

## 适用性与预算

对应规则：MS-011: 模型适用性与预算资料

**Evidence**: `src/model_facts.rs` — 共同目录、字段问题与三态资料定义，旧模块路径通过re-export保持兼容；`model_metadata::tests` — 精确资料、覆盖端点、音频字段证据、真实旧sidecar兼容；`model_catalog::tests::catalog_display_name_does_not_replace_execution_id`；`model_management::tests::mixed_catalog_keeps_unknown_profiles_and_preserves_existing_audio_configuration`、`modality_evidence_isolated_by_key_endpoint_and_backend_keeps_current_instance_running`、`sdk_initial_budgets_use_limits_without_overwriting_existing_defaults`、`sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing`；`model_budget::tests` — 实际字段优先、精确容量、未知/较小/不可能容量；`tui::model_selector::tests::capacity_notice_distinguishes_sources_and_never_overrides_errors` — 来源、错误优先级和窄窗口。

## 目录刷新与版本

对应规则：MS-012: SDK资料显式刷新与成功时间

**Evidence**: `model_management::tests::explicit_existing_sdk_refresh_gets_new_members_without_changing_working_settings`、`own_catalog_population_does_not_expire_other_completed_or_pending_services`、`owned_version_advance_does_not_override_changed_credentials_or_old_success_time`、`sdk_save_replaces_same_service_foreground_refresh_with_one_background_job`、`snapshot_refresh_replaces_missing_fields_and_empty_catalog_without_deleting_profiles`、`external_file_change_cannot_be_rebased_as_owned_catalog_population`、`bad_or_unreadable_config_never_accepts_refresh_or_repairs_it_implicitly`；原目录失败/取消/作用域回归；`model_metadata::tests::old_catalog_cache_preserves_preferences_and_last_selection`；`tui::model_selector::tests` — 刷新目标、重复获取、时间、旧cache、时钟倒退、来源/错误优先级与小窗口。

## 可选字段与来源差异

对应规则：MS-013: 可选字段隔离与来源差异

**Evidence**: `model_catalog::tests::optional_catalog_damage_does_not_discard_valid_members_or_fields`、`all_capacity_aliases_are_checked_and_invalid_values_do_not_mask_valid_ones`、`identity_and_array_failures_still_reject_whole_directory`及标签/partial effort回归；`model_metadata::tests::damaged_fields_block_only_their_own_official_fallback_and_valid_fields_stay_actual`；`model_memory::tests` — 问题往返、旧字段省略/偏好、无界/重复/派生差异拒收；`model_management::tests::partial_refresh_keeps_profiles_and_replaces_issues_without_reviving_old_fields`、`all_insufficient_directory_is_cached_and_reported_without_creating_profiles`及原身份失败/作用域/时间保护；`tui::model_selector::tests::field_issues_cycle_without_editing_search_or_model_and_keep_time_visible`、`missing_sdk_with_only_insufficient_models_explains_why_no_profile_was_added`。

## SIWC 授权与生产接入

对应规则：MS-016: ChatGPT账号授权与生产模型接入

**Evidence**: `src/siwc_auth.rs` — `SiwcConnection::begin_login`、`access_token`、`disconnect`；`src/siwc_auth/oidc.rs` — `verify`；`src/siwc_auth/tests.rs` — `siwc_cancelled_lease_wait_keeps_completed_rotation_and_serializes_other_connection`、账号签名/身份/权限与真实loopback/DPAPI场景；`src/model/siwc/tests.rs` — `actual_http_tool_cycle_and_fresh_session_preserve_native_state_and_frozen_wire`、`actual_http_shared_usage_errors_are_safe_and_classified_without_hidden_retry`、`actual_http_token_threshold_summarizes_and_capacity_rejects_before_network`；`src/app_config.rs::tests::siwc_configuration_is_account_bound_and_supports_thinking_without_changing_api`；`src/model_catalog.rs::tests::siwc_catalog_uses_only_visible_slugs_in_server_order_and_actual_effort`；`src/tui/siwc_configuration.rs::tests` — 未验证编号隐藏、缺邮箱身份标签及登录动作；`src/siwc_auth/tests.rs` — discovery403和初次取消不产生可选账号、断开注册保留；manager/controller/selector账号回归；`tests/cli_views.rs::siwc_cli_refuses_account_storage_inside_bound_repository_before_creating_auxiliary_files`覆盖普通界面及文件恢复入口的零辅助写入。

## 登录端口隔离

对应规则：MS-016: ChatGPT账号授权与生产模型接入

登录隔离证据：`src/siwc_auth/login.rs::tests::siwc_callback_binding_allocates_independent_loopback_listeners`、`siwc_callback_binding_falls_back_without_closing_occupied_listener`，及 `src/siwc_auth/tests.rs::siwc_cancel_closes_only_owned_callback_and_old_result_cannot_reactivate`。测试域使用独立临时端口，生产仍优先 1455、占用时回退；此变更不扩大认证或平台支持。既有并行重复验证范围见[登录测试交付](../../archive/2026-10-22-login-test-isolation.md)，本次未重跑。

## 生命周期与按轮读取

- `src/agent/mod.rs::PreparedTurn`、`run_turn_input`及`agent/turn_preparation_tests.rs`：每新轮一次，内部Step冻结，失败不调用旧模型或提前写问题，工具映射保留准备器。
- `src/turn_model.rs::TurnModelSource`及测试：读取选定配置及原profile，文件相同而key值变化也更新，坏配置拒绝，修复后可继续，隐藏/默认变化不换profile。
- `src/model_runtime.rs::SessionFactory::bind_turn_model`、`main.rs`及`subagent_tools/recovery_tests.rs`：主/子及恢复路径接入，恢复原profile采用当前模型，历史保留。
- `src/model_management.rs`的lifecycle测试、`app_config.rs`的disconnected_sdk/hidden_service测试及`src/tui/provider_configuration.rs`：清认证、关联删除、可见性、版本确认及三语入口。
- `src/approvals.rs::turn_reviewer_tests`：更新一个Session reviewer不改变共享策略版本、其他Session reviewer或pending请求。

## 缩窗轮前压缩

- `cargo test --locked --test model_downshift --test model_downshift_stdio`：内存切换和同一 Thread 冷恢复；真实 Mac Rust stdio 加回环替身可从两个同名模型的独立实例看见「旧普通 → 旧摘要 → 新普通」，不是按显示名或第三实例路由。断言旧摘要不含本轮原文/显式 Skill，新模型包含一次原文及摘要；真实日志归属旧实例的用量且没有虚构 Step。
- 功能夹具覆盖旧模型失败、拒绝、取消、无须压缩、组合仍过窗、多个已落盘工具回执无重播，同文协作身份、只因本轮输入才超窗、旧模型失败后用户改用宽窗口及现有手动压缩继续。`src/turn_model.rs` 定向覆盖失效凭据、删除 profile、同名实例替换、会话内已知旧端点改动；不请求真实服务。
- 已知对照：[开放 Codex 89461ea 轮前流程](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/core/src/session/turn.rs)及[同版本回归](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/core/tests/suite/compact.rs)，借鉴「上一模型摘要、本轮输入另保留」时序，不引入其远端压缩。
- 未用真实模型、凭据、费用、Electron 或 Windows；本地替身不代表实网摘要质量、真实 tokenizer 或计价。向后读取旧历史有效；旧日志缺完整上一身份不能补造。
