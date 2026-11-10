# 会话任务结构调整交付（S1–S3）

本记录拥有本次结构段的实现与验证快照。实施范围见[渐进计划](../practice/session-task-compaction-plan.md)，当前门禁看[STATUS](../STATUS.md)，当前责任归[架构](../architecture/ARCHITECTURE.md)。本次不包含独立CompactTask或/compact，也不表示后续功能与用户体验已经验收。

## 实现范围

- `agent/tasks.rs`引入SessionTask、RegularTask及统一run_task；普通问题、有身份的提交、无初始正文的协作唤醒均由同一生命周期驱动。
- 模型、Skills、工具批次和压缩阶段返回错误，不再各自提交任务终态；运行器统一提交成功、失败或取消，持久失败保持fail-stop。
- 保留初始输入持久确认、极晚Steer、单问题回答延迟安装及Future drop清理；TaskKind与输入策略独立，带inbox的既有Steer语义不变。
- `agent/context_compaction.rs`复用原压缩实现，返回已持久化的CompactionReceipt；`turn_context.rs`保留自动触发和容量检查。自动压缩仍在原普通Turn内执行。
- 保留公开run_turn系列API，内部委托统一任务运行器；不更改日志格式、权限或恢复语义。

## 验证

结构修改前：`cargo test --locked --lib`，482通过。

整合后执行：

```powershell
cargo test --locked --lib --test turn_elapsed --test lifecycle_trace --test turn_steering --test steer_runtime_edges --test turn_cancellation --test collaboration_input --test subagent_creation --test m3_4_auto_compaction --test m3_3_context_compaction --test skills_compaction --test world_state_lifecycle --test responses_state --test context_token_accounting --quiet
```

482项库测试及83项集成测试通过，无失败。覆盖任务终态、取消、持久故障、协作创建与输入、自动压缩、原生Responses、Skills、World State及容量计量。

`turn_steering`补充运行中Regular分类、Future drop后分类清理、late Steer唯一终态断言；保留现有实际行为测试，不建立镜像实现测试。

S1/S2轻量复核与S3结构收口复核均未发现实质阻塞。复核确认输入回执时点、协作无正文、inbox派生Steer、单问题最终投影、唯一终态及checkpoint持久先于History安装；这是静态证据，不替代上述测试。

应用回归：`cargo test --locked --bin codebase-agent --quiet`，734通过，20项既有测试忽略，无失败。

标准脚本 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dev-install.ps1 -NoPathUpdate` 构建并安装成功。实际产物为 `target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`，与本机安装文件SHA-256相同：`5FB590CBDDBDE00AC892779C4D7718E274CCB0DB944674BEA213379A0282B476`。普通 `target/debug` 是独立Cargo测试/构建目录，不能用它替代安装脚本产物核验。

格式与差异检查通过。额外尝试根级`--help`返回既有“未知选项”结果，不记为CLI功能验收；本轮验证依据为上述确定性测试与标准安装。没有调用真实模型；真实体验与后续Compact能力另行验证。
