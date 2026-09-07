# M1–M4 阶段收束

| 字段 | 值 |
| --- | --- |
| Role | 本轮学习实践结论、验证范围和文档治理结果的封存记录 |
| State | closed / traceback-only |
| Truth sources | 学习者 2026-09-07 的真实测试反馈与机制理解确认；既有实现、测试和计划 |
| Downstream target | 后续需要追溯首轮实践的设计取舍、学习收获或测试覆盖时使用 |
| Exit condition | 学习者明确 M1–M4 机制理解良好、整体无需带回，已自行安排后续 Codex 学习并要求归档 |
| Post-exit disposition | 结论提炼到各事实来源；过程记录封存，不保留活动复盘或旧验收门禁 |

参与者为学习者与 Codex。当前行动只看 [STATUS](../STATUS.md)。本次收束是学习阶段决定，不声称原计划全部标准测试已完成。

## 预期与实际

| 原目标 | 实际结果与证据范围 |
| --- | --- |
| M1：可观察、可测试的工具循环与仓库边界 | 已实现并经确定性验证、学习者复核；详细来源见 [M1–M3 Recap](M1-M3_RECAP.md) |
| M2：真实 Provider、工具批次与上下文组装 | DeepSeek 实际运行；Rust/C++ fixture 验证；供应商协议与内部事实分离 |
| M3：持久事实、新 Session 恢复与容量边界 | 正常和崩溃恢复、未知调用结果、显式 checkpoint 已验证；自动压缩不在实现范围 |
| M4：真实仓库迁移与瓶颈观察 | 托管交互完成走查；CGraph 改进后反馈良好，CellGraph 暴露容量边界；没有完整 M4.1–M4.3 标准测试全量验收记录 |
| 学习者掌握机制并继续独立学习 | 学习者明确“当前 M1~M4 的机制理解还不错，整体不用带回”；下一阶段学习自行安排 |

## 真实反馈与修正

1. CGraph 旧样本完成 14 次目录列举与 2 次 README 读取后，被 16 次工具门禁打断。用户决定移除模型请求 / 工具调用次数门禁；这修正了按固定动作数预设任务长度的设计。
2. 新增受控 find_files 和发现分页，保持工具查询语义位于工具层；通过替换全部工具的测试验证 Harness 不依赖具体工具名。学习者反馈 CGraph 效果良好、没有异常，但未形成可量化的前后效率比较。
3. CellGraph 问题为“不要看文档，从代码上梳理一下 GraphItem 的整个创建链路”。截图显示第 34 个 Step、78 次调用，最后两次 search_text 成功且 Output 已记录；请求 262154 字节超过 262144 字节后以 ContextLimit 终止，没有最终回答。
4. CellGraph 证明旧次数门禁已移除、临时容量检查在批次输出后生效。模块规模和问题范围可能增加探索成本；没有完整 Trace 归因，不能认定 78 次调用都必要，也不能认定模型陷入重复。
5. 学习者认为整体效果可接受，并决定按已安排的权限、沙盒、取消传播和 Subagent 学习继续推进，不要求整体重学，也未要求立即扩容或压缩。

实现和确定性验证细节见 [验证快照](2026-09-07-harness-file-discovery.md)。其中 Windows 文件符号链接测试的权限缺口仍是历史验证限制，不改写为通过。

## 提炼与去向

| 结论 | 唯一事实来源 |
| --- | --- |
| 正常完成、失败与临时容量准入分别定义，不使用固定次数预设任务长度 | BEHAVIOR_CONTRACT |
| 工具层提供查询和输出边界；Harness 通过通用接口调度并维护事实因果 | ARCHITECTURE |
| 持久事实、模型上下文、运行现场与 UI 投影分离 | ARCHITECTURE / BEHAVIOR_CONTRACT |
| 学习目标和控制语义由学习者决定，确定性测试与真实体验各自提供不同证据 | WORKFLOW |
| 外部学习由学习者安排；回来后只开启明确选择的实践切片 | PRACTICE_PLAN；当前启停仍由 STATUS 拥有 |

后续责任：学习者选择返回实践的主题；Agent 届时定义切片、维护契约并完成验证。复查条件为学习者提出新实践指令。旧评测缺口只在新切片确有依赖或学习者主动选择时重开。

## 文档治理闭合记录

| 主题 | 动作类别 | 状态与落点 |
| --- | --- | --- |
| STATUS 仍推动旧复盘、补测 | auto-fix（依据本次明确决定） | fixed-now：改为等待新实践指令，移除旧活动门禁，保留历史覆盖说明 |
| 历史计划与验收回顾占据当前入口 | auto-fix | fixed-now：M0–M4 计划与 M1–M3 Recap 归入 archive，修复引用 |
| 阶段中间证据与结论混杂 | auto-fix | fixed-now：历史验证快照保留；后续真实反馈在本阶段总结封存，不覆写早期快照 |
| 文档分类和权威职责 | auto-fix | fixed-now：docs/README 分类为稳定规则、当前过程、能力证据、测试规格、历史材料 |
| 稳定架构仍使用不存在的 interface 目录和 StepContext 名称 | auto-fix | fixed-now：改为实际文件与 ModelRequest 快照，依赖图明确 ToolExecutor 边界 |
| 旧次数、旧工具数量的历史表述 | safe-isolation | safe-isolated：仅在 traceback-only 材料保留，未重写过去 |
| 未执行标准测试与未实现能力 | safe-isolation | safe-isolated：明确记录覆盖限制，没有虚构验收 |
| token 校准、自动压缩、并行与高级交互 | auto-fix | deferred-with-condition：STATUS 保存重新评估条件，不作为默认课程 |

治理范围覆盖根 README/AGENTS、docs 全部 Markdown、capabilities 与 archive 子树、tests/fixtures/repositories 文档入口。源码和 examples 是能力证据及可执行教学材料，未因文档归档而移动；外部仓库、运行时 Thread、构建目录和本机 skill 不在治理范围。未遗留需要另选权威来源或决定删除的冲突项。
