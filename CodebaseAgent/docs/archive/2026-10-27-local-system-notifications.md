# 公共本地系统通知

用户从 Skills 刷新回执进入输入框的问题提出公共系统消息需求，确认按 Codex 历史区方式展示，并要求核对渲染、更新、恢复和 Agent 输出的完整生命周期。此次改动属于应用 TUI 的本地反馈，不属于 Skills 运行时，也不改变持久 History。

固定参考：本地 Codex `235e145d4`。Skills 启停统计经 `add_info_message → PlainHistoryCell → InsertHistoryCell → transcript_cells` 显示；本地提示并不因此进入 rollout。线程重建清理显示列表，再重放线程快照；普通提示追加接口不提供操作 ID 或原地更新。Agent 流式内容有独立的完成与合并路径，不能把本地提示假定成 Agent 发言。

决定：保留公共语义入口与历史渲染的边界，复用已有 Conversation 显示投影；普通回执排队到输出安全边界，紧急本地错误立即显示。每个视图独立持有临时通知，不引入全局事件总线、不改持久化格式或 Provider 投影。输入校验、提交拒绝、未知命令和弹窗局部错误继续由原所有者负责，运行终态和恢复事实保持原投影。相较独立 Toast 或底部固定状态行，复用历史区能直接支持回看、布局重排和复制，也符合用户确认的位置。

长操作原地更新记录于 STATUS 主 Deferred，并与 Skills S14 关联。没有引入操作标识、进度卡、监听器或新的刷新行为。仍需在具体长操作需求出现时决定跨会话归属、终态保留和中断恢复。

实现：`tui/local_notice.rs` 提供 `LocalNotice::{Notice,UrgentError}` 与 `notify_local`。`TuiState` 持有当前视图待显示队列，已接受助手消息回执、安全工具边界及 Turn 成功／失败／取消负责释放。`rendering.rs` 以独立的普通／错误本地提示样式复用 Conversation 布局与复制，调用方不创建渲染对象。Skills 参数／选择校验留在输入区，配置操作失败走紧急通知，管理弹窗内失败留在弹窗。

主方完成边界与迁移走查，gpt-6.1-sol / medium 子方实现并完成 7 项定向测试。走查保留刷新失败后的原请求标志，修正提示与 Agent 使用同一标记的混淆，确认复制不包含装饰、重复助手回执不重复最终答案。现有提交错误、未知命令、配置／会话弹窗和静默复制仍由原路径负责。

验证：隔离临时 LOCALAPPDATA 的 `cargo test --offline -- --test-threads=1` 共 978 通过、0 失败、16 忽略；`cargo fmt --all -- --check` 与 `git diff --check` 通过。使用确定性 Model 替身产生实际运行回执，未调用真实模型。测试日志位于本地 `target/local-notice-tests.log`。安装结果见 STATUS；人工终端体验不由离线测试替代。
