# Clew 当前状态

截至 2026-12-30，主线已打标签 `v0.1.5`。功能和专属行为见[能力索引](../capabilities/README.md)，跨能力约束见[共享契约](contracts/BEHAVIOR_CONTRACT.md)。

## Desktop UI 地基迁移

`master` 和 `v0.1.5` 已包含 Step 1 至 Wave 6（`3379d6fd` 至 `9126ff17`）。旧样式和旧护栏项已清零，保留一处上下文圆环例外。默认路径、隔离 Mac Electron/Rust 验证与两遍独立审查见 [Wave 6 交付](archive/deliveries/2026-12-29-desktop-ui-foundation-wave6.md)。LC 最终两遍验收和日常应用替换情况仍待确认。

## 实际使用与当前重点

- LC 与朋友已把 Clew（包括 Windows 原生 Desktop 与真实模型供应商链路）用于日常编码和开发，使用至今未反馈阻断性问题。这是日常使用反馈，不是对所有供应商、平台或边界条件的穷尽测试。
- **Desktop 是当前日常推进重心。** TUI 继续作为共享本地 Rust 控制面的现有客户端，界面优化暂缓；重启条件与已保留设计稿见 [Deferred](DEFERRED.md#tui-设计重做)。这不改变双端共享配置、凭据、会话事实和权限语义，同一 Thread 仍为单写者。
- 需要继续观察：真实供应商的账户、网络、权限和上下文行为，以及 Windows 原生输入、窗口、焦点和子 Agent 协作。已有日常使用，不把这些列作「从未实测」；仅在出现具体可复现问题时补相应证据。公共模型目录和回环测试不证明某帐号可调用或命中真实供应商缓存。发行相关的 macOS CI 和在线安装等路径不以日常使用代替验收。

## 本机插件

Context7、GitHub、Notion、Google Workspace 及外部插件管理已进入主线。配置与工具范围见[本机插件](../capabilities/local-plugins.md)，发现、分页和审批边界见 [MCP 客户端](../capabilities/mcp-client.md)。

### 待实机复验

- **Google Workspace**：`v0.1.5` 使用原生 Web OAuth 和 REST，旧 CLI 用户须重新授权一次。在 Windows 和 macOS 上复验真实授权、续期、撤权和写入。100 MiB 实传、真实 PDF 附件与 macOS 原生界面尚未实测。
- **Notion**：[公共 CIMD](https://xczl-785.github.io/Clew/oauth/client-metadata.json) 已上线。用带[该元数据](../assets/mcp-oauth/README.md)的构建验证授权、回调和工具发现，保留仅支持动态注册的服务兼容性。
- **GitHub**：内置插件仅支持[设备登录](../capabilities/local-plugins.md#github-device-login)。旧会话验证过账号、私库、分支、提交、Issue #2 创建至关闭和历史 PR 读取，凭据来源未辨明。移除静态凭据后仍需复验设备提示、私库、续期、PR 写入、注销、文件正文和超长预览。
- **大工具目录**：已覆盖公开上游 23 项快照、默认 12 项本地 HTTP 回放、桌面诊断和超限分页落盘、切片读取与会话关闭失效。仍需在 Windows 原生入口和真实供应商上复验 GitHub 仅选 Issues 时的账号查询、复杂目录、分页及模型调用。
- **外部插件**：用 Windows 原生入口复验 GitHub 公开与私有源、令牌过期或失效。检查受管本地服务的授权、调用与进程退出，用测试仓库验证更新确认与授权重置。
- **网络**：Windows 裸代理地址、SOCKS、HTTP/Bearer MCP 与 OAuth 的自动化夹具不能替代 LC 的原生网络及真实账号体验。复验时区分系统浏览器代理、宿主代理和 Shell 网络权限。

## 接手入口

| 关注点 | 权威入口 |
| --- | --- |
| Desktop 日常流、右侧工作区、批注、会话输入 | [桌面能力](../capabilities/desktop-local.md)、[桌面架构](architecture/desktop.md)、[共享 H5 预览](../desktop/preview/README.md) |
| 模型接入、图片输入、用量及缓存 | [模型服务能力](../capabilities/model-services.md)、[模型协议](../capabilities/model-protocols.md) |
| 工具、命令、运行、规则与会话恢复 | [运行时能力](../capabilities/agent-runtime.md)、[子 Agent](../capabilities/subagents.md)、[项目规则](../capabilities/project-instructions.md#行为规则) |

暂缓项和重启条件由 [DEFERRED.md](DEFERRED.md) 维护。原实施方案与固定证据见[归档索引](archive/README.md)与 Git 历史，不在本页重复维护逐批流水账。
