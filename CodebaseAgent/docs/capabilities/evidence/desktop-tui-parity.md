# 桌面与 TUI 行为对齐验收

2026-12-02，实施基线 `master@c87fa39`。以[实施前十二项盘点](../../research/2026-12-02-desktop-tui-parity.md)为范围，不重做桌面视觉或底层权限策略。

| 路线 | 可复验判据 | 分项证据 |
| --- | --- | --- |
| 输入和发送 | 首问、继续发送、插话按 ID 区分接纳与持久回执；取消或失败按原顺序恢复普通队列，旁边会话及后续输入不变；重启不自动补发；候选和未知命令不走模型，独立 /compact 不新增用户消息。 | [输入、回执、压缩](desktop-input-delivery.md) |
| 执行和历史 | 区分排队、执行、审批和轮终态；只显示有依据的回合耗时、本轮补丁；不代替右侧工作树审阅。子方只按当前父方和准确 ID 搜索、读取实际驻留活动。 | [活动、补丁和子方](desktop-parity-activity.md) |
| 设置和运行态 | Skills 启停、清引用和会话刷新分别生效；MCP 展示当前会话实际发布的工具，不冒充模型窗口可调用清单；沿用原 ChatGPT 登录权威和逐模型自动预算。 | [Skills、MCP 和模型](desktop-tui-parity-settings.md) |
| 会话和编辑 | 只查登记项目的标题或首问；永久删除只在归档页，确认、取消、写锁及旧归档复核。桌面保持原单层原生输入框，粘贴直接展示全文（含混合草稿），TUI 折叠不改。支持简体、繁体、英语和跟随系统，共用既有偏好。 | [会话与编辑](desktop-sessions-parity.md) · [界面语言](../internationalization.md#桌面接入) |

## 复验入口

- 从 `CodebaseAgent/desktop` 运行 `npm run dev`（Windows 可在 PowerShell 用 `npm.cmd run dev`）。先开一条临时对话验证发送、停止和恢复，勿用重要归档试永久删除。
- 通用设置切换语言再回当前草稿；查看实际模型、MCP、Skills 与工作树页面。作者标签应切换，模型名、项目名、命令、路径、diff、输入及输出保留原值。
- 执行测试使用隔离目录、真实桌面/sidecar 和回环模型夹具，另有真实 renderer 的状态和几何测试。各项描述不会把 Windows 几何模拟、SIWC IPC 测试或 Mac 上的 composition 事件当作 Windows 原生登录、系统级输入法或真实模型验证。
