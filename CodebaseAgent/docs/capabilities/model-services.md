# model-services

## Quick Read

- **id**: `model-services`
- **name**: 可配置模型服务
- **summary**: 从启动配置选择命名模型profile，向本地或云端Chat服务发送完整请求，规范化工具批次、usage及稳定错误。
- **scope**: 服务/profile配置、none与环境Bearer认证、当前模型身份、容量策略及主模型/压缩同配置；协议支持范围以当前规则为准。
- **entry_points**: `--profile`、`AppConfig::resolve_model`、`ConfiguredModel::sample_with_usage`
- **shared_with**: `agent-runtime`、`cli-views`、`deepseek-provider`
- **last_verified**: 2026-10-07（配置/入口/wire回归、全测试与真实Strata Chat工具闭环）

## Current Rules

### MS-001: 启动配置决定服务和模型

服务、profile、默认选择、兼容参数及配置时机遵循[模型服务契约](../MODEL_SERVICE_CONTRACT.md)。新Thread创建前验证选择与认证，托管空白页不要求预先提供未使用服务的key；压缩跟随当前profile。

**Evidence**: `src/app_config.rs` — `resolve_model`, `validate_auth`, `profile_selection_is_explicit_and_capacity_is_validated`, `legacy_defaults_and_profile_configuration_fail_early`；`src/main.rs` — `resolve_model_selection`, `execution_limits_for_model`；`tests/cli_views.rs` — profile错误的进程入口验证。

### MS-002: Chat wire保留完整响应和工具批次

ConfiguredModel的Chat请求使用私有HTTP/SSE聚合路径，保留同帧多个调用、跨帧JSON参数、ProviderCallId往返及usage。完整终态与[DONE]缺失、坏身份、重复ID和畸形JSON失败，不返回部分批次。none认证不发送Authorization，loopback不走系统代理。

**Evidence**: `src/model/configured.rs`、`chat_wire.rs`；`configured_wire_tests.rs` — 认证、完整批次/历史ID、usage及错误回归；`chat_wire::tests` — CRLF/UTF8/任意字节分块。

## Impact Surface

| 修改 | 回归 |
| --- | --- |
| 配置、选择或启动装配 | MS-001；CLI、managed空白/恢复及token容量 |
| 请求、认证、SSE或工具身份 | MS-002；wire与model/tools核心循环 |
| 模型身份展示 | cli-views；F3信息投影 |

## Uncertainties

- Strata真实Chat样本已取得工具闭环证据，但没有完成满256K窗口质量评测。
- 本轮阶段1不支持Responses；协议切换和模型菜单按后续阶段验证后更新当前规则。
- DeepSeek公开兼容wrapper继续使用原SDK路径；应用入口统一使用ConfiguredModel。该wrapper不作为修复同帧多调用问题的路径。

运行步骤及真实联调样本见[人工测试流程](../model-service-testing.md)，进度只看STATUS。
