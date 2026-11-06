# Host World State

宿主环境、权限与能力说明经分区更新进入明确的宿主History事实。稳定行为唯一见[World State契约](../contracts/WORLD_STATE_CONTRACT.md)；本页描述现有代码及回归入口。技术接线已有实现，执行验证、安装和用户验收状态只看[STATUS](../STATUS.md)，不能由测试入口存在推导验收完成。

## 当前范围与责任

`src/world_state.rs`拥有environment、permissions、capabilities、skill_catalog四分区快照、差异判断、确定性渲染及合法性检查，不读盘或安排采样。`ToolExecutor::world_state`从原有效权限/工具上下文提供来源：environment只含bound workspace/platform，permissions含摘要及完整有效路径规则，capabilities保留原能力说明；`Agent::current_world_state`组合Skills目录。没有完整shell/cwd/date采集，也不热加载权限配置文件；`/permissions`模式变更仍由审批宿主生效并在后续快照反映，见[权限来源](../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)。

`Agent::project_world_state`准备候选，`accept_prepared_world_state`在容量与取消检查后持久接纳再安装。基线来自保留History完整快照，不单独维护“模型已读”标志。同Step重试冻结；新Step重新比较；不变无新增。`model/history_projection`及Chat适配器保留宿主身份与原历史位置，实际正文参与容量计量；固定instructions不再拼权限，ToolSpec与原生调用身份不因状态变化改写。

`thread_store`保存更新及一条完整状态checkpoint，纯projection负责恢复，已接纳宿主事实不受Turn后续失败影响。`agent/turn_context`的compactor可以读取prepared旧候选；最终Skills清单刷新/核对后单次捕获当前状态，供replacement容量、checkpoint和安装共同使用。`SubagentOrigin`排除父状态，子方从自身装配建立状态。持久细节归[持久契约](../contracts/PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)。

Skills目录已作为独立分区消费通用机制，完整性、last-good、当前禁用、预算和来源监控由[Skills能力](skills-local-packages.md)拥有，不在World State模块重建扫描器。项目规则仍独立投影；字段diff、动态工具声明、其他来源监控及持久存储优化仍见[Deferred](../DEFERRED.md)与[Skills延期登记](../SKILLS_DEFERRED.md)。

## 回归证据入口

以下是源码中可定位的测试，不在本页宣称已执行或通过数量：

- `src/world_state.rs`：`bootstrap_is_full_and_unchanged_is_noop`、`changed_added_and_withdrawn_sections_are_reported_once_in_order`、`unknown_empty_and_known_empty_have_different_behavior`及渲染/严格反序列化测试。
- `tests/world_state.rs`：`changing_host_state_preserves_fixed_instructions_and_prior_history`、`removal_is_an_explicit_retraction_and_does_not_repeat`、`ordinary_retry_uses_frozen_state_and_next_turn_observes_change`、`capacity_rejection_does_not_accept_candidate_or_advance_baseline`、`accepted_state_survives_failed_turn_recovery_without_becoming_user_content`。
- `src/model/history_projection_tests.rs`：`world_state_is_host_authored_in_actual_custom_and_sdk_wire_requests`、`world_state_changes_append_without_rewriting_wire_prefix_or_tool_declarations`、`world_state_counts_toward_canonical_and_projected_request_capacity`及原生调用因果测试。
- `src/agent/tests/persistence_faults.rs`：`world_state_commit_failure_never_samples_or_installs_the_candidate`；`src/thread_store/world_state_tests.rs`覆盖失败/取消/中断恢复、部分写入、非法作用域与未声明分区变化、原子checkpoint及显式重复压缩。
- `tests/world_state_lifecycle.rs`：自动压缩重建/重开和管理式compact后新Session变化；`src/subagent_context.rs`：`parent_world_state_does_not_become_child_authorization_or_background`。
- `tests/skills_sync.rs`：目录变化追加宿主分区、保持历史前缀，以及原生watch到下一Step的目录更新不注入新正文；Skills的具体证据由其能力页路由。

这些入口证明需要守住的确定性边界；真实模型的缓存指标或人工体验不由离线测试替代。
