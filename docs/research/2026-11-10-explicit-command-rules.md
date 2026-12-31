# 显式命令规则与持久前缀授权：Codex 对照与 CBA 裁剪

> 历史调研（2026-11-10）。2026-12-31 第二批已据本调研实施用户级显式规则、持久前缀与管理入口；当前行为见[权限契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md#显式命令规则)，实现来源见[固定核心](../../crates/execpolicy/SOURCES.md)。下文“未实现/待决定”描述调研当时，不代表当前状态。

本文记录显式命令规则的行为模型、固定源码证据和 CBA 未移植部分，供后续选择范围时使用；不是已批准的实施方案。延期理由与重新启动条件唯一维护在 [Deferred 专题入口](../DEFERRED.md#权限命令与编辑候选)，当前活动与门禁仍看 [STATUS](../STATUS.md)。现行行为以[权限执行契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)为准。

## 调查来源与证据边界

2026-11-10，用户在清理 CBA 的 `local` 目录时发现：第一次使用“所有权限”被禁止且不能申请；切到“向我申请”后，可以审批执行。随后用户要求核对 Codex 源码，并将此延期主题独立记录。本次只整理文档，不启动规则平台、调整三档或改变执行语义。

参考为本地学习仓 `D:\Program\codex`，固定提交 `013972416711fafcc05fee618d42d22d1a4e3c7c`；它不是官方发行版标识。本次静态读取源码和已有测试，未编译或运行参考仓测试，未执行删除复现。下文源码链接依赖本机两仓位置，不构成 CBA 的运行或构建依赖；离开本机时需取得该提交再核对路径。

最近会话原始证据为 `%LOCALAPPDATA%\CodebaseAgent\threads\0afac2753ec8f78d\thread-28236-1794274519213687800-0.jsonl`。该用户数据不提交仓库；关键事实摘录如下，完整会话定位方法见[日志指南](../guides/LOGGING.md)。

| 记录 | 输入与宿主事实 | 结果 |
| --- | --- | --- |
| sequence 75–76，Turn 3，Call 25 | 删除脚本含 `Remove-Item … -Recurse -Force`；`mode=full_access`，`version=1` | `ApprovalRejected / Forbidden`；`source=policy_deny`，`start_admitted=false`；原因是 `Command policy forbids execution in Full Access: forced file removal` |
| sequence 82、84–85，Turn 4，Call 26 | 宿主切为 Ask，版本 2；新请求显式带 `sandbox_permissions=require_escalated` 和理由 | `source=user`，`decision=approved_for_session`，`start_admitted=true` |
| sequence 103，Call 32 的后续观察 | 观察第二次启动的命令 | `exit_code=0`，`resources_reclaimed=true`，输出包含清理数量和剩余文件统计 |

第一次是命令准入策略拒绝，进程未启动，不能据此判断 Windows 文件权限不足。第二次是另一个明确申请的动作，不是对第一次失败的自动扩权或重放；两次脚本也有局部差异，不作为逐字相同输入的运行对照。

## 两个独立维度：资源范围与审批策略

Codex 的 Full Access 预设组合为 `PermissionProfile::Disabled` 与 `AskForApproval::Never`，分别表示关闭资源沙箱和禁用审批提示，见预设定义（`codex/codex-rs/utils/approval-presets/src/lib.rs`）。关闭沙箱并不删除命令策略层。

在没有显式规则匹配的危险命令上，Codex 的 fallback 会按审批策略选择 Prompt 或 Forbidden；Never 对应 Forbidden。CBA 现有 Full Access 对齐这一预设组合，因此这条拒绝路径与参考实现一致，不能归因于 CBA 单独偏离 Codex。入口见 Codex exec_policy（`codex/codex-rs/core/src/exec_policy.rs`） 的 `render_decision_for_unmatched_command_for_platform` 和 [CBA 准入](../../src/tools/approval.rs) 的 `authorize_call` 所在实现。

Codex 内部还可以组合“关闭沙箱 + OnRequest”：危险命令仍可请求审批。已有测试 `dangerous_rm_rf_requires_approval_in_danger_full_access` 使用这一组合，见测试源码（`codex/codex-rs/core/src/exec_policy_tests.rs`）。CBA 三档当前没有独立暴露该组合；是否增加或改变产品档位，是另一个待决定问题，不因规则专题拆出而自动选定。

## Codex 显式规则的表达与匹配

命令规则使用 Starlark 语法的 `.rules` 文件，核心入口为 `prefix_rule`。以下仅为解释语义的样例，不会由本文加载或授权：

```python
prefix_rule(pattern=["git", "status"], decision="allow")
prefix_rule(
    pattern=["git", "push"],
    decision="prompt",
    justification="推送前确认目标",
)
prefix_rule(
    pattern=["git", "reset", "--hard"],
    decision="forbidden",
    justification="禁止丢弃工作区修改",
)
```

- 规则逐个匹配参数 token 的前缀，不是命令字符串包含判断。`["git", "status"]` 匹配 `git status --short`，不匹配 `git log`；前缀之后的参数不受本规则约束。
- 某个位置可以使用候选列表，例如 `["git", ["status", "diff"]]`。前缀越短，匹配范围越大，不等于完整动作或特定文件授权。
- `decision` 支持 allow、prompt、forbidden，省略时默认为 allow；`justification` 保存规则理由。
- `match` / `not_match` 是加载时校验的正反例，不是运行中的额外授权来源。
- `host_executable(name=..., paths=[...])` 可限制绝对程序路径向程序名规则回退时的程序身份。精确首 token 匹配优先；启用宿主程序解析且无精确匹配时，才考虑 basename 回退，有路径列表时只接纳列表中的路径。

语法与示例见 execpolicy README（`codex/codex-rs/execpolicy/README.md`），实现见 `codex/codex-rs/execpolicy/src/parser.rs`、`codex/codex-rs/execpolicy/src/rule.rs` 和 `codex/codex-rs/execpolicy/src/policy.rs`。

## 显式规则与危险 fallback 的关系

1. 对可以分析的 shell 调用提取命令片段；不能充分解析时保留原调用，不承诺理解任意程序。
2. 对每个片段查显式规则；有匹配就使用显式规则，只有没有匹配时才进入危险检测与审批策略 fallback。
3. 汇总同一片段的匹配和多个片段的结果，取 `Forbidden > Prompt > Allow`。
4. Forbidden 直接拒绝；Prompt 根据审批策略发起审批，Never 等不允许该提示的策略会转为拒绝；Allow 进入执行准备。

因此，显式 Allow 可以替代危险 fallback，但不能覆盖同时命中的显式 Forbidden 或 Prompt。这里不是最后加载一条就覆盖，也不是较长 Allow 自动覆盖较短 Forbidden。源码依据为 `Policy::matches_for_command_with_options`、`Evaluation::from_matches` 以及 `ExecPolicyManager::create_exec_approval_requirement_for_parsed_commands`。

| 已被危险检测覆盖的命令 | Full Access + Never 的结果 |
| --- | --- |
| 没有显式规则匹配 | fallback Forbidden，不能申请 |
| 只有显式 Allow 匹配，整个调用无更严格片段 | 可以通过命令准入 |
| 匹配显式 Prompt | 需要审批，但 Never 禁止提示，最终拒绝 |
| 匹配显式 Forbidden | 直接拒绝，批准不能覆盖 |

Codex 对 `Remove-Item … -Recurse -Force` 的危险识别有测试（`codex/codex-rs/shell-command/src/command_safety/windows_dangerous_commands.rs`） `powershell_remove_item_recurse_force_is_dangerous`。本次清理脚本包含循环、变量和其他调用，尚未针对该完整脚本检查 Codex 的片段提取结果；不能假定添加一条 Remove-Item 前缀规则即可允许整个脚本。

## 规则来源、批准与持久化

Codex 从有效配置层的 `rules/*.rules` 加载规则，跳过禁用的项目层，按配置要求可忽略用户/项目规则，并合并 requirements 策略；不从普通仓库文本或聊天内容推导命令授权。参考 `load_exec_policy`。

审批还可以携带规则修改建议：模型提供的 `prefix_rule` 只是候选，宿主校验它是否适用于当前动作，并过滤部分过宽建议；相关调用方也可以选择不接受 prefix 规则。只有用户选择规则修改对应的批准后，才沿 `ApprovedExecpolicyAmendment` 路径保存。普通“批准本次”不自动变成持久规则，也不是每次审批都有持久批准选项。

保存目标为 `$CODEX_HOME/rules/default.rules`，追加 allow 前缀并更新当前内存策略，后续进程重新加载文件。入口见 `codex/codex-rs/core/src/exec_policy.rs` 的 `append_amendment_and_update` / `default_policy_path`、审批回调（`codex/codex-rs/core/src/session/handlers.rs`） 的 `exec_approval` 和规则追加（`codex/codex-rs/execpolicy/src/amend.rs`）。持久规则的复用范围由前缀及配置加载范围决定，不绑定原 Call 或原 Session。

规则还可离线检查，例如 `codex execpolicy check --rules path/to/policy.rules git status`；结果包含匹配的前缀、决策、理由和必要的程序解析信息。此入口用于检查规则，不执行被检查命令。

## 显式 Allow 对沙箱的影响及限制

普通 fallback Allow 只表示命令无需审批，不自动扩大资源范围。显式 Allow 则有更强的路径：只有解析出的每个命令片段都得到显式 Allow，准入结果才设置 `Skip { bypass_sandbox: true }`；部分片段只是 fallback Allow 不满足该条件。

实际执行仍有资源门禁。sandbox_override_for_first_attempt（`codex/codex-rs/core/src/tools/sandboxing.rs`） 会先检查是否允许无沙箱执行：存在 denied-read 限制时，命令 allow 不能移除这些限制；显式扩权已批准也应保留相应限制。只有允许旁路的资源形态才会将上述结果转为首次执行绕过沙箱。

因此不能把显式规则理解成单纯免弹窗，也不能宣称它无条件绕过所有路径限制。是否让 CBA 的显式 Allow 具有同样的资源效力，必须在设计时单独决定。

## CBA 对照与主动裁剪

| 机制 | 固定 Codex | CBA 当前实现与影响 |
| --- | --- | --- |
| 普通命令受限直跑、有限危险检查 | 主链支持 | 已独立实现主干；使用 PowerShell/Bash 分析与有限包装递归，不保证全部语法等价 |
| Allow / NeedsApproval / Forbidden | 区分三态 | 已实现，Forbidden 先于 Full 快捷路径和批准缓存 |
| 危险动作审批及 Full + Never 拒绝 | 按审批策略处理 fallback | Ask 交人工、Auto 交独立 reviewer、Full 危险拒绝 |
| 用户规则文件、Allow / Prompt / Forbidden 配置 | 支持 | 未实现；不能预设某类命令免审、强制审批或禁止 |
| 显式 Allow 替代危险 fallback | 支持 | 未实现；Full 命中危险后没有规则覆盖入口 |
| 前缀授权、审批时写回、跨重启加载 | 支持 | 未实现；已有批准不会推广成某类命令的长期授权 |
| 所有片段显式 Allow 的条件性沙箱旁路 | 支持 | 未实现；普通命令允许不授予额外文件/网络权限 |
| 程序身份元数据、正反例验证、规则检查 CLI | 支持 | 未实现；没有对应用户规则管理入口 |
| 会话内动作复用 | 与持久前缀规则分开 | CBA 有完整动作缓存；工具、完整参数及额外权限严格匹配，并受策略版本和 Session 隔离约束 |

CBA 的现行实现入口为 [command_policy.rs](../../src/tools/command_policy.rs)、[tools/approval.rs](../../src/tools/approval.rs) 和 [approvals.rs](../../src/approvals.rs)。例如批准一次 `cargo test` 不等于批准后续所有 `cargo test …`；修改参数、权限或策略版本、重开 Session 不能自动沿用旧动作批准。

这些裁剪已在[原命令策略计划](../archive/permissions/command-execution-policy-plan.md#对照codex做与不做)和[交付记录](../archive/permissions/2026-11-06-command-execution-policy-delivery.md)明确记录，不把本次整理追认为现行交付缺陷或待补齐承诺。独立 `request_permissions` 与完整细粒度授权平台仍是[其他延期候选](../DEFERRED.md#权限命令与编辑候选)，不随本专题绑定启动。

## 启动设计前需要决定的边界

以下为待决定问题，不是已选择的方案：

- 优先解决哪种具体需求：同类动作重复审批、提前允许某类命令、管理员禁止某类命令，还是 Full Access 的拒绝体验；不默认整体复刻规则平台。
- 授权粒度采用完整动作、参数前缀还是其他表达；规则由谁创建、查看、修改、撤销，模型建议如何与宿主授权区分。
- 规则适用于用户、项目、Thread 还是其他范围；项目文件信任、父子继承、跨重启复用和配置刷新如何确定。
- Allow 仅免命令审批，还是也替代危险 fallback、允许资源扩大或沙箱旁路；与 readonly/deny、显式 Forbidden 和审批模式的优先关系是什么。
- 写入失败、解析失败、撤销及切档竞争如何暴露；如何保证旧授权不能启动新动作。

选定范围后再形成行为方案，至少核对正常命中、未命中 fallback、多规则/多片段冲突、重启复用、撤销、持久化失败及授权期间切档等适用场景。按项目现有工作流做轻量对抗审查和与改动相称的验证；本文不预先规定必须新增 DSL、规则编辑器或产品档位。
