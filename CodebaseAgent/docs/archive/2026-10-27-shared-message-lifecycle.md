# 公共消息生命周期交付

用户通过消息形态梳理并授权设计、实施：持续状态也属于公共基础，“正在思考”由 Agent 事件驱动但不能独占消息机制；动画先保持原样。行为与边界见[设计记录](../architecture/shared-message-lifecycle.md)和[界面契约](../contracts/INTERFACE_CONTRACT.md#continuous-operation-and-status-messages)。

实现将 `local_notice.rs` 扩展并重命名为 `display_messages.rs`，承载一次性回执、持续操作与可替换／撤下的持续状态。操作句柄由视图身份和局部序号组成，Conversation 保留条目 ID 并仅在本地化内容／样式变化时增加 revision。终态吸收迟到更新，待插入操作合并最新状态，结束后保留最终结果。RunActivity 适配当前事实为公共状态，不存第二套运行状态；ActivityGroup 保持原位置和显示条件，状态源标识固定，避免工具节点增长改变身份。

呼吸色计算和绘制在公共基础，Agent 运行、普通空闲与空白视图三个循环都依据可见活动内容调度。终态、离屏、模态和选择快照不请求相应动效；动效不改变原文、revision 或未读数。显示条目内容变化沿用既有布局与滚动锚点机制。没有改 Agent 正文提交、工具执行、Thread 持久化或 Skills 刷新策略。

主方完成设计、文档及集成走查；gpt-6.1-sol / medium 子方实现及定向测试。走查修正状态撤下时旧阶段摘要的回退，检查状态标识从空过程到出现工具节点的一致性，确认空闲和空白循环均接入 tick。无新增依赖、事件总线或任务调度器。

验证：新增 7 项测试；TUI 串行隔离测试 350 通过、8 忽略。完整临时 LOCALAPPDATA 隔离的 `cargo test --offline -- --test-threads=1` 共 985 通过、0 失败、16 忽略；`cargo fmt --all -- --check`、`git diff --check` 通过。日志为本地 `target/shared-message-tests.log`，未调用真实模型。安装结果见 STATUS，用户真实终端体验另行确认。

限制：持续操作 API 由测试夹具验证，本轮没有新增真实长操作业务入口；真实生产接入为一次性通知与“正在思考”等运行状态。后续真实操作应在其拥有者处保证开始／更新／异常终态闭环，不把显示句柄当执行任务。取消按钮、后台任务中心、跨进程进度恢复和 S14 仍未启动。
