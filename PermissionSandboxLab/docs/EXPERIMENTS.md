# 验证覆盖与证据

本文件索引当前实现的测试与已有模拟 trace，不安排下一切片；推进状态只看 [STATUS](STATUS.md)。历史阶段计数、TDD 首次失败与验收准备保留在 [历史入口](history/README.md)。

## 本轮验证（2026-09-08）

`cargo test --offline`：45 个集成测试全部通过。`cargo run --offline --example custom_scenario`：六组对照断言通过，不计入集成测试数。已执行 cargo fmt，格式检查与 `cargo clippy --offline --all-targets -- -D warnings` 通过。

| 测试文件 | 数量 | 主要断言 |
| --- | --- | --- |
| [scenarios.rs](../tests/scenarios.rs) | 15 | 操作与事件顺序、Turn 复用/失效、Forbidden、Never/拒绝/缺答复、越权批准、部分副作用、磁盘满、创建失败、路径校验、网络和场景名无关性 |
| [recovery.rs](../tests/recovery.rs) | 11 | 原结果先返回、字节完整性及可读性检查、局部继续关联、拒绝后无执行、不重复前序操作、最多一次恢复、部分失败停止 |
| [session.rs](../tests/session.rs) | 6 | 资源跨轮复用且不扩范围、新 Session 失效、命令与资源独立、混合时效、非法批准、恢复使用 Session 权限 |
| [command_session.rs](../tests/command_session.rs) | 6 | 完整审批键跨轮复用、cwd/操作/申请变化、顺序去重、混合时效、部分资源批准、新 Session 与 Forbidden |
| [persistent.rs](../tests/persistent.rs) | 7 | 新 Session 重载、组合逐项准入、严格匹配、保存失败不生效、无关/空规则拒绝、文件重载不继承资源、格式往返与损坏拒绝 |

测试按结构化结果、事件、身份与文件字节断言；不是重放证据文本。更多解释见 [CUSTOM_SCENARIOS](CUSTOM_SCENARIOS.md)。自定义示例以新路径执行 Copy，分别得到 Success、SandboxDenied、Success、ReviewerMissing、ApprovalDisabled、PolicyDenied；后三项没有 Attempt。

## 已有 CLI trace

以下九份记录来自前序切片实际运行；本轮保留原字节，没有宣称重新生成。它们均为模拟事件和内存文件，规则保存/重载另含显式宿主文件 I/O。

| 证据 | 观察内容 |
| --- | --- |
| [turn-grants](evidence/turn-grants.txt) | T1 批准 /archive 后轮内复用，T2 失效，文件保留 |
| [session-grants](evidence/session-grants.txt) | /data 跨 Turn 可用，/other 不自动获批 |
| [command-session](evidence/command-session.txt) | 同审批键 Session 命中，申请扩大后重新审批且被拒绝 |
| [partial-failure](evidence/partial-failure.txt) | A/B 已完成，C 资源拒绝，旧副作用保留 |
| [recovery](evidence/recovery.txt) | 核验完整字节后新 Call 只继续失败部分，日志不重复 |
| [recovery-bad-artifact](evidence/recovery-bad-artifact.txt) | 独立期望与实际 complete 不一致，无继续调用；不是写入故障 |
| [recovery-disk-full](evidence/recovery-disk-full.txt) | 普通失败保留部分目标 com，不触发权限恢复 |
| [persistent-save](evidence/persistent-save.txt) | 首次审批、保存成功、执行 |
| [persistent-reload](evidence/persistent-reload.txt) | 新进程重载；A 允许，A+B 中 B 默认 Prompt，被拒绝后整条无 Attempt |

持久演示从本工程运行 save 再运行 reload，写入已忽略的 `.lab/operation.rules`。已有规则时 save 会命中而不重复审批，因此不能把重复运行当作首次保存证据。测试使用独立临时文件验证存储。

## 证据边界

已验证范围包括五类结构化操作、Turn/Session 生命周期、持久操作规则与有界调用方恢复。没有任意 shell 命令不存在/非零退出的完整分类、环境修复、工具内部自动重试或真实沙箱观察；Codex 文档引用的测试仅经过先前静态阅读，没有在此运行。

新增场景仍需明确前置条件、预期事件与禁止事件，运行后比较结果、批准范围、有效权限、文件字节与副作用次数；不能把模拟通过解释为 OS 安全隔离已验收。学习者理解复核与恢复推进条件见 STATUS。
