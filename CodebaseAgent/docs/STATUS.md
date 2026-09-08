# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前阶段、唯一推荐动作和重新进入实践条件的唯一入口 |
| State | `paused / awaiting-user-practice-topic` |
| Truth sources | 学习者的阶段收束决定；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE，实践方法见 WORKFLOW / PRACTICE_PLAN |
| Downstream target | 学习者完成自行安排的 Codex 学习后，再选择具体实践切片 |
| Current exit condition | 学习者明确提出下一项实践目标、场景和范围 |
| Post-exit disposition | 在此记录新切片及门禁；历史阶段不重新展开，除非新需求确实依赖它 |

## Current action

M1–M4 本轮学习实践已按学习者决定收束：机制理解已确认，不需要将整套内容重新带回 Codex 学习。学习者接下来已自行安排权限、沙盒、取消传播和 Subagent 学习；本工程等待新的实践指令，不主动追加课程、补测或实现。

阶段结论与真实测试覆盖见 [阶段总结](archive/2026-09-07-stage-closure.md)。学习收束不等于原计划中所有标准测试都已完成；差异已保存在归档中，不再作为当前工作的开放门禁。

## Re-entry boundary

- 当前无活动代码切片、未完成复盘或待学习者确认的 M1–M4 门禁。
- 后续主题由学习者选择，按 [实践计划](PRACTICE_PLAN.md) 与 [工作区协作流程](../../WORKFLOW.md) 定义一条可验证切片。
- 学习权限或沙盒不自动授权本工程执行 Shell、写目标仓库或扩大安全声明；如需改变边界，先修改对应契约并固定测试场景。

## Deferred items

以下只是已知边界，不是排期或待办清单；仅在学习者主动选择，或新切片明确依赖时重新评估。

| 项目 | 保留边界 | 重新评估条件 |
| --- | --- | --- |
| 上下文计量与自动压缩 | 当前为 256 KiB 规范请求字节准入；CellGraph 已触发该边界，尚无 Provider token 校准与自动压缩 | 主动开展上下文专题或下一实践切片需要长上下文 |
| Provider 扩展、活性与重试 | 当前仅 DeepSeek；期限明确但未按代表性延迟样本校准，无自动重试 | 主动接入新 Provider 或开展取消、活性、重试专题 |
| 真正并行工具 | 当前只接受并行上限 1 | 明确选择并行实践，先固定取消与结果配对语义 |
| TUI 历史浏览与高级交互 | 当前只恢复模型 History，不展示旧对话正文 | 新实践被交互缺口实际阻塞，或主动选择该主题 |
| 扩大真实仓库评测 | 当前证据不声称完整覆盖旧 M4.1–M4.3 标准场景 | 新能力需要对应规模的回归，或学习者主动恢复评测 |
