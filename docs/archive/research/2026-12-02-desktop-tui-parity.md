# GUI 与 TUI 行为差异盘点

这是实施前的十二项盘点，记录 `c4a86ab` 时 TUI 和桌面的差别，不代表现状。[后续交付与验证](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-tui-parity.md)基于 `c87fa39` 实施；桌面独有的原生粘贴、仅归档永久删除等取舍以新证据为准。现有能力见 [TUI](../../../capabilities/tui-conversation.md) 和 [桌面](../../../capabilities/desktop-local.md)。

## 发送、队列和本地命令

| 场景 | TUI | GUI |
| --- | --- | --- |
| 首问、普通发送和运行中插话 | 输入按 ID 跟踪，显示提交中并等待持久回执。未交付可用 Ctrl+U 取回。取消时可按规则合并尚未确认的普通插话。 | 接口接纳后可能清空草稿，正式消息在 `input_recorded` 后出现。恢复入口覆盖失败后已记录的首条输入和特定 Skills 失败，普通插话在接纳后、写入前取消时可能没有取回入口。 [TUI 交付](../../../src/tui/steering.rs) · [桌面发送](../../../desktop/src/renderer/index.tsx) · [事实事件](../../../src/app_server/server.rs) |
| Queue 在取消或失败后如何继续 | 按原顺序将剩余 Queue 放回草稿。 | 保留独立待发列表并暂停自动发送，用户手工继续。这是已有桌面策略，启动时再决定统一语义。 [TUI 队列](../../../src/tui/pending_inputs.rs) · [桌面队列](../../../desktop/src/renderer/index.tsx) |
| 手动压缩 | `/compact` 启动独立压缩任务，运行时可排队。 | 能显示自动压缩状态和历史分界，app-server 尚无手动压缩命令。 [TUI 命令分发](../../../src/tui.rs) · [app-server wire](../../../src/app_server_client/wire.rs) |
| 斜杠命令 | 有候选、别名和未知命令反馈。前导空格、多行输入或命令词元内部含斜杠时按普通文本处理。 | 有菜单替代入口，输入框只单独匹配 `/usage`。前导空格经 `trim()` 消失，` /usage` 会被当成本地命令。其他命令可走普通发送。 [TUI 命令规则](../../../src/tui.rs) · [桌面输入分发](../../../desktop/src/renderer/index.tsx) |

## 执行状态和历史

| 场景 | 已知差异 |
| --- | --- |
| 工具与审批 | 两端已有三档权限及人工审批。TUI 工具节点还能显示排队、审核中、已启动、拒绝、审核失败或超时，并展开参数和结构化审批结果。GUI 实时工具节点主要消费名称、输出和错误标志，历史通过拼接文本提供有界参数和结果。 [TUI 工具呈现](../../../src/tui/activity.rs) · [实时投影](../../../src/app_server/server.rs) · [历史投影](../../../src/desktop_data.rs) |
| 工作过程、耗时和本轮改动 | TUI 有按回合组织的工作过程、等待与重试提示、成功回答耗时，以及补丁的受影响路径和单轮净差异。GUI 有流式过程和可展开工具，缺少对应细节。右侧工作树审阅比较整个工作树与 HEAD，另有独立用途。 [TUI 过程](../../../capabilities/tui-conversation.md#工作过程与消息流) · [耗时](../../../src/tui/elapsed.rs) · [补丁详情](../../../src/tui/patch_details.rs) · [桌面审阅](../../../capabilities/desktop-local.md#右侧工作区和审阅) |
| 子代理 | TUI 可搜索直接子方并查看驻留子方实时状态、活动、工具详情和诊断。GUI 有准确 ID 的子方入口并会按事件重新读取列表，详情主要来自持久快照和分页文本，缺少实时活动详情及子方搜索。 [TUI 协作](../../../src/tui/collaboration.rs) · [桌面读取](../../../src/desktop_extensions.rs) · [桌面详情](../../../desktop/src/renderer/Extensions.tsx) |
| MCP 运行态 | TUI 可列出当前会话运行时实际发布的工具。GUI 有待刷新、刷新中、连接和失败状态，也有独立服务检查，但状态接口未枚举当前工具。两端的运行时发布与模型当前窗口实际可调用仍有协议边界。 [TUI MCP 面板](../../../src/tui/mcp_panel.rs) · [GUI MCP 设置](../../../desktop/src/renderer/McpSettingsPane.tsx) · [MCP-009](../../../capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新) |

## 管理与输入

| 场景 | 已知差异 |
| --- | --- |
| Skills 管理 | 两端有 `$` 选择、同名身份区分及提交前复验。TUI 还能逐项启用或禁用、清空所选引用、请求当前会话刷新。GUI 目录界面的刷新会重新读取目录。 [TUI Skills](../../../src/tui/skills_interaction.rs) · [桌面 Skills](../../../desktop/src/renderer/Extensions.tsx) |
| 账号和模型预算 | TUI 有 ChatGPT 登录、重新授权、取消，以及逐模型采用自动上下文预算。GUI 能识别既有授权、显示状态和断开，也能刷新目录和编辑 Custom 模型，缺少前述授权和预算入口。 [TUI 账号](../../../src/tui/siwc_configuration.rs) · [TUI 模型选择](../../../src/tui/model_selector.rs) · [DesktopAPI](../../../desktop/src/shared.ts) |
| 查找与删除 | TUI 按标题和原始提问过滤并支持确认后永久删除。GUI 全局查找只匹配已加载标题，打开会话后可另查正文。GUI 有归档和恢复，永久删除是否纳入桌面待确认。 [TUI 会话选择](../../../src/tui/session_picker.rs) · [GUI 查找](../../../desktop/src/renderer/index.tsx) · [GUI 会话操作](../../../desktop/src/renderer/WorkbenchNav.tsx) |
| 粘贴与语言 | TUI 可折叠长粘贴，提交时还原，支持简体、繁体、英文和跟随系统。GUI 输入框直接放入粘贴正文，界面使用简体中文。 [TUI 编辑](../../../src/tui/input_editor.rs) · [TUI 语言](../../../src/tui/settings_panel.rs) · [GUI 输入](../../../desktop/src/renderer/index.tsx) · [GUI 页面](../../../desktop/src/renderer/index.html) |

## 复核入口

后续选定实施范围时，优先复现三条路径。首问或插话已被接纳但未写入即取消，验证草稿可取回且成功输入不会重复。原 Thread 手动压缩后继续发送，核对压缩任务、队列、历史与模型请求。分别触发普通工具、自动审核和人工审批，核对实时与历史详情及原始 Call/Output。

已接通的 `@` 路径候选、F9 包含忽略项、会话权限、模型和思考档位、用量入口、原 Thread 接力与单写者约束继续作为回归基线。 [桌面现有能力](../../../capabilities/desktop-local.md)
