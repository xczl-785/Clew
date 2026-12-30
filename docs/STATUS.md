# Clew 当前状态

截至 2026-12-30，主线已打标签 `v0.1.5`。功能和专属行为见[能力索引](../capabilities/README.md)，跨能力约束见[共享契约](contracts/BEHAVIOR_CONTRACT.md)。

## 本机插件

Context7、GitHub、Notion、Google Workspace 及外部插件管理已进入主线。配置与工具范围见[本机插件](../capabilities/local-plugins.md)，发现、分页和审批边界见 [MCP 客户端](../capabilities/mcp-client.md)。

### 待实机复验

- **Google Workspace**：`v0.1.5` 使用原生 Web OAuth 和 REST，旧 CLI 用户须重新授权一次。在 Windows 和 macOS 上复验真实授权、续期、撤权和写入。100 MiB 实传、真实 PDF 附件与 macOS 原生界面尚未实测。
- **Notion**：[公共 CIMD](https://xczl-785.github.io/Clew/oauth/client-metadata.json) 已上线。用带[该元数据](../assets/mcp-oauth/README.md)的构建验证授权、回调和工具发现，保留仅支持动态注册的服务兼容性。
- **GitHub**：内置插件仅支持[设备登录](../capabilities/local-plugins.md#github-device-login)。旧会话验证过账号、私库、分支、提交、Issue #2 创建至关闭和历史 PR 读取，凭据来源未辨明。Windows 和 macOS 待实机核对申请设备码、弹窗确认、系统接手浏览器后的等待提示和取消，再复验私库、续期、PR 写入、注销、文件正文和超长预览。
- **跨窗口续期**：按 [MCP-006](../capabilities/mcp-client.md#mcp-006-http-oauth-显式授权) 在 Windows 和 macOS 上用真实账号复验。断网导致续期请求无法发出时保留登录，恢复联网后从另一窗口调用。续期中取消请求、断开账号或换号，再核对两个入口均未使用旧凭据。
- **大工具目录**：已覆盖公开上游 23 项快照、默认 12 项本地 HTTP 回放、桌面诊断和超限分页落盘、切片读取与会话关闭失效。仍需在 Windows 原生入口和真实供应商上复验 GitHub 仅选 Issues 时的账号查询、复杂目录、分页及模型调用。
- **插件包管理**：在 Windows 和 macOS 的原生入口复验内置包修复、GitHub 公开与私有子目录恢复、更新失败保留旧版和更新后重新授权。检查本地运行器变化后需重新确认，重试清理旧资源不卸载当前版本。
- **插件状态与恢复**：用原生 Desktop 从市场预览、安装并打开已有会话，再更新、停用、恢复和卸载。对照列表、详情与 TUI `/mcp`，确认能区分包损坏、授权不可用、网络失败和部分工具可用。阶段内已分别验证关键操作与状态映射，整条原生操作路径待实机体验。
- **已有会话**：在 Desktop 和 TUI 的已有对话中安装、更新和停用插件，核对根会话与受管子会话的下一普通回合采用最新技能和工具范围。已用本地 app-server 回环验证[工具搜索](../capabilities/mcp-client.md#mcp-010-大目录的宿主搜索)能在原会话重新加载变化的定义，真实供应商和 macOS 待验。
- **MCP 连接**：对照 [MCP-009](../capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新)，在实际服务和 macOS 上复验服务端目录变化后，原调用保留结果，下一回合在同一连接更新工具。
- **网络**：[内置服务的 TUN 兼容](../capabilities/local-plugins.md#proxies-and-connection-diagnostics)已用 Windows 隔离数据目录、关闭显式代理的 IPv4 Fake-IP 环境验证。GitHub 取得设备码，Notion 生成授权地址，两者均在打开浏览器前取消，Context7 连接成功。仍需复验真实账号授权、续期与工具调用、Google Workspace、IPv6 Fake-IP 及 macOS。Windows 裸代理地址、SOCKS、HTTP/Bearer MCP 与 OAuth 仍待 LC 原生网络体验，区分系统浏览器代理、宿主代理和 Shell 网络权限。

## 接手入口

| 关注点 | 权威入口 |
| --- | --- |
| Desktop 日常流、右侧工作区、批注、会话输入 | [桌面能力](../capabilities/desktop-local.md)、[桌面架构](architecture/desktop.md)、[共享 H5 预览](../desktop/preview/README.md) |
| 模型接入、图片输入、用量及缓存 | [模型服务能力](../capabilities/model-services.md)、[模型协议](../capabilities/model-protocols.md) |
| 工具、命令、运行、规则与会话恢复 | [运行时能力](../capabilities/agent-runtime.md)、[子 Agent](../capabilities/subagents.md)、[项目规则](../capabilities/project-instructions.md#行为规则) |

暂缓项和重启条件由 [DEFERRED.md](DEFERRED.md) 维护。原实施方案与固定证据见[归档索引](archive/README.md)与 Git 历史，不在本页重复维护逐批流水账。
