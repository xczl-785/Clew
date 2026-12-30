# Current Status

截至 2026-12-21。本文维护当前推进重点和待观察事项；已实现能力以[能力索引](capabilities/README.md)为准，可观察语义以[行为契约](contracts/BEHAVIOR_CONTRACT.md)为准。

## Desktop UI 地基迁移（独立分支）

refactor/desktop-ui-foundation 从 cc5adae7 开始，Step 1 与 Wave 1–6 工程交付均完成，29 个旧 CSS 与266处旧护栏发生项全部清零，仅精确上下文圆环例外1。真实默认路径、隔离 Mac Electron/Rust 和独立两遍审查通过（证据与未验项见 [Wave 6 总交付](archive/deliveries/2026-12-29-desktop-ui-foundation-wave6.md)）；等待 LC 最终统一两遍验收，未合 master、未替换应用。历史波次：[Wave 5](archive/deliveries/2026-12-29-desktop-ui-foundation-wave5.md)、[Wave 4](archive/deliveries/2026-12-29-desktop-ui-foundation-wave4.md)、[Wave 3](archive/deliveries/2026-12-29-desktop-ui-foundation-wave3.md)、[Wave 2](archive/deliveries/2026-12-29-desktop-ui-foundation-wave2.md)、[Wave 1](archive/deliveries/2026-12-29-desktop-ui-foundation-wave1.md)、[Step 1](archive/deliveries/2026-12-29-desktop-ui-foundation-step1.md)。

## 实际使用与当前重点

- LC 与朋友已把 Clew（包括 Windows 原生 Desktop 与真实模型供应商链路）用于日常编码和开发，使用至今未反馈阻断性问题。这是日常使用反馈，不是对所有供应商、平台或边界条件的穷尽测试。
- **Desktop 是当前日常推进重心。** TUI 继续作为共享本地 Rust 控制面的现有客户端，界面优化暂缓；重启条件与已保留设计稿见 [Deferred](DEFERRED.md#tui-设计重做)。这不改变双端共享配置、凭据、会话事实和权限语义，同一 Thread 仍为单写者。
- 需要继续观察：真实供应商的账户、网络、权限和上下文行为，以及 Windows 原生输入、窗口、焦点和子 Agent 协作。已有日常使用，不把这些列作「从未实测」；仅在出现具体可复现问题时补相应证据。公共模型目录和回环测试不证明某帐号可调用或命中真实供应商缓存。发行相关的 macOS CI 和在线安装等路径不以日常使用代替验收。

## 本机插件

本机插件 M0–M4 已进入主线。
包含 Context7、GitHub、Notion 和 Google Workspace（Drive/Gmail）原生 Web OAuth 和 REST；Google 默认只读，可分别开启已授权的服务写入。Windows 原生 OAuth 以及 M4 仍需覆盖 Windows 端到端实测。实际平台能力与配置入口见
[本机扩展与插件](capabilities/local-plugins.md)。M4 增加外部包预览/安装、逐项工具授权和本机期望状态迁移。[公共 CIMD](https://xczl-785.github.io/Clew/oauth/client-metadata.json) 已上线并接入本地及发行构建。
GitHub 来源外部插件保留原始 ref 和锁定提交，支持设备登录可访问的私库、插件页只读提醒与手动确认替换。插件设置页可添加、刷新、移除和搜索 GitHub、HTTPS JSON 与本地目录市场，并从条目进入现有安装审阅。外部插件可在已登记项目下经确认启动受管 STDIO：支持包根占位符和标准运行器，安装时不执行脚本或安装依赖。真实 GitHub（含私库）与 Windows 原生待复验。内置 GitHub 的任一有效工具类别组合均提供 `get_me`。
内置 GitHub 仅支持设备登录。切换前的真实会话已验证账号、公开和私有仓库目录、分支、提交、Issue #2 创建至关闭及历史 PR 读取，未辨识该会话凭据来源。Notion 与 GitHub 真实授权验收见 [Deferred](DEFERRED.md#插件体系后续阶段)。

本轮插件列表已按内置固定网格与独立外部分区调整；Windows 裸代理地址、
SOCKS 路由和手动 HTTP/Bearer MCP 代理已补齐。内置/外部 MCP 与 OAuth 后端
命中用户配置的代理时转发原始域名，由代理解析和决定出口；直连仍验证公网 DNS、
不放行 Fake-IP。OAuth 授权页也按同一代理/直连准入规则交接；系统浏览器仍使用它自己的网络设置。
Windows 原生网络体验与真实 OAuth 帐号流程仍待 LC 复验，自动化代理夹具不替代实机验收。

远程 MCP、Google Workspace 运行期、显式配置的本地 STDIO 及内置网页工具均已与 Shell 禁网设置分离。
全局插件与 GitHub CLI 状态检测无需登记项目。Google Workspace 使用固定本机回调和受保护凭据，旧 CLI 用户需一次 Web 授权。Windows 与 macOS 真实账号及撤权、写入仍待实机体验。STDIO 仍要登记项目且受文件系统沙箱约束。
网页联网操作保留 Ask／Auto 审批，与命令联网设置无关；受限 Shell 命令仍默认禁网。

GitHub 工具 Schema 已改为通用离线编译与逐工具降级，不再用小关键字白名单误拒标准约束和注释。公开上游 23 项快照、默认 12 项本地 HTTP 目录/参数回放与桌面诊断夹具已覆盖；这不替代真实账号、Windows 与模型供应商联机复验。边界见 [通用 MCP](capabilities/mcp-client.md)。

## 接手入口

| 关注点 | 权威入口 |
| --- | --- |
| Desktop 日常流、右侧工作区、批注、会话输入 | [桌面能力](capabilities/desktop-local.md)、[桌面架构](architecture/desktop.md)、[共享 H5 预览](../desktop/preview/README.md) |
| 模型接入、图片输入、用量及缓存 | [模型服务能力](capabilities/model-services.md)、[模型协议](capabilities/model-protocols.md) |
| 工具、命令、运行、规则与会话恢复 | [运行时能力](capabilities/agent-runtime.md)、[子 Agent](capabilities/subagents.md)、[项目规则契约](contracts/PROJECT_INSTRUCTIONS_CONTRACT.md) |

暂缓项和重启条件由 [DEFERRED.md](DEFERRED.md) 维护。原实施方案与固定证据见[归档索引](archive/README.md)与 Git 历史，不在本页重复维护逐批流水账。
