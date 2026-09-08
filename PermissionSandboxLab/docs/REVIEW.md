# 文档整理与测试原理复盘

日期：2026-09-08。范围：PermissionSandboxLab 的入口、全部 docs 子树及自定义示例；未展开兄弟工程，未修改 Codex 仓库。角色：本次治理的结果与证据，状态 closed；事实来自已确认语义、当前源码与本轮验证，已回写 DESIGN、EXPERIMENTS 和 STATUS。保留供追溯，不作为后续任务清单或新的行为契约。

## 预期与结果

原目标是可组合的权限与执行模拟场。当前已具备通用准入、授权时效、逐操作执行、局部恢复和规则存储机制，CLI 的九个名字只选择输入。问题主要出在说明方式：固定案例容易被理解为唯一支持的流程，阶段记录又把已实现能力描述为下一步。

测试先构造文件、Profile、ExecPolicy、审批答复和故障，再运行 ScenarioRunner，最后断言结果、事件与文件内容。预设审批答复替代外部审批人，故障注入制造可重复条件；最终成功或拒绝由运行器计算。自定义路径和六种配置的 Copy 示例验证了这一点。

可以自行组合五类结构化操作及权限配置，不需要改运行核心；任意 shell 字符串、真实程序执行、JSON/TOML 场景加载尚不支持。更完整的边界与运行方法见 [CUSTOM_SCENARIOS](CUSTOM_SCENARIOS.md)。示例成功也不代表穷举输入或验证了真实 OS 隔离。

## 治理闭环

| 主题 | 处理类别 | 结果状态与落点 |
| --- | --- | --- |
| 状态仍要求继续功能且误写未提交 | auto-fix | fixed-now：STATUS 依据 a4f98b6 与用户暂停指令纠正，保留未完成的学习者复核 |
| 当前机制与阶段提案交错 | auto-fix | fixed-now：DESIGN 说明当前实现，授权对照移除已结束提案，未实现差异仍明确保留 |
| 测试阶段计数被当作当前覆盖 | auto-fix | fixed-now：EXPERIMENTS 统一 45 项与证据索引，六组示例单独计数 |
| 测试是否仅支持固定命令不清楚 | auto-fix | fixed-now：CUSTOM_SCENARIOS 解释输入、运行、断言；examples 提供可执行对照 |
| 历史待办误导当前阅读 | safe-isolation | safe-isolated：history 保留 a4f98b6 原始字节，旧链接与阶段措辞只供追溯，当前入口已落地 |
| README 缺失复盘目标与入口职责混淆 | auto-fix | fixed-now：本文件补齐目标；README 导航、AGENTS 规则、STATUS 状态分工明确 |
| Codex 源码对照范围被泛化 | auto-fix | fixed-now：保留原核对日期和 HEAD，明确仅静态阅读；本轮未重新核对外部源码或运行其测试 |
| 外部账本、内部重试与真实观察 | safe-isolation | deferred-with-condition：外部账本仅来源说明；用户恢复推进并确定对应切片后再核对或实现，不以本轮文档整理关闭这些事项 |

扫描覆盖 README、AGENTS、docs 下全部活动 Markdown、history 及九份 evidence；src/tests/examples 作为机制与验证依据。trace 保持原样，历史快照逐字节核对 a4f98b6。没有删除仍需使用的设计依据或测试证据，没有新的待裁决权威冲突。

## 验证与后续使用

本轮 `cargo test --offline` 的 45 个集成测试、`cargo run --offline --example custom_scenario` 的六组断言、`cargo fmt --check`、Clippy 全目标检查通过。静态检查覆盖 Markdown 相对链接、历史快照与 Git 差异空白。

以后机制事实直接更新 DESIGN，验证覆盖更新 EXPERIMENTS，阶段和下一动作更新 STATUS；避免在同一活动文档不断追加“后文推翻前文”。功能暂停及恢复条件以 [STATUS](STATUS.md) 为准。
