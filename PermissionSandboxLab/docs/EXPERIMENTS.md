# 场景与证据

2026-09-08 首个 Turn 模拟切片已运行。以下区分已验证证据与后续契约，不将模拟结果当作操作系统隔离证据。

## 已验证证据

`cargo test --offline`：15 个集成测试通过；`cargo clippy --offline --all-targets -- -D warnings` 通过，已执行 cargo fmt。测试源码：[scenarios.rs](../tests/scenarios.rs)。

| 对照 | 实际结果及解释 | 证据 |
| --- | --- | --- |
| 默认范围内写入 | 无审批，按序产生尝试、模拟进程、操作和返回事件，文件实际写入 | default_write_has_ordered_events_and_real_virtual_mutation |
| Turn 资源复用与过期 | T1 C1 批准 /archive，C2 不申请也可写；T2 C3 拒绝，旧文件保留 | [turn-grants 完整 trace 与快照](evidence/turn-grants.txt) |
| 跨轮重新明确申请 | T1 两次调用仅一次审批，T2 明确申请再次审批，均成功 | explicit_request_prompts_again_in_new_turn |
| Forbidden | 即使已有资源授权或申请额外权限也拒绝，无本次尝试/进程；Allow 规则不能遮蔽 Forbidden | forbidden_with_permission_request_never_asks_or_starts、already_granted_resources_do_not_override_forbidden_command |
| Never / 拒绝 / 未匹配剧本 | 分别为 ApprovalDisabled / ApprovalDenied / ReviewerMissing；均不执行 | never_denial_and_missing_reviewer_are_distinct_and_pre_execution |
| 授权范围 | /archive 不覆盖 /archive-other；审批不能超出申请；部分批准仅允许子范围 | scope_is_not_a_string_prefix_and_reviewer_cannot_expand_request、partial_resource_grant_is_enforced_per_operation |
| 命令批准复用 | 原命令轮内复用，改 cwd 或操作需重新审批，新轮也需重新审批 | prompt_command_reuse_requires_full_command_and_cwd |
| 部分副作用 | A/B 完成、C 资源拒绝；日志一次、源内容保留、没有隐式重试 | [partial-failure 完整 trace 与快照](evidence/partial-failure.txt) |
| 磁盘满模拟 | 已批准后写入 he 即失败，保留部分目标，只发生一次审批 | disk_full_retains_partial_target_without_more_approval |
| 创建失败 | 有 Attempt，无模拟 Process，文件不变 | creation_failure_has_attempt_but_no_simulated_process |
| 参数/文件失败 | 非规范虚拟路径在准入前拒绝；范围内缺失文件为普通执行失败 | invalid_paths_rejected_before_approval_and_missing_file_is_not_sandbox_failure |
| 只读与网络 | 只读可以读不能写，网络单独获批，仅产生模拟输出 | read_only_and_network_capabilities_are_independent |
| 确定性与展示 | 改场景名不改结果，重复运行记录相同，trace 展示不改变状态 | scenario_names_do_not_control_results_and_runs_are_deterministic、default_write_has_ordered_events_and_real_virtual_mutation |

预期与实际在此覆盖范围内一致。下一动作是学习者运行 Turn 演示并解释关键事件；恢复分支、Session/PersistentRule 和真实观察仍未验收。

## 每个场景的记录模板

- 阶段：Fake（模拟事件与内存文件）或真实观察。
- 前置状态：默认 Profile、命令规则、审批制度、文件内容。
- 学习者预期：必须出现与绝不能出现的事件、关联身份、批准范围、有效权限、文件结果。
- 实际证据：有序事件、关联 ID、文件前后内容或哈希、追加次数、产物完整性。
- 差异解释：失败层次、副作用是否发生、预期与实际的差异。
- 下一动作：结束、修参数、申请权限或有依据的有限重试。

## 场景组织原则

通过组合初始状态、规则、审批答复、动作和故障形成对照，不以场景名分支返回结果。trace 必须由执行过程产生，模拟文件表必须实际发生状态变化。

首条职责设计切片使用默认允许、资源拒绝和禁止命令三个对照路径，后续再贯通部分副作用与恢复。这里调整入口顺序以符合可组合模拟场定位，原契约的报告案例验收仍保留。

## 部分副作用与恢复场景

追加日志 A → 生成报告 B → 越界复制 C 失败 → 核验报告 → 获批后仅重试 C。

契约要求 A/B 保留，最终日志追加次数为 1，报告完整性使用内容或哈希核验；恢复记录新 Call/Attempt。当前已验证截至 C 失败的状态与不重跑，产物核验后仅复制的恢复分支留到后续切片。

## 完整契约覆盖清单

以下为完整目标；已完成部分以上表为准。命令不存在/非零退出的独立模型、恢复与重试策略、Session/PersistentRule 及真实观察未完成。

- 默认范围内读取与写入，无额外审批。
- Forbidden 携带额外权限请求仍被策略拒绝，无审批、无进程。
- 明显需要额外权限时在创建进程前审批；拒绝后无本次进程。
- Never 拒绝超范围明确申请且不询问。
- 批准 Archive 后可写 Archive，但不能写 Other。
- 创建失败、命令不存在、参数错误与非零退出正确分类。
- 已批准但磁盘满，识别普通失败及部分目标，不继续提权。
- Turn 范围内资源授权可用于后续调用，跨轮失效；命令批准仍按对应匹配条件检查。Session 复用且不跨会话；PersistentRule 保存重载后仍限制不匹配请求。
- 同 Turn 内已有资源权限时，Forbidden 命令仍在审批前拒绝；新资源范围不会自动获批。
- 同一结构化事件记录供文本 trace 与测试断言读取；前后状态与操作事件一致，不由预期结果驱动执行。
- 相同原因重复失败有预设上限；不对明确不可恢复错误机械重试。

真实观察仅在 Fake 验收后开展，单独记录实际 Profile、审批模式、执行方式、允许与禁止访问及失败前副作用。
