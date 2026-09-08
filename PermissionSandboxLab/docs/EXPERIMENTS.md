# 场景与证据

## 持久规则切片（2026-09-08）

当前 45 个测试通过（新增 [persistent.rs](../tests/persistent.rs) 七项），fmt、Clippy 通过，九个 CLI 场景已运行。第一条重载测试在尚未保存规则时返回 ReviewerMissing，而预期 Success；实现保存/加载后通过。

- [首次保存](evidence/persistent-save.txt)：审批 → PersistentRulesSaved → 执行成功。
- [新进程重载](evidence/persistent-reload.txt)：PersistentRulesLoaded → A 命中 Allow，无审批；A+B 的 B 未匹配、默认 Prompt，预设拒绝，整条请求无 Attempt。
- 测试覆盖单项匹配与组合最严格结果、cwd/内容变化、Forbidden、保存失败不生效、拒绝无关/空规则、真实文件重载但资源授权不继承、五类操作及任意字节往返、文件替换和损坏格式拒绝。

宿主 I/O 只用于规则文件和测试独立临时文件；实际命令仍完全模拟，不作为真实沙箱证据。`.lab/operation.rules` 已生成并被 Git 忽略，重复运行 save 会命中现有规则而非重新询问。

## 命令批准 Session 切片（2026-09-08）

当前 38 个测试通过（新增 [command_session.rs](../tests/command_session.rs) 的六项测试），fmt、Clippy 与差异检查通过，七个 CLI 场景已运行并同步 trace。

[command-session trace](evidence/command-session.txt)：C1 Missing 后获批；跨轮 C2 Session 命中、无审批；C3 仅扩大显式资源申请后 Missing，预设审批拒绝，无 Attempt。SessionEnded 记录资源与命令批准失效。

测试覆盖同键跨轮、cwd/操作/申请变化（含空申请）、资源顺序去重与原因/故障无关、两种混合时效、部分资源批准、新 Session/Never 和 Forbidden。扩大申请但资源已由默认 Profile 覆盖时，仍验证命令重新审批。首次测试在尚无 Session 命令存储时因第二次出现 approval=2 而失败，实现后通过。

以下记录保留各切片阶段语境；命令 Session 缓存现已实现，持久规则与内部重试尚未实现。

## Session 资源授权切片（2026-09-08）

当前总计 32 个测试通过，fmt 与 Clippy 通过；六个 CLI 场景已运行，旧证据同步增加 Session 和权限来源事件。

[session-grants trace](evidence/session-grants.txt)：T1 批准 `/data`；T2 不再申请即可写 `/data/b`；写 `/other/c` 被沙箱拒绝；SessionEnded 记录 `/data` 授权到期。T0 是 Session 级事件，无所属 Turn。

[tests/session.rs](../tests/session.rs) 的六项测试覆盖跨轮复用与范围限制、新 Session 保留文件但不继承权限、命令批准仍轮内有效与 Forbidden、混合 Turn/Session 授权、非法授权与新申请、恢复核验及续跑使用 Session 权限。TDD 首次运行在仍按 Turn 存储资源时得到 SandboxDenied，而预期 Success；实现 Session 存储后通过。后续全量检查中，完整事件顺序断言随新增事件同步更新后通过。

以下旧切片记录保留其阶段语境；Session 资源授权现已实现，动作批准的 Session 缓存与持久规则尚未实现。学习者运行复核范围以 STATUS 为准。

2026-09-08 首个 Turn 模拟切片已运行。以下区分已验证证据与后续契约，不将模拟结果当作操作系统隔离证据。

## 已验证证据

`cargo test --offline`：26 个集成测试通过（原 15 个 + 恢复 11 个）；`cargo clippy --offline --all-targets -- -D warnings` 通过，已执行 cargo fmt。测试源码：[scenarios.rs](../tests/scenarios.rs)、[recovery.rs](../tests/recovery.rs)。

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

首个 Turn 演示已由学习者运行并完成答疑。新增局部恢复切片证据如下；Session/PersistentRule 和真实观察仍未验收。

## 局部恢复切片证据

先写恢复成功测试，旧运行器只产生一个 Call，因预期两个 Call 而失败；实现后该测试通过，另加停止条件及边界对照。以下全部为模拟文件/事件。

| 前置与预期 | 实际证据与解释 | 下一动作 |
| --- | --- | --- |
| 前两步完成，复制因资源边界失败，源内容与预期一致 | [recovery trace](evidence/recovery.txt)：原结果返回 → 内容匹配 → 新 C2/recovery-of=1 → 审批 → 新 Attempt/模拟进程；仅复制，日志仍一次 | 前两个恢复场景已运行并答疑；具体复核范围见 STATUS |
| 文件存在但内容不符 | [recovery-bad-artifact trace](evidence/recovery-bad-artifact.txt)：ContentMismatch，只有 C1，无审批 | 停止该分支，重新诊断产物 |
| 已有目标写权限，磁盘满留下部分目标 | [recovery-disk-full trace](evidence/recovery-disk-full.txt)：ExecutionFailed，目标内容 com，NotResourceDenial，无提权 | 需要环境与残留状态处理，不在本切片自动修复 |
| 文件缺失、同长度不同字节、不可读 | recovery.rs 的 missing_incomplete_or_unreadable_artifacts_stop_before_requesting_permissions、only_complete_bytes_pass_even_when_length_matches | 停止，不以观察快照绕过读取权限 |
| 声明目标必须不存在，但已有目标 | absence_guard_prevents_overwriting_an_existing_target：UnexpectedFile，旧内容保留 | 停止，避免隐式覆盖 |
| 新请求被 Forbidden 或审批拒绝 | new_call_still_obeys_policy_and_approval_denial：有新 Call、无新 Attempt/进程，旧副作用保留 | 返回拒绝 |
| 新请求再次资源失败或部分写入失败 | a_second_sandbox_denial_stops_at_one_continuation、failure_during_continuation_keeps_partial_target_and_stops：最多两个 Call，不递归重试 | 记录结果和上限，停止 |
| 成功或创建失败、非法/重复恢复配置、剩余多操作 | 对应恢复测试验证无多余恢复、配置拒绝、仅剩余操作按序执行 | 保持当前边界 |

此覆盖范围内预期与实际一致。失败操作下标来自模拟器的结构化操作，不表示真实 shell 能无条件提供相同恢复能力。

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

契约要求 A/B 保留，最终日志追加次数为 1，报告完整性使用内容或哈希核验；恢复记录新 Call/Attempt。当前已通过内容比较、仅复制和调用关联验证完整链路，见上述局部恢复证据。

## 完整契约覆盖清单

以下为完整目标；已完成部分以上表为准。命令不存在/非零退出的独立模型、环境修复、通用重试策略、Session/PersistentRule 及真实观察未完成。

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
