# 独立手动压缩交付（S4–S5）

本记录保存[渐进计划](../practice/session-task-compaction-plan.md)第二交付段的实现与验证快照。前置结构段已通过回归、安装并以`87f86ff`推送，证据见[结构交付](2026-11-10-session-task-structure-delivery.md)。本次不扩大为用户体验或理解复核通过，当前状态归[STATUS](../STATUS.md)。

## 已交付范围

- `CompactTask`与`RegularTask`通过同一运行器执行；`Agent::run_compaction`返回独立`CompactionOutcome`，无普通问题、普通Step或助手最终回答。空对话返回NothingToCompact，不请求摘要或写checkpoint。
- 手动压缩绕过自动触发阈值，复用已有候选、容量、重试、取消、Skills/World State、协作尾部和checkpoint机制。Compact不可Steer；自动压缩仍属于Regular。
- `turn_started.task_kind`在日志、Trace和恢复展示透传；旧缺省为Regular，未知或无效类型拒绝。已写checkpoint在随后取消或中断时保留；自动标题只认可普通对话完成。
- TUI提供`/compact`；空闲Enter启动，忙时Enter拒绝/Tab显式排队。普通输入与本地动作按类型化队列派发，压缩期间输入Queue，成功接续、失败暂停保留、取消恢复编辑器。保留普通取消未落盘Steer的既有优先合并补救。
- 修复轻量复核发现的真实FIFO窗口：NoActiveTurn转后续Start不得越过先排Compact；保留输入身份和绑定编辑器，取消恢复时退役待确认副本，避免再次恢复同一文本。
- `/compact`追加到菜单末项，保留`/`的既有默认选择；新文案覆盖简、繁、英。没有构造假用户/助手消息，不触发普通标题或给旧回答追加耗时。

## 验证证据

核心与恢复：`cargo test --locked --lib --quiet -- --test-threads=1`，486通过。新增4项`thread_store::task_kind_tests`覆盖兼容、未知类型、各终态/中断和checkpoint；恢复夹具最初误给Interrupted添加live scope，已按真实append_recovery格式修正，生产校验未放宽。

默认并行库回归中，既有`unrestricted_session_continues_and_stops_under_same_worker_owner`两次出现`stopping`与`exited`的时序断言波动；该用例单独运行通过，整库串行486通过。未修改命令执行实现或降低断言，保留此验证环境边界。

最终应用及集成：

```powershell
cargo test --locked --bin codebase-agent --test manual_compaction --test turn_elapsed --test lifecycle_trace --test turn_steering --test steer_runtime_edges --test turn_cancellation --test collaboration_input --test subagent_creation --test m3_4_auto_compaction --test m3_3_context_compaction --test skills_compaction --test world_state_lifecycle --test responses_state --test context_token_accounting --test m1_1_minimal_loop --test m1_2_tool_loop --quiet
```

743项应用测试通过，20项既有忽略；94项集成测试通过，无失败。`manual_compaction`5项覆盖空历史、低于自动阈值主动压缩、无假消息/独立终态、恢复接续、不可Steer、候选前取消、checkpoint后取消以及失败后仍可继续普通任务。TUI焦点测试覆盖忙时命令、FIFO、核心拒绝接续、编辑器恢复、迟到回执和恢复展示；原菜单预期列表已随新增入口更新。

核心S3/S4轻量复核、S5闭环复核及FIFO限定反例关闭复核均已完成；仅FIFO问题需要实际修正，之后未发现实质阻塞。格式和差异检查通过。以上均为确定性测试或静态证据，没有调用真实模型；摘要事实质量、真实Provider和终端使用体验不据此宣称验收。

## 与Codex的交付边界

任务划分、独立手动压缩、内嵌自动压缩、统一生命周期及Compact不可插话的方向已落实。未实现ReviewTask、远端原生压缩、TokenBudget特殊路径、压缩Hooks/插件或通用调度平台。核心不提供自动替换活动任务，不照搬强制abort；新版本可读旧日志，不承诺旧二进制理解新Compact日志。重新启动条件仍见[计划保留差异](../practice/session-task-compaction-plan.md#明确保留的差异和延期)。

## 安装与试用

标准脚本`powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dev-install.ps1 -NoPathUpdate`构建安装成功。实际产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与本机安装文件SHA-256一致：`4CFEF8A3A668F8EE6D124EC40EA231C095DC7BC6DC916AA4D5FCF678B0B800A2`。

试用入口是在已有对话中输入`/compact`；运行中可用Tab排队。无摘要可压缩、失败和取消均有独立反馈；真实体验与理解复核由用户确认，不自动推进Subagent界面或MCP实现。
