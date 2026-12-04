# Current Status

本文记录当前交付状态、下一动作和开放的验收义务。行为看[契约入口](contracts/BEHAVIOR_CONTRACT.md)，能力看[能力索引](capabilities/README.md)，阶段来源和验证经过见[归档](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| 主线 | `master` 是主线。桌面视觉、会话权限、MCP 同会话刷新、内置 `cba-docs` 和本轮 GUI/TUI 行为对齐已合主。 |
| 下一动作 | 右侧工作区 V1 标签闭环、V2 明确选择外部只读文件已合主，Windows 待集中复验；V3 浏览器刷新及 Guest 可视区截图在独立 `feature/cba-browser-refresh-capture` 交付，窄窗自动收起独立 fix。HTML 执行、历史前后退、持续指针和暂停旧 fix 不自动启动。 [V1](capabilities/evidence/desktop-workspace-lifecycle.md) · [V2](capabilities/evidence/desktop-workspace-external-file.md) · [V3](capabilities/evidence/desktop-browser-v3.md) |
| GUI/TUI 复验 | 在 Windows 真机复验输入与取消恢复、工作树/模型/MCP 页面切语种、正式 ChatGPT 登录和系统控件。其他桌面差别按实际使用再开题，不自动承接其他 Deferred。 [本轮证据](capabilities/evidence/desktop-tui-parity.md) · [视觉验收点](capabilities/evidence/desktop-workbench-layout.md) |
| 交付约束 | 桌面独立安装，使用同源 Rust 和共享配置/历史。不同会话可并行，同一 Thread 保持单写者。不因验证重启用户现有应用。 [桌面契约](contracts/DESKTOP_CONTRACT.md) |
| 验证边界 | 构建、夹具、原生平台、真实模型和用户体验分别记证据。新主题由用户选定后进入实施。 |

## 待验收与复验

| 主题 | 已有证据与下一项检查 |
| --- | --- |
| 运行状态可见性 | 已按 Rust→stdio→GUI/TUI 核对生命周期并修复 GUI 压缩/尝试投影与当前状态单槽；普通成功提示另补 5 秒自动退场，必要动作/错误保留；待 Windows 用户体验。[通知证据](capabilities/evidence/desktop-toast-lifetime.md) · [矩阵、证据和边界](capabilities/evidence/desktop-runtime-status.md) |
| GUI/TUI 行为对齐 | 普通发送/Queue/本地命令、执行和协作、设置、会话管理与界面语言按本轮边界交付。桌面保持单层原生编辑框并直接显示粘贴全文；TUI 折叠不受影响。 [入口、证据和未验证项](capabilities/evidence/desktop-tui-parity.md) |
| 桌面布局与权限 | 视觉提交 `8e6380e` 已在主线。Windows 已以 Electron、Rust 和隔离模型覆盖权限确认、各会话独立保存、运行中切档和释放后恢复。真实用户布局与权限体验仍待确认。 [视觉验收点](capabilities/evidence/desktop-workbench-layout.md) · [桌面能力](capabilities/desktop-local.md) |
| MCP 同会话刷新 | 旧 Thread 恢复、Custom Chat Completions 固定入口、回环审批和撤回已有确定性证据。官方 `gpt-6.1-sol` 的新增工具样本命中 1,856 个输入 token。该端点接受旧顶层工具的同名追加请求，但实际调用仍用旧参数。Agent Board 原对话、桌面/TUI 真实模型体验和其他端点缓存仍待验。 [当前 MCP 规则](capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新) · [Windows STDIO 证据](capabilities/evidence/mcp-stdio.md#agent-board-参数校验) |
| 内置 Skills | PR #1 的合入提交为 `501c4cd`，含系统来源与首版 `cba-docs`。证据分别覆盖架子阶段的 Rust 回归、首版内容检查及平台限制。真实模型自主选用、Windows 实机和分发体验仍待确认。 [系统 Skill 证据](capabilities/evidence/system-skills.md) |
| TUI 终端体验 | 标题栏三帧动效和输入溢出间距已交付。实际标签页、任务栏预览、退出恢复和多行编辑体验待复核。早期 P10 实际终端验收仍由独立任务维护。 [标题动效](capabilities/evidence/tui-conversation.md#标题动效) · [底部间距](capabilities/evidence/tui-conversation.md#底部间距) · [P10 状态](../interaction-redesign/STATUS.md) |
| 切换到更小窗口的首轮压缩 | 已由 `1ce0a10` 合入主线。Mac 真实 stdio 加受控请求验证；待用户使用桌面模型选择或 TUI `/model`，先在此版本以原大模型成功完成至少一个普通轮，再在原长对话切小并发送下一条。 [边界和复验](capabilities/model-services.md#切换到更小窗口的首轮压缩) |
| 本批主线待试 | 桌面按明确行号跳源码、TUI 长历史布局、小窗口模型续接、桌面图片附件/历史查看供集中试用。逐项证据：[源码跳行](capabilities/evidence/desktop-workspace-files.md)、[长历史](guides/tui-performance.md)、[模型续接](capabilities/evidence/model-services.md)、[图片](capabilities/evidence/desktop-user-images.md)。未把本机合成回归替代用户体验、真实模型或其他平台验收。 |
| 手动压缩 | 已技术交付并安装，待用户用原 Thread 核对独立压缩任务、输入接续和恢复。 [原交付](archive/2026-11-10-manual-compaction-delivery.md) |
| 模型资料、预算和原生思考 | 选择器与 F6 预算采用、SDK 扩展已有测试及安装证据。真实账号、网关和各模型的质量仍待验证；偶发 SIWC 未知事件按独立现场证据处理。 [模型扩展交付](archive/2026-11-09-provider-expansion-delivery.md) · [SIWC 待核](DEFERRED.md#gpt账号偶发responses未知事件拒绝) |
| 用量、缓存和编码规则 | 待复验真实模型多轮和重启后的用量累计、其他端点缓存、项目规则与编码行为。旧日志计量不完整的边界按持久契约处理。项目根标记与 @ 忽略项已有离线回归和安装，仍待终端体验。 [持久用量契约](contracts/PERSISTENCE_CONTRACT.md#请求用量持久化) · [前序证据](archive/2026-11-05-recent-delivery-history.md) · [规则与文件候选](archive/2026-11-09-rule-discovery-and-file-search.md) |
| 默认权限与 macOS 沙箱 | 全局新对话默认档位已有技术验证，用户体验待确认。macOS 已有 Seatbelt 夹具和安装证据，真实模型任务与宿主回收边界继续独立验收。 [默认权限](archive/2026-11-09-deferred-review.md#全局权限初值设置) · [macOS 交付](archive/2026-11-03-macos-sandbox-extraction.md) |

## 延期和历史入口

- [Deferred](DEFERRED.md) 和 [Skills Deferred](SKILLS_DEFERRED.md) 记录延期范围及重开条件。
- [已收口事项](archive/closed/README.md) 记录用户确认和各专题验收边界。 [治理前状态快照](archive/2026-12-02-status-snapshot.md) 保留此前分批交付、安装和测试经过。
- [实践计划](PRACTICE_PLAN.md) 记录学习来源及各专题实施顺序。
