# 2026-10-22 持久化中途失败注入与修正

技术交付快照；当前动作与验收状态归 [STATUS](../STATUS.md)。本轮落实已安排的 write/flush/sync 故障证据，不改变 JSONL 格式、恢复政策或 Session fail-stop 契约。

## 故障证据与修正

测试专用 FaultFile 位于真实 BufWriter 下方，正常操作使用真实临时文件；一次性故障分别在写出指定字节后、File flush、sync_data 返回错误。故障触发后自动解除，因而能暴露销毁或后续追加造成的隐式重试，而不是通过永久失败掩盖问题。32 KiB 消息另覆盖序列化尚未结束时缓冲溢出触发的写入。

修改前新增三个回归测试均按预期失败：

1. 部分写入返回失败后，销毁 BufWriter 会再次尝试写出剩余缓冲，文件被继续改变。
2. 同一 store 在失败后仍能追加下一条记录，可能沿用尚未推进的序号。
3. 序列化过程中发生的底层I/O错误被统一归为 InvalidRecord。

修正位于 JsonlThreadStore 的提交边界。提交期间取出 writer，只有写记录、换行、flush、sync_data 全部成功才重新装回并推进序号。失败用 into_parts 丢弃未写缓冲，关闭写句柄，保留独占锁直到 store 释放；再次追加返回 Io(BrokenPipe)。已写字节不回滚。serde_json 中的 I/O 错误保留 ErrorKind，真正序列化错误仍为 InvalidRecord。

Agent 的既有 fail-stop、先持久化再应用 History/发布回执的控制流保持不变；没有引入新存储服务、后台写入、自动重试或迁移。

## 覆盖范围

新增6个测试函数，其中3个 Agent 测试包含21种提交阶段与故障组合：

- TurnStarted、用户提交、助手提交、TurnCompleted分别遇到三种故障：回执数量、History长度、模型是否调用、执行准入关闭、后续Turn拒绝与磁盘不再改变。
- Call batch失败不得执行工具；Output失败不得继续采样或更新对应History。恢复区分无Call、完整Call缺Output产生CallOutcomeUnknown、完整真实Output保留。
- checkpoint失败不替换当前History、不发布压缩成功、不重试或继续采样；重新打开时只在完整checkpoint实际存在时恢复摘要。
- 每种恢复检查残缺尾部修剪、实际恢复报告与二次打开幂等；消息/终态和checkpoint场景还验证新Session能够继续运行。

flush/sync失败可能发生在完整JSONL已可读之后：当前调用仍失败，但重新打开会按完整有效记录恢复。这不证明断电后的耐久性；本轮是进程内可控I/O故障测试，没有进行真实磁盘损坏或系统掉电实验。

## 验证与限制

- 三项writer回归先失败、修正后全部通过；三项Agent矩阵测试通过。
- 最终默认并行 `cargo test --workspace`：729通过、0失败、10既有忽略。测试进程使用唯一临时LOCALAPPDATA，不修改用户环境或真实配置。
- 首轮完整回归在模型管理测试fixture创建临时目录时报AlreadyExists：原名称只有进程ID和时间戳。给该测试helper增加AtomicU64编号后重新完整回归通过；不改模型管理产品行为，不以重试隐藏失败。
- `cargo fmt --all -- --check`、`cargo clippy --lib -- -D warnings`、`git diff --check`通过。
- 严格workspace/all-targets Clippy仍仅报告此前已记录的 `src/tui/session_picker.rs:119` 的 collapsible_match；该TUI文件未修改，不宣称完整静态门禁通过。

轻量复核确认：writer只在成功后复用、失败后缓冲不自动写出、锁仍由store持有；测试替身只在cfg(test)存在，生产仍使用File；真实可读文件决定恢复而非失败回执。真实Provider、终端体验与用户机制理解不在本轮新增验收范围。
