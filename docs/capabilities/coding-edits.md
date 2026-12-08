# 受控文件编辑与Turn差异

应用会话在宿主有效权限内提供`apply_patch`和`get_turn_diff`。当前实现入口及回归位置见本文；实施进度、真实任务体验和是否关闭008只看[STATUS](../STATUS.md)，本文不替代用户验收。稳定语义见[编辑契约](../contracts/EDITING_CONTRACT.md)。

## 入口与使用

应用组合入口和SessionFactory显式调用`ToolRegistry::with_file_editing`。纯库`ToolRegistry::new`默认仍为只读工具；库调用者须安装绑定根对应的宿主权限并显式启用编辑。启用工具不增加权限。

`apply_patch`需要 `patch` 字符串，可选绝对 `cwd` 选择另一个已存在的本机目录。未指定时以下示例仍应用于会话绑定根；如果原任务在 B，在读取、补丁及运行检查各调用明确选 B 即可，权限不足仍依原规则拒绝或走原审批。

```json
{"patch":"*** Begin Patch\n*** Add File: src/example.rs\n+pub fn example() {}\n*** End Patch"}
```

支持Add、Update、Delete、Update带Move to及单Call多文件。完整请求路径越界、源/目标权限不满足或同对象Move时，在任何文件应用前拒绝。Windows仅改大小写的Move也拒绝；Delete不递归删除目录。Add与Move目标沿引擎语义可覆盖已有文件，Move先写目标再删源，删除失败可能保留两份文件。文件操作经CBA访问层控制。

`get_turn_diff`参数为`{}`。编辑结果包含单次实际差异及本Turn累计快照；查询工具可再次读取当前净差异。工具活动与展开详情展示实际路径、差异、精度、裁剪和错误，简繁英使用同一结果语义。空净差异不等同累计不可用，恢复后沿历史结果展示。

工具输出限32 KiB；输入patch和单文件限1 MiB。引擎单Call源文本读取累计超过8 MiB时停止后续操作，保留实际前缀结果；Turn累计观察预算16 MiB，超预算只停用精确累计，不停用编辑。细节及失败边界以契约为准。

## 实现责任与限制

| 入口 | 责任 |
| --- | --- |
| [tools/editing.rs](../../src/tools/editing.rs) | 工具声明、完整请求准入、受控文件系统适配、结果及Turn作用域 |
| [repository/edit.rs](../../src/repository/edit.rs) | 相对路径、权限、对象类型和有界文本I/O；拒绝reparse/硬链接写入 |
| [permissions.rs](../../src/permissions.rs) | 公共规则与每Call的写权限物化快照 |
| [coding-patch](../../crates/coding-patch/UPSTREAM.md) | 固定版本复用的解析、匹配、应用delta及累计算法；来源、许可证和适配范围 |
| [TUI差异详情](../../src/tui/patch_details.rs) | 只读展示原工具结果，不生成执行事实 |

沿现有Worker/Exclusive、Call/Output和恢复链路接入。多文件应用可部分失败；取消不回滚，缺失结果不重放。互斥默认在同一 Thread 内；显式共享额度保留原共享域保护。两者都不提供跨 Agent 文件事务，也不是外部编辑器或所有进程的锁。

Turn差异只跟踪确认的patch delta；不精确结果、累计预算耗尽或前像连续性断裂会使它不可用。Shell、格式化器及外部修改不自动纳入，不提供完整工作区变更归属。长命令续接与多Agent编码的当前能力分别见[受限命令](restricted-commands.md)和[Subagent](subagents.md)；整体审阅、stdin/PTY及其他剩余范围的重开条件只由[Deferred](../DEFERRED.md)管理，当前动作见[STATUS](../STATUS.md)。

## 回归定位与影响面

以下列出源码中的确定性证据入口，不表示每次阅读本文都重新运行测试；实际执行、安装与体验记录由STATUS及交付记录维护。

| 变更主题 | 相关检查 |
| --- | --- |
| 补丁格式错误与审批分类 | [editing_tests.rs](../../src/tools/editing_tests.rs)：`malformed_patch_reports_parse_reason_before_approval_and_can_be_corrected`，覆盖 Ask/Auto/Full Access 的具体解析错误、无写入及纠正后继续执行；结果语义见[编辑契约](../contracts/EDITING_CONTRACT.md#结果部分失败与容量) |
| 工具注册、宿主显式启用及权限 | [coding_tools.rs](../../tests/coding_tools.rs)：`defaults_remain_readonly_and_editing_requires_explicit_host_opt_in`、`readonly_target_rejects_all_files_before_any_write_and_cancelled_job_does_not_start` |
| 多文件、用户修改、操作预拒绝和部分失败 | 同文件：`multi_file_patch_preserves_user_changes_and_exposes_actual_diff`、`outside_source_or_move_target_rejects_the_whole_patch_before_writing`、`later_conflict_keeps_completed_file_and_turn_diff_cancels_reverted_changes` |
| 删除、移动、覆盖及别名保护 | 同文件：`delete_and_move_report_actual_changes_and_preserve_overwritten_target_in_diff`、`added_then_moved_then_deleted_file_leaves_no_turn_diff`、`delete_and_move_require_source_and_destination_permissions_before_any_write`、`move_with_delete_locked_source_keeps_written_target_and_reports_precise_partial_failure`、`failed_delete_preserves_completed_prefix_and_never_removes_a_directory_tree`及两个`move_to_*`别名测试 |
| Turn作用域、持久事实和未知恢复 | 同文件：`actual_agent_outputs_and_durable_history_keep_diff_scoped_to_the_current_turn`、`interrupted_patch_call_is_unknown_and_never_replayed_on_recovery` |
| 子方真实上下文及共享文件冲突 | [应用编码测试](../../src/subagent_tools/coding_tests.rs)验证子Thread/Session/Turn和followup空累计；[库层冲突测试](../../tests/multi_agent_patch_conflicts.rs)验证旧上下文冲突/回读修正与非重叠补丁，不宣称任务级锁 |
| 真实I/O失败、外部变化及Call读取预算 | 同文件：`real_write_failure_preserves_previous_file_and_invalidates_cumulative_diff`、`intervening_external_content_invalidates_turn_diff_without_failing_the_next_patch`、`repeated_large_file_updates_stop_at_the_call_read_budget_with_actual_prefix_results` |
| 路径、readonly、链接、硬链接及原文字节 | [repository/edit.rs](../../src/repository/edit.rs)中的`tests`：只读默认、更具体write、缺失readonly每Call物化、硬链接、Windows junction、UTF-8/BOM/CRLF及文件上限 |
| 上游格式、匹配、delta和累计逻辑 | [组件测试](../../crates/coding-patch/src/tests.rs)及其parser/seek_sequence等模块内测试：多文件前缀、失败精度、外部前像连续性和不同环境身份 |
| 差异摘要、精度不足和语言投影 | [patch_details.rs](../../src/tui/patch_details.rs)中的`tests`及[activity.rs](../../src/tui/activity.rs)的编辑活动检查 |

修改新工具结果字段时需同时核对模型输出、TUI实时/恢复投影和裁剪；修改访问层或权限时需核对原四个只读工具及命令权限保持原职责。修改复用组件时保留来源说明与上游行为回归，不把整个Codex运行时带入CBA。
