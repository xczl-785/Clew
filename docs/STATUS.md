# Clew 当前状态

截至 2026-12-30，主线已打标签 `v0.1.5`。功能和专属行为见[能力索引](../capabilities/README.md)，跨能力约束见[共享契约](contracts/BEHAVIOR_CONTRACT.md)。

网络模块已按 [宿主出站网络契约](contracts/HOST_NETWORK_CONTRACT.md) 完整对齐 Clew 自有宿主传输。待 LC 实机体验：Windows 原生 PAC/WPAD 与系统/环境路由切换、macOS 实际系统 SOCKS/绕过、真实服务授权与模型调用；隔离夹具及交叉编译不代表上述实际网络验证。Vertex ADC 官方凭据链已接入同一宿主传输（GCE/AWS metadata保持官方直连）；真实Google Cloud账号、各实际ADC凭据类型和真实网络环境仍待实机体验。

已排入但尚未启动的工作见[计划清单](planned/README.md)。

## 浏览器边界待确认

[浏览器原生边界审计](archive/deliveries/2026-12-31-browser-boundary-audit.md)已在Mac隔离环境完成：本机开发页、HMR、Stop保留手工状态及Agent新Guest origin生命周期回归通过。当前Mac默认Fake-IP DNS下公网预览仍被既有契约拒绝；仅提供真实公网DNS的隔离进程通过公开HTTPS/CDN，不能视作默认通过。网络取舍保留在[Deferred](DEFERRED.md)，Windows、整套可见UI/用户日常体验仍待确认。

## 插件与 MCP 待实机确认

Windows 和 macOS 分别记录以下体验。反馈注明平台、客户端、版本及实际结果，诊断只保留脱敏错误码。

- **真实账号**。在已连接的 GitHub 和通用 [MCP OAuth](../capabilities/mcp-client.md) 服务上，遇到续期超时或临时故障，恢复连接后再发起只读操作，确认可以按需续期。服务明确拒绝旧授权时应提示重新登录。原业务调用不自动重放。
- **Desktop**。更新可用的外部插件后，在插件详情[恢复前版](../capabilities/local-plugins.md#recovering-an-external-package)。核对原有停用选择和工具限制，确认旧凭据与执行授权未恢复，重新授权后再试用。
- **TUI**。在根会话委托 Agent [诊断和维护插件](../capabilities/local-plugins.md#plugin-maintenance-in-a-root-session)。询问状态时不启动服务。在询问模式下先拒绝再批准同版修复，确认拒绝时文件不变，成功后停用的插件仍停用。

## 接手入口

| 关注点 | 权威入口 |
| --- | --- |
| Desktop 日常流、右侧工作区、批注、会话输入 | [桌面能力](../capabilities/desktop-local.md)、[桌面架构](architecture/desktop.md)、[共享 H5 预览](../desktop/preview/README.md) |
| 模型接入、图片输入、用量及缓存 | [模型服务能力](../capabilities/model-services.md)、[模型协议](../capabilities/model-protocols.md) |
| 插件维护、恢复与工具接入 | [本机扩展与插件](../capabilities/local-plugins.md)、[通用 MCP](../capabilities/mcp-client.md) |
| 工具、命令、运行、规则与会话恢复 | [运行时能力](../capabilities/agent-runtime.md)、[子 Agent](../capabilities/subagents.md)、[项目规则](../capabilities/project-instructions.md#行为规则) |

暂缓项和重启条件由 [DEFERRED.md](DEFERRED.md) 维护。原实施方案与固定证据见[归档索引](archive/README.md)与 Git 历史，不在本页重复维护逐批流水账。
