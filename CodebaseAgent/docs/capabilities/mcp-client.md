# 通用 MCP 客户端

## Quick Read

- **id**: `mcp-client`
- **name**: 通用 MCP 客户端
- **summary**: 从受信任的 CBA 用户配置连接明确允许的 MCP 工具，纳入同会话的原审批、调度和持久结果。
- **entry_points**: `mcp.servers`、`McpSession::discover`、普通根会话（含桌面使用的 `app-server --stdio`）；不是 CBA 作为 MCP 服务端。
- **shared_with**: `agent-runtime`、`restricted-commands`、`durable-thread-recovery`、`app-server-stdio`
- **verification**: [分层证据](evidence/mcp-http.md)；合成服务不证明任意第三方兼容。

[外部工具契约](../contracts/MCP_CONTRACT.md)规定行为；[网页检索](web-retrieval.md)的固定 Parallel 客户端仍独立。

## Current Rules

### MCP-001: 可信用户配置与报告范围

现可通过用户级 `config.json` 或 CLI 原 `--config` 指定已有配置。缺 `mcp` 当作无服务；服务默认停用，启用要显式列出允许的原工具名。支持 `streamable_http` 的匿名 HTTPS 或明确的数字回环 HTTP，不接受 URL 凭据、查询、片段或重定向。配置读取和旧历史展示不会联网，不把同一文件在项目中的副本自动采纳。当前生效点是新建或重开运行 Session，未实现配置热加载或旧会话重播。

**Evidence**:
- `src/app_config.rs` — `mcp_configuration_defaults_to_off_and_round_trips_without_a_legacy_migration`；`src/mcp/config.rs` — `McpConfig`。

### MCP-002: 探测、目录与调用归同一会话

真实根会话开始普通回合时，如基线网络明确允许、存在已启用服务，才在模型采样之前握手并分页发现，绑定该 Session 的目录。不可用、白名单之外、取消、新权限拒绝或失效的项不声明为可调用。合格 schema 及服务原工具名固定；模型名是独立、稳定、不挤占内建名称的别名。当前不会在运行中自动重连或重新登记目录；不读取服务全局指令，也不把服务注释当授权。

**Evidence**:
- `src/mcp/mod.rs` — `McpSession`；`src/agent/mod.rs` — `run_turn_steps`。
- `tests/mcp_http_app_server.rs` — `denied_network_disabled_server_and_unknown_alias_are_non_executing`。

### MCP-003: 现有审批和持久结果

目录存在不代表权限允许。每次调用用宿主确认的服务、原名和原 JSON 参数走人工单次 Ask，Auto 不代批，Full Access 禁用 MCP；当前不向子代理继承外部工具。允许后才由监督 Worker 发送 `tools/call`，拒绝没有网络执行。输出有界，当前保留文本及受限结构化内容；远端断连、超时及取消的未确认效果不会重放，网络撤回不额外联网。收尾所测范围、未覆盖平台见[验收](evidence/mcp-http.md)。

**Evidence**:
- `src/tools/approval.rs` — `authorize_mcp` 与 `prepare_authorized_mcp`；`src/mcp/transport.rs`。
- `tests/mcp_http_app_server.rs` — `http_mcp_discovery_manual_approval_and_history_through_real_stdio`、`production_http_deadline_returns_a_tool_error_without_replay`。

## Impact Surface

- 配置和连接变化先对照 MCP-001/002，复验不连接的路径、握手、目录页和正常退出。
- 权限、模型请求或结果变化对照 MCP-003 与原 [Agent 执行](agent-runtime.md) 和[持久恢复](durable-thread-recovery.md)；工具意图本身不是许可或执行事实。
- 当前不提供管理 UI、STDIO 客户端、OAuth、资源访问、图片投影或内置 MCP 服务安装。
