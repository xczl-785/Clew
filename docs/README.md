# Clew 文档导航

从仓库根目录进入：[README](../README.md) 介绍安装和使用，[capabilities/](../capabilities/README.md) 列出已实现的能力，`docs/` 维护项目方向、规则、架构、操作和研究资料。编码 Agent 按 [AGENTS.md](../AGENTS.md) 选择阅读入口。

## 目录职责

| 位置 | 唯一职责 | 更新时机 |
| --- | --- | --- |
| [MISSION.md](MISSION.md) | 项目定位、核心坚持与明确非目标 | 定位或范围真正变化时 |
| [STATUS.md](STATUS.md) | 当前主线状态、活跃专项与待实机确认事项 | 阶段或验收状态变化后 |
| [DEFERRED.md](DEFERRED.md) | 延期主题、延期理由与重启条件 | 延期范围或重启条件变化时 |
| [design/tui/](design/tui/README.md) | 待用户修改的 TUI HTML 设计资产；重启条件归 [Deferred](DEFERRED.md#tui-设计重做) | 用户修改设计稿或确认重新实施时 |
| `contracts/` | 必须遵守的可测试行为契约；从 [BEHAVIOR_CONTRACT.md](contracts/BEHAVIOR_CONTRACT.md) 进入各主题 | 确认的行为规则变化时 |
| `architecture/` | 系统总览、模块责任与依赖方向；入口见 [ARCHITECTURE.md](architecture/ARCHITECTURE.md) | 责任边界或核心结构变化时 |
| 仓库根目录 [capabilities/](../capabilities/README.md) | 当前已实现能力、入口与回归影响面 | 已验证能力增删或变化时 |
| `guides/` | 项目开发策略、本地数据维护、日志排障、操作与实机检查步骤 | 策略、使用或排障方式变化时 |
| `research/` | 尚有未决结论的调研与评估；参考输入不是实施授权，入口见 [调研索引](research/README.md) | 新证据、明确决策或已被实现吸收时更新去向 |
| `assets/` | 中英文主页共用的 Desktop 与 TUI 截图 | 产品展示画面变更时 |
| `archive/` | 保留用于回溯实现决策与收口边界的历史记录；入口见 [archive/README.md](archive/README.md) | 仅作历史回溯，不代表当前待办 |

## 按问题进入

- “这些问题做完了吗？”先看 [STATUS](STATUS.md)，区分已合主、待用户/平台验收和 [DEFERRED](DEFERRED.md) 的未启动项。
- “现在应该怎样表现？”从契约与能力进入，不从历史计划反推今天的行为。
- “以前为什么这样做？”从 [archive](archive/README.md) 查原方案与固定证据；已删除材料可沿 Git 固定版本回溯，不重建一套现行状态。
- 新实现只更新相应能力/契约/架构及必要状态；没有真实范围变化时不再另开同主题永久计划副本。

## 核心入口速查

- **开发策略**：[界面原型先行](guides/ui-prototyping-strategy.md)（复制基线做需求实验，用完退出，正式落地后按实际结果同步）；聊天与右侧批注的[基线、实验命令与编辑入口](../desktop/preview/README.md)。

- **行为契约**：[总入口](contracts/BEHAVIOR_CONTRACT.md) · [Turn 控制](contracts/TURN_CONTROL_CONTRACT.md) · [持久恢复](contracts/PERSISTENCE_CONTRACT.md) · [权限执行](contracts/PERMISSION_EXECUTION_CONTRACT.md) · [编辑](contracts/EDITING_CONTRACT.md) · [仓库读取](contracts/REPOSITORY_CONTRACT.md) · [Subagent 协作](contracts/SUBAGENT_CONTRACT.md) · [模型服务](contracts/MODEL_SERVICE_CONTRACT.md) · [模型协议](contracts/MODEL_PROTOCOL_CONTRACT.md) · [桌面契约](contracts/DESKTOP_CONTRACT.md) · [界面契约](contracts/INTERFACE_CONTRACT.md) · [文件引用](contracts/FILE_REFERENCES_CONTRACT.md) · [Skills](contracts/SKILLS_CONTRACT.md) · [项目规则](contracts/PROJECT_INSTRUCTIONS_CONTRACT.md) · [网页检索](contracts/WEB_RETRIEVAL_CONTRACT.md) · [MCP](contracts/MCP_CONTRACT.md) · [观测](contracts/OBSERVABILITY_CONTRACT.md) · [日志](contracts/LOGGING_CONTRACT.md)
- **架构设计**：[总览](architecture/ARCHITECTURE.md) · [桌面与应用宿主](architecture/desktop.md) · [模型接入](architecture/model-access.md) · [模型协议](architecture/model-protocols.md) · [交互展示](architecture/interaction.md) · [共享消息生命周期](architecture/shared-message-lifecycle.md)
- **操作与维护指南**：[本地数据与维护](guides/local-data.md) · [日志使用](guides/LOGGING.md) · [权限审批指南](guides/permission-approval.md) · [文案与国际化规范](guides/LOCALIZATION_STANDARD.md) · [模型接入检查](guides/model-service-testing.md) · [编码检查](guides/coding-edits-testing.md) · [会话检查](guides/conversation-testing.md) · [Subagent 检查](guides/subagent-testing.md) · [TUI 性能基准](guides/tui-performance.md)

- **专项验证**：[多 Agent 编码与集成](guides/multi-agent-coding-testing.md) · [受限命令试用](guides/permission-command-checklist.md) · [Windows MXC 接入](guides/mxc/codebase-agent-integration.md) · [只读卷快照](guides/mxc/readonly-volume-snapshot.md)

## 随模块维护的材料

- `src/prompts/coding.md` 与 `src/prompts/compact.md` 是编译时嵌入的默认编码与压缩提示词，属于实现输入而非项目规则文档。
- 测试夹具说明位于 [tests/fixtures/repositories/README.md](../tests/fixtures/repositories/README.md)。
- [Desktop 开发入口](../desktop/README.md)与独立 crate 的 README 说明本地操作。模块 AGENTS.md、许可声明和随包来源清单留在适用位置。
- [内置帮助](../assets/system-skills/clew-docs/SKILL.md)和插件 Skill 随产品分发。
