# Clew 文档导航

从仓库根目录进入：[README](../README.md) 介绍安装和使用，[capabilities/](../capabilities/README.md) 列出已实现的能力，`docs/` 维护项目方向、规则、架构、操作和研究资料。编码 Agent 按 [AGENTS.md](../AGENTS.md) 选择阅读入口。

## 目录职责

| 位置 | 唯一职责 | 更新时机 |
| --- | --- | --- |
| [MISSION.md](MISSION.md) | 项目定位、核心坚持与明确非目标 | 定位或范围真正变化时 |
| [STATUS.md](STATUS.md) | 当前主线状态、活跃专项与待实机确认事项 | 阶段或验收状态变化后 |
| [planned/](planned/README.md) | 已决定做、尚未启动的工作，一句话即可登记 | 确认排入、启动、暂缓或取消时 |
| [DEFERRED.md](DEFERRED.md) | 延期主题、延期理由与重启条件 | 延期范围或重启条件变化时 |
| [design/tui/](design/tui/README.md) | 待用户修改的 TUI HTML 设计资产；重启条件归 [Deferred](DEFERRED.md#tui-设计重做) | 用户修改设计稿或确认重新实施时 |
| `contracts/` | 多项能力共同遵守的行为约束；从 [BEHAVIOR_CONTRACT.md](contracts/BEHAVIOR_CONTRACT.md) 进入各主题 | 确认的行为规则变化时 |
| `architecture/` | 系统总览、模块责任与依赖方向；入口见 [ARCHITECTURE.md](architecture/ARCHITECTURE.md) | 责任边界或核心结构变化时 |
| 仓库根目录 [capabilities/](../capabilities/README.md) | 已实现能力、专属行为规则、入口与回归影响面 | 能力、专属规则或验证入口变化时 |
| `guides/` | 项目开发策略、本地数据维护、日志排障、操作与实机检查步骤 | 策略、使用或排障方式变化时 |
| `research/` | 尚有未决结论的调研与评估；参考输入不是实施授权，入口见 [调研索引](research/README.md) | 新证据、明确决策或已被实现吸收时更新去向 |
| `assets/` | 中英文主页共用的 Desktop 与 TUI 截图 | 产品展示画面变更时 |
| `archive/` | 保留用于回溯实现决策与收口边界的历史记录；入口见 [archive/README.md](archive/README.md) | 仅作历史回溯，不代表当前待办 |

## 按问题进入

- **现在能做什么，改动要守住什么？** 从[能力索引](../capabilities/README.md)找到功能、专属规则和回归入口。跨功能约束查[共享契约](contracts/BEHAVIOR_CONTRACT.md)，模块归属查[架构](architecture/ARCHITECTURE.md)。
- **这件事排上了吗？** 已决定做但未启动的见[已计划事项](planned/README.md)，正在做或等待验收的见[当前状态](STATUS.md)。暂缓和重启条件查[延期事项](DEFERRED.md)，未决方案查[调研](research/README.md)。
- **以前为何这样做？** 从[归档](archive/README.md)查原方案与固定证据。已清退的材料可沿 Git 固定版本回溯。

## 核心入口速查

- **开发策略**：[界面原型先行](guides/ui-prototyping-strategy.md)（复制基线做需求实验，用完退出，正式落地后按实际结果同步）；聊天与右侧批注的[基线、实验命令与编辑入口](../desktop/preview/README.md)。

- **行为规则**：[按能力查找](../capabilities/README.md) · [跨能力约束](contracts/BEHAVIOR_CONTRACT.md)
- **架构设计**：[总览](architecture/ARCHITECTURE.md) · [桌面与应用宿主](architecture/desktop.md) · [模型接入](architecture/model-access.md) · [模型协议](architecture/model-protocols.md) · [交互展示](architecture/interaction.md) · [共享消息生命周期](architecture/shared-message-lifecycle.md)
- **操作与维护指南**：[本地数据与维护](guides/local-data.md) · [日志使用](guides/LOGGING.md) · [权限审批指南](guides/permission-approval.md) · [项目工作记忆](guides/project-memory.md) · [生命周期 Hooks](guides/lifecycle-hooks.md) · [交付前验证](guides/delivery-verification.md) · [受管 Worktree](guides/worktrees.md) · [文案与国际化规范](guides/LOCALIZATION_STANDARD.md) · [凭据存储与降级](guides/credential-storage.md) · [模型接入检查](guides/model-service-testing.md) · [编码检查](guides/coding-edits-testing.md) · [会话检查](guides/conversation-testing.md) · [Subagent 检查](guides/subagent-testing.md) · [TUI 性能基准](guides/tui-performance.md) · [上下文用量与缓存趋势](guides/context-usage.md)

- **专项验证**：[轻量编码 Eval](guides/coding-eval.md) · [浏览器边界审计与复跑](archive/deliveries/2026-12-31-browser-boundary-audit.md) · [多 Agent 编码与集成](guides/multi-agent-coding-testing.md) · [受限命令试用](guides/permission-command-checklist.md) · [Windows MXC 接入](guides/mxc/codebase-agent-integration.md) · [只读卷快照](guides/mxc/readonly-volume-snapshot.md)

## 随模块维护的材料

- `src/prompts/coding.md` 与 `src/prompts/compact.md` 是编译时嵌入的默认编码与压缩提示词，属于实现输入而非项目规则文档。
- 测试夹具说明位于 [tests/fixtures/repositories/README.md](../tests/fixtures/repositories/README.md)。
- [Desktop 开发入口](../desktop/README.md)与独立 crate 的 README 说明本地操作。模块 AGENTS.md、许可声明和随包来源清单留在适用位置。
- [内置帮助](../assets/system-skills/clew-docs/SKILL.md)和插件 Skill 随产品分发。
