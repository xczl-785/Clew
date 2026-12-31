# Archive

本目录仅保留用于**回溯实现决策、取舍与收口边界**的历史记录。这里的内容**不代表当前状态、不构成待办队列，也不能覆盖现行契约与架构文档**。

- 现行目标与范围：[MISSION.md](../MISSION.md)
- 当前状态：[STATUS.md](../STATUS.md)
- 现行行为：[各项能力](../../capabilities/README.md)与[共享契约](../contracts/BEHAVIOR_CONTRACT.md)
- 延期事项：[DEFERRED.md](../DEFERRED.md)

## 保留目录结构

| 位置 | 用途 |
| --- | --- |
| [Desktop 浏览器边界审计](deliveries/2026-12-31-browser-boundary-audit.md) | 2026-12-31 分层证据、origin修复及Fake-IP网络取舍 |
| [Desktop UI 交付](deliveries/2026-12-29-desktop-ui-foundation-wave6.md) | 从 Wave 6 查看迁移范围、交付证据和当时的验证边界 |
| [Windows MXC](mxc/README.md) | 独立剥离时的设计、验证和接入证据 |
| [早期交互改版](interaction-redesign/README.md) | P1–P10 原型、截图和评阅证据 |
| `plans/` | 已合主落地的专题实施计划（Desktop GUI、右侧工作区、MCP、图片附件、模型目录与 Vertex、后台命令与输出回看、子方席位分离等） |
| `research/` | 已被实现消化的历史调研与协议评估（World State、项目规则发现、模型协议与厂商对比等） |
| `closed/` | 各已关闭专题的收口摘要，入口见 [closed/README.md](closed/README.md) |
| `model-access/` · `context-handoff/` · `permissions/` · `skills/` · `web-retrieval/` | 各核心领域落地时的历史设计与对照包 |
| 根目录 `2026-11-*` / `2026-12-*` 及专题计划 | 2026-11 起的关键交付记录与 `app-server` / UI 分离、存储、日志、国际化等历史基线 |

> 2026-09 至 2026-10 的早期学习期过程记录、早期 TUI 间距/视觉稿（`docs/assets/`）与历史截图（`docs/capabilities/evidence/`）已在 `docs/cba-governance` 分支治理中清理；如需查证早期演进，可通过 Git 历史追溯。

## 按主题回查

- **命令与文件**：[命令续接](2026-11-03-command-continuation-delivery.md)、[输出回看](plans/command-output-inspection-plan.md)、[跨项目目标](plans/explicit-tool-target-plan.md)、[补丁回执](plans/compact-patch-receipt-plan.md)、[删除与移动](2026-11-03-delete-move-delivery.md)。
- **模型与图片**：[服务管理](model-access/model-service-management.md)、[接入](model-access/model-service-integration.md)、[目录补充](model-access/model-catalog-enrichment.md)、[Vertex 修正](plans/model-catalog-and-vertex-fix-plan.md)、[图片输入](plans/user-image-attachments-plan.md)、[能力判定](plans/image-capability-resolution.md)。
- **交互与协作**：[桌面视觉](plans/cba-desktop-visual-polish.md)、[双端对照](research/2026-12-02-desktop-tui-parity.md)、[子 Agent 生命周期](plans/subagent-lifecycle-plan.md)、[早期收口](closed/2026-10-22-subagents.md)。
- **运行与排障**：[主目录启动诊断](2026-11-03-home-startup-diagnostic.md)、[手动压缩](2026-11-10-manual-compaction-delivery.md)、[运行栈修复](2026-11-02-runtime-stack-fix.md)、[日志设计](logging-implementation-plan.md)、[网页检索](web-retrieval/README.md)、[会话 ID 恢复](2026-11-10-resume-id-delivery.md)、[stdio 队列](2026-11-30-cba-stdio-transport-delivery.md)。

## 如何读取历史证据

- [早期交互改版 P1–P10](interaction-redesign/README.md)：为保留早期原型、实施证据和当时的验收状态而迁入。独立旧批注 H5 已退役；如果旧实施记录引用其旧路径，请从[固定提交的原稿](https://github.com/xczl-785/Clew/blob/191fdfa4428c0b732017e57f6cc6784b75ff6fd2/desktop/prototypes/browser-annotations/README.md)追溯。

- [浏览器批注实施与验证记录](plans/browser-annotations.md)：保存原位连续批注、聊天附件及发送展示的实施前差异、切片和测试证据；当前体验入口见 [H5 预览](../../desktop/preview/README.md)，待验范围归 STATUS。

- 目录迁移后的引用指向现在的归档位置；历史阶段与当时决定仍保留，不改写成今日已实现能力。
- 先前清理掉的早期文档、图片与桌面验收记录不重新复制回来。仍需追溯的引用改为 GitHub **固定提交**文件：基线 `829e3b7c72c8f9967ad2eebdcca559e3baee68ec`（文档治理前），本地 Git 已核对对象存在。这些链接记录当时证据，不是当前复跑说明；访问需有私有仓库权限。
- 历史材料中的 `codex/` 指外部 Codex 检出目录。该目录、`.scratch` 和机器临时路径不随本仓库交付，不能当作冷启动可用依赖。只有已注明的外部仓库版本/公开来源能独立复核；缺失现场不补造为已验证。
- 当前操作从 [文档入口](../README.md)、当前行为从契约/能力进入。历史计划里的旧待办、旧界面和测试总数不自动授权新工作，也不能覆盖 [STATUS](../STATUS.md) 的待验范围。

## 桌面重构参考原件

[2026-12-07 桌面核心重构前分析](research/2026-12-07-desktop-core-refactor-analysis.md)按原提交 `18296f4860a10fa4607a5539b4372101351da30c` 逐字节保存，调查基线为 `51336f4`。它是当时的参考资料，不表示建议的所有拆分均被采用；当前责任归属见[桌面架构](../architecture/desktop.md)。保全原件后可清理只承载该文档的研究分支，不据旧建议另开功能。
