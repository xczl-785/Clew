# MXC 模块文档

这里保留 Windows MXC 独立剥离时期的历史证据。日常构建、安装与模块边界从[模块 README](../../../crates/restricted-execution-mxc/README.md)开始；当前动作统一看 [Clew STATUS](../../STATUS.md)，这里不维护第二份进度。

## 维护与使用

| 任务 | 事实来源与用途 |
| --- | --- |
| 调整应用适配、输出或资源所有权 | [接入说明](../../guides/mxc/codebase-agent-integration.md)说明现行模块与应用边界；产品行为由 [Clew 权限执行契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)拥有 |
| 使用只读卷快照 | [接口、边界与 P0 验证](../../guides/mxc/readonly-volume-snapshot.md)保留请求语义及有限环境实测；其中独立工程时期的验证命令不是当前构建入口 |
| 追踪派生源码与升级差异 | [SOURCES](../../../crates/restricted-execution-mxc/docs/SOURCES.md)拥有实际迁入来源、固定版本及本地修改；[第三方声明](../../../crates/restricted-execution-mxc/THIRD_PARTY_NOTICES.md)与 [许可迁移记录](../../../crates/restricted-execution-mxc/licenses/WORKSPACE-MIGRATION.md)说明许可和依赖库存的范围 |
| 追溯剥离进度 | [原状态快照](extraction-status-history.md)只反映独立工程时期。 |

## 原独立剥离工作包

以下材料保留当时的问题、决定、路径与验证事实，不用于恢复旧待办或将早期未知重新设为当前门禁。实际交付可沿任务、结论、实施与验证顺序追溯，无需按文件名猜测哪个“当前”有效。

| 材料 | 责任与关系 |
| --- | --- |
| [0009 课程交接](0009-permission-sandbox-integration.md) | 从权限模拟实验转入真实后端接入的原始目标与场景输入；外部 Codex 课程路径仅为参考仓库定位 |
| [后端边界](restricted-execution-boundary.md)、[MXC 适配评估](mxc-compatibility-assessment.md) | 保留选型理由、公开 SDK 缺口和后续转向固定 Codex 剥离路线的背景 |
| [独立剥离任务书](codex-mxc-extraction-task.md) | 原选定范围及验收义务；源码目录归属已由内置 crate 迁移取代 |
| [零阶段结论](phase-zero-assessment.md) | 汇总[来源依赖调查](source-dependencies.md)、[环境与验证计划](environment-validation.md)、[消费者生命周期调查](application-lifecycle.md)；这些是实施前证据，不是最终来源库存或当前能力声明 |
| [helper 所有权设计](helper-ownership-design.md) | 保留启动纳管、控制通道与父死清理推理；后续复用修正见忠实度复核，当前来源以 SOURCES 为准 |
| [原实施计划](IMPLEMENTATION_PLAN.md)、[剥离忠实度复核](extraction-fidelity-review.md) | 分别保留 P1–P6 功能交付和 R0–R4 实现方式修正；已结束切片不自动重开 |
| [硬链接调查](hardlink-investigation.md) | 保留失败观察及撤回普遍对象拒绝门槛的理由，不将未列出别名发现包装成接口保证 |
| [2026-10-28 验证](validation-2026-10-28.md)、[2026-10-29 验证](validation-2026-10-29.md) | 按轮次保留真实命令、结果、修正与未覆盖项；后轮只覆盖明确补齐的缺口 |
| [原交付清单](DELIVERY.md) | 独立交付产物与当时完成边界；本机旧 staging 路径不构成迁移后的产物验证 |

模块合入 workspace 的变更见 Git 提交 `8878490`；后续增量输出的模块适配见 `f48950e`。目录迁移和接口增量都不追认未执行的原生场景。
