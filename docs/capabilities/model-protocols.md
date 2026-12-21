# model-protocols

## Quick Read

- **id**: `model-protocols`
- **name**: 模型协议、完整响应与状态续接
- **summary**: 将模型 HTTP/SSE 流归约为完整响应，保留工具身份、usage、过程消息和受支持的续接状态。
- **scope**: Chat、ResponsesOff、Custom/OpenAI API Native 与 SIWC Native 的协议准入、回放及预览；服务配置、凭据、目录和工作选择归 [model-services](model-services.md)。
- **entry_points**: `ProductionModel::sample_with_usage`、`ConfiguredModel`、公共 Responses `Session`、`accept_responses_reply`、`replay_responses_history`
- **shared_with**: `agent-runtime`、`durable-thread-recovery`、`tui-conversation`、`model-services`
- **check_on_change**: 请求/批次 MS-002；Chat 思考 MS-007；ResponsesOff/过程 MS-014；原生状态 MS-015/018；Chat 可空字段 MS-017。
- **verification**: 沿用迁入章节的协议测试证据，文档整理未重跑测试。2026-10-21 的第二版过程流式集成记录为 707/0/10，属于该阶段，不是当前最新全库结果；完整验证边界见 [TUI 验证记录](tui-conversation.md#verification-limits-and-history)。

MS编号沿用原model-services的稳定引用；本页MS-017/018分别拥有Chat可空增量与Native装配，服务页用量观测使用MS-019。

## Current Rules

### MS-002: 显式协议保留完整响应和工具批次

ConfiguredModel按显式协议使用私有HTTP/SSE聚合路径。Chat保留同帧多个调用和跨帧JSON参数；关闭思考的Responses使用公共协议核心的ResponsesOff模式，以完整completed output为权威，并核对增量一致性；增量可省略item ID，不接纳SIWC原生收尾或思考。两者保留ProviderCallId往返及usage，坏身份、重复ID、畸形JSON和缺终态失败，不返回部分批次。Responses请求体（Custom与OpenAI SDK）携带`prompt_cache_key`=根ThreadId，Chat请求体不发送该字段；SIWC同样发送根ThreadId。协议边界见[模型协议契约](../contracts/MODEL_PROTOCOL_CONTRACT.md)。none认证不发送Authorization，loopback不走系统代理。所有生产HTTP客户端共用代理入口，Windows分协议设置、环境优先及绕过来源遵循[服务契约](../contracts/MODEL_SERVICE_CONTRACT.md#chatgpt账号接入siwc)。

固定接入流式回归已运行通过：`production::tests` 的 `fixed_provider_preview_precedes_terminal_and_keeps_every_tool_delta`、`fixed_provider_stream_rejects_partial_or_contradictory_facts` 和 `fixed_provider_request_fields_preserve_frozen_sdk_policy`。离线协议验证不代替所有真实服务验收。

SDK配置名称保持兼容，固定接入推理HTTP由工程承接：所有采样统一单次原始SSE，Chat严格聚合每条delta的全部调用并校验成功终态与完整批次；OpenAI按冻结策略使用ResponsesOff或Native Session。genai保留共享转换类型，不再执行生产请求。统一ProductionModel契约隔离类型，SDK错误与自定义错误都按稳定分类进入Agent，不改变重试/取消所有权。

**Evidence**: `crates/responses-protocol/tests/modes.rs` — 两模式ID、收尾、思考/queued、done比较、矛盾/EOF与SDK完整体；`src/http_client.rs::tests` — 分协议、环境覆盖、系统及NO_PROXY绕过与真实HTTP/CONNECT回归；`src/model/configured.rs`、`chat_wire.rs`、`src/model/responses.rs`；`configured_wire_tests.rs`与`responses_wire_tests.rs` — 认证、完整批次/历史ID、usage、终态及矛盾增量回归；`chat_wire::tests` — CRLF/UT任意字节分块；`production::tests` — SDK实际请求、冻结认证、关闭思考、History身份、完整多工具、压缩、401分类与缺失/矛盾终态。


### MS-007: 明确声明的Chat思考与状态续接

DeepSeek SDK和明确声明的DeepSeek兼容自定义Chat支持关闭、服务默认、开启及low/high/max；MiMo API/Token Plan SDK和MiMo兼容自定义Chat仅启停。完整助手响应携带明文思考状态，与工具批次原子提交并恢复；缺少续接必需字段时在执行工具前失败。SDK/custom 与旧普通历史可按目标请求投影续接；来源方言不同或缺少旧思考字段不构成整段拒绝，源历史因果或投影错误仍明确失败。普通API与Custom Responses均支持Native思考，按显式策略保存和回放原生状态；SIWC Native另见MS-018。思考选项由有效配置、同作用域SDK目录的effort元数据或标明来源的官方回退派生，旧高级能力刷新任务移除。

**Evidence**: `src/model/reasoning.rs::tests` — 策略优先级、目标历史投影、容量包含状态及SSE完整批次；`src/model/production.rs::tests` — SDK明文捕获与缺失字段拒绝；`src/model_runtime.rs::tests::reasoning_history_switches_between_sdk_custom_and_plain_history_without_rewriting_threads`；`src/model_capabilities.rs::tests` — 精确模型元数据及测试专用wire探测；`src/model_catalog.rs::tests` — 目录元数据、认证和期限；`src/model_management.rs::tests::sdk_catalog_effort_drives_selector_and_rejects_obsolete_remembered_levels` — 目录优先级、旧偏好档位与凭据轮换；`src/tui/model_selector.rs::tests` — 实际思考选择与确认应用。全套及云端结果另见STATUS与人工测试记录。


### MS-014: OpenAI API SDK与Responses工具恢复

完整 Responses 响应的 `commentary` 独立保存为过程回复，不与最终正文拼接；公共 Session 允许完成时修正早期 phase。消息优先使用 done 阶段的非空值，其次采用终态和 added；两者都省略时仍能保留早期过程标记。只有 commentary、无工具或有效最终回答时拒绝。离线证据：`responses_wire_tests::process_reply_off_commentary_is_not_part_of_final_answer`、`process_reply_off_preserves_early_commentary_when_terminal_omits_phase`；用户可见投影见 [tui-conversation](tui-conversation.md) 的 CV-009；产出频率取决于供应商，不由离线测试保证。

明确 commentary 通过公共 Session 的 `process_preview` 提供源消息快照，独立于最终候选；模型适配层在完整响应校验后提供正式过程消息映射，不将应用 History 编号规则放进协议 crate。Custom Responses、固定 OpenAI 接入和 SIWC Native 共用此路径。离线 HTTP gate 证据：`process_stream_off_commentary_arrives_before_terminal_and_survives_tools`、`fixed_openai_process_stream_precedes_completed_response`、`native_preview_separates_process_messages_and_hides_reasoning`；协议多消息、晚 phase、工具并存及终态正文替换由 `session::process_tests` 验证。Chat 保持第一版行为，不能因 Responses 通过就声明所有协议都提供过程流式。

工程 sdk_stream 拥有单次原始 SSE 请求，主模型与压缩仍用同一冻结配置；配置与目录证据见 [MS-005](model-services.md#ms-005-托管模型管理与修复)。

原始SSE按所选模式校验完整终态及全部output，不用SDK删掉未知项后的视图替代事实；不完整、拒绝及不支持的输出原子失败。GPT-4.1精确无思考模型省略思考参数；其他模型的Off发送none，ServiceDefault省略effort，Enabled发送所选档位。ServiceDefault/Enabled请求encrypted_content并采用Native准入，按认证、端点及精确模型作用域保存和回放原生状态；工具、usage和工具前助手文字沿同一提交恢复路径保留。本地准入不保证服务端接受未知模型策略。

**Evidence**: `production::tests::api_and_custom_responses_round_trip_preserves_encrypted_state_and_cache_affinity` — 工具回传、压缩、缓存key与用量；`production::tests::openai_sdk_preserves_tool_batches_wire_ids_usage_and_stateless_budget`、`openai_sdk_non_reasoning_model_omits_reasoning_parameters`、`openai_sdk_rejects_incomplete_unknown_and_opaque_output_atomically`、`openai_sdk_runs_repository_tools_persists_and_replays_a_fresh_session`。

### MS-015: Responses有序状态与显式新上下文摘要

原生状态准入与回放规则归[模型协议契约](../contracts/MODEL_PROTOCOL_CONTRACT.md#responses有序状态基础)，持久恢复与显式摘要边界归[持久恢复契约](../contracts/PERSISTENCE_CONTRACT.md)。SIWC复用该准入；普通Chat、Custom Responses-Off及OpenAI API SDK不能隐式丢掉状态。摘要从完整合法输入生成，仅明确支持的新上下文模型/Compactor可安装`model_context=new_context`并在原Turn继续；旧状态和真实工具事实仍可审计，工具不重放。

**Evidence**: `src/history/responses.rs` — `ResponsesReplyState`；`src/model/responses_state.rs` — `accept_responses_reply`、`replay_responses_history`；`src/thread_store.rs` — `compact_new_model_context`；`tests/responses_state.rs` — 原生有序状态、真实工具/重开、错配零执行、未交付final保护、`local_summary_explicitly_starts_new_context_and_continues_the_same_turn`；`src/model/siwc/tests.rs` — `actual_http_summary_starts_new_context_then_continues_original_turn`、`actual_http_summary_failure_keeps_native_facts_and_installs_no_checkpoint`、`actual_http_cancel_during_summary_preserves_outputs_without_a_checkpoint`。


### MS-017: Chat nullable 工具增量兼容

共享 Chat 聚合器将可选工具增量字段的 null 视为未更新，保留首片身份并继续拼接参数；最终身份、类型、JSON 与重复 ID 准入保持严格。`chat_wire::tests::nullable_tool_deltas_preserve_interleaved_calls_and_arguments`、`nullable_tool_deltas_do_not_relax_invalid_or_incomplete_batch_admission` 覆盖 Custom/SdkStrict 的合法交错和非法批次；`production::tests::fixed_provider_preview_precedes_terminal_and_keeps_every_tool_delta` 经 HTTP 流覆盖 DeepSeek、MiMo API、MiMo Token Plan。修复前已用新测试复现、修复后通过；模型定向 73/73，该阶段全库 652 passed / 0 failed / 7 ignored，不表示当前最新全库结果。

2026-10-16 真实最小探针：关闭思考时 deepseek-flash、mimo-v2.6-flash（Token Plan）均接受一个工具调用，未执行工具、未发送仓库内容；输出仅为结果类别。MiMo 默认思考的额外探针超出 120 秒观察预算，未获得验证结论。MiMo 普通 API 与 Custom 未做本轮真实服务调用，仅有共享路径离线回归。Responses 与 SIWC 不经过该 Chat 拒绝分支，不将此修复推广为其他协议的兼容性保证。


### MS-018: SIWC Native 流式协议装配

流式处理调用[公共Responses协议库](../../crates/responses-protocol/README.md)的单一Session并显式选择Native模式；应用Custom与OpenAI固定接入均按策略选择ResponsesOff或Native模式。Pi转换基线只保留在独立移植实验，生产库无兼容特性、请求转换器或JS JSON层，不并行归约或生成便利快照。空completed.output按全部真实done项收尾，原生事实经领域准入保存；普通Responses-Off保留独立应用映射。模块独立测试与生产HTTP工具/恢复场景共同证明接入，不能仅以小模块单独通过视为已装配。层级与职责归ARCHITECTURE。

两轮回放测试 `deepseek_responses_phase_update_survives_stream_and_next_request` 覆盖从过程预览到最终回答的阶段变化，并检查第二轮请求保留最终 phase、排除展示用标注。`extension_events_do_not_finish_or_invalidate_a_stream` 验证额外通知不会创建输出项或取代成功终态。

**Stream evidence**: `crates/responses-protocol/tests/native_session.rs` — raw有序项/usage、queued、缺项/重复/矛盾、done后迟到added、仅done/仅终态、交错正文/思考与错误脱敏；`crates/responses-protocol/src/lib.rs` — 生产公开面编译拒绝回归；`src/model/siwc/stream.rs` — 直接Session调用与领域准入；`src/model/siwc/tests.rs::actual_http_empty_terminal_preserves_streamed_answer_tools_and_resumed_state` — 原实测格式的工具执行/回传/重开；`tests/responses_state.rs::nullable_phase_and_empty_probability_metadata_preserve_native_final_and_replay` — 合法空字段无损保留。

## Impact Surface

| 修改 | 回归 |
| --- | --- |
| 请求、SSE、认证头与工具身份 | MS-002、MS-014、MS-018；wire 与 model/tools 核心循环 |
| Chat 可空增量与批次准入 | MS-017、MS-002；Custom/SdkStrict 与固定接入 HTTP 流 |
| 思考策略及历史状态 | MS-007、MS-015；工具前拒绝、原子持久恢复、容量估算；管理侧 MS-003/011 |
| Responses 原生状态、接受/回放及压缩 | MS-015、MS-018；顺序/ID/phase/namespace、整批持久、重开与旧 checkpoint 拒绝 |
| 过程流与最终候选 | MS-014；tui-conversation CV-009/011；重试、取消及正式身份映射 |

## Verification limits

协议复跑入口：`cargo test --offline -p responses-protocol`；OpenAI 装配可按 `openai_sdk` / `openai` 筛选既有测试。切换与历史投影还需覆盖 `history_projection`、`responses_state`、`reasoning_history_switches`、`native_history_projection_admission`、`switched_chat_compaction` 测试族；它们分别检查请求投影、原生状态、同方言续接、原生历史准入和切换后的压缩。命令与测试名是复验入口，不表示本次已执行。

离线 wire/HTTP gate 测试不等同于供应商线上生成验收。Custom Responses与普通API按思考策略选择流模式，Native只接纳已声明的原生状态类型；各服务真实验收与窗口质量限制统一见 [模型服务验证边界](model-services.md#verification-limits)。
