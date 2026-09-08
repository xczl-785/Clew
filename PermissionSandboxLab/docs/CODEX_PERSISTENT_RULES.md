# 持久命令规则：源码对照与实践准备

核对日期：2026-09-08；本地 Codex HEAD `2c9ab84edb3c551b8ae300832631ec7004189efd`。先经 CodeGraph 定位，再读取相关实现与测试断言；没有执行 Codex 测试或修改其规则文件。本文件属于 M2 持久规则准备，当前推进动作只看 [STATUS.md](STATUS.md)。

## 持久规则与 Session 缓存的区别

Session 缓存记录某次批准的匹配键，属于运行态。持久命令批准在此 Codex 路径中修改 exec policy：写入 `.rules` 文件并更新内存策略，下一次加载配置时重新解析。它不是把 Session 的命令键、额外资源授权或历史文件快照整体落盘。

[core/src/exec_policy.rs](../../../codex/codex-rs/core/src/exec_policy.rs) 的 `append_amendment_and_update`（447）先持有更新锁，调用文件追加函数，写入失败则返回错误；成功后检查并更新内存 Policy。默认路径由 `default_policy_path`（831）组成，为传入 codex_home 下的 `rules/default.rules`。

[execpolicy/src/amend.rs](../../../codex/codex-rs/execpolicy/src/amend.rs) 的 `blocking_append_allow_prefix_rule`（65）拒绝空前缀，将每个参数安全序列化，追加形如 `prefix_rule(pattern=["git", "status"], decision="allow")` 的文本。

`load_exec_policy`（exec_policy.rs:645）遍历有效配置层收集 `.rules`，读取、解析并合并 requirements。不能把规则文件当作无条件高于环境约束的全局批准；禁用配置层和忽略用户/项目规则的设置也影响加载。这里未复刻完整配置分层。

## 前缀指参数序列，不是任意字符串或组合命令前半段

[PrefixPattern::matches_prefix](../../../codex/codex-rs/execpolicy/src/rule.rs)（45）逐 token 匹配：规则 `[git, status]` 可以匹配 `[git, status, --short]`，不能据字符串开头相似就匹配 `[git, status-extra]`。

[Policy::check_multiple_with_options](../../../codex/codex-rs/execpolicy/src/policy.rs)（265）逐条评估传入的命令段并汇总匹配。规则未匹配的段调用 fallback；汇总采用严格决策，Forbidden 高于 Prompt 高于 Allow。不能因为第一段被允许就批准新增段。shell 如何可靠拆段另有解析边界，本实验不实现任意 shell 解析。

当前模拟命令是强类型操作列表，因此不能直接给整条列表加“前缀匹配”就宣称等同于 Codex。拟先保持结构化输入，为每个操作独立匹配明确的规则，再汇总；参数 token 前缀需要另有真实的参数模型，不能用与执行行为脱节的 shell 标签冒充。

## 必须补充的执行方式差异

此前“ExecPolicy Allow 只负责命令准入、执行仍检查资源范围”是实验现有约束，不能推广为当前 Codex 所有路径。

`exec_policy.rs:420` 的 Allow 分支产生 `Skip`；当每个解析出的命令段都有显式 Allow 规则时，设置 `bypass_sandbox: true`。这并不直接等于所有外部限制被取消：

- [sandboxing.rs:238](../../../codex/codex-rs/core/src/tools/sandboxing.rs) 的 `sandbox_override_for_first_attempt` 在存在拒绝读取限制时不覆盖沙箱；否则上述标记可选择首个 Attempt 绕过沙箱。
- [orchestrator.rs:231](../../../codex/codex-rs/core/src/tools/orchestrator.rs) 还检查 owner network policy，并在编排时选择实际执行模式。

后续应为“持久规则影响执行方式”建立单独的模拟切片，与拒绝读取及网络约束一起核对。当前阶段不擅自放宽实验资源边界，不将此差异永久排除，也不把普通资源 Profile 永久修改作为替代实现。

## 已阅读的测试断言

| 测试 | 证据 |
| --- | --- |
| [exec_policy_tests.rs:1695](../../../codex/codex-rs/core/src/exec_policy_tests.rs) `append_execpolicy_amendment_updates_policy_and_file` | 新前缀在内存策略匹配带后续参数的命令，文件内容等于预期规则文本 |
| 同文件:1728 `append_execpolicy_amendment_rejects_empty_prefix` | 空前缀更新返回错误 |
| 同文件:1884 `multi_segment_shell_requires_policy_allow_for_every_segment_to_bypass_sandbox` | 只有部分命令段被显式允许时，bypass_sandbox 为 false；该测试的 fallback 仍可令总体 Skip，不能说未命中必定 Prompt |
| 同文件:1915 `multi_segment_shell_bypasses_sandbox_when_every_segment_matches_policy_allow` | 每段均命中显式 Allow 时，bypass_sandbox 为 true |
| [execpolicy/tests/basic.rs:597](../../../codex/codex-rs/execpolicy/tests/basic.rs) `strictest_decision_across_multiple_commands` | git status 命中 Prompt，git commit 同时命中 Forbidden，组合结果为 Forbidden |

## 实验实现与已知差异

学习者认可逐操作评估、未匹配走默认策略、组合取严格结果后，已实现规则保存/重载。OperationRule 精确匹配 cwd 与完整单个操作；这不是参数 token 前缀。ApprovePersistent 保存前验证规则属于当前命令，保存成功才更新运行态；文件格式带版本头，各字段十六进制编码，避免路径分隔符与任意字节歧义。FileRuleStore 采用同目录临时文件写完后替换，不实现并发写入者协调。45 项测试和九个运行场景见 EXPERIMENTS。

资源授权及 Session 缓存不会写入规则文件；没有复刻 Codex 的 Starlark、配置分层、shell 拆解或执行模式切换。下述准备说明保留为设计依据，其控制语义已得到学习者认可。

## 切片设计依据

目标：模拟批准一条明确命令规则、保存、在新 Session 重载后匹配；同时证明追加操作不能继承前一段规则，资源授权不随命令规则自动恢复。

建议语义：规则评估每个结构化操作；未匹配按显式配置的默认策略，演示设为 Prompt；组合结果取最严格项。持久化仅保存规则定义，不保存运行态授权。保存失败不报告规则已生效；无效规则文件明确报错，不退化为全放行。宿主文件写入限工程内独立实验数据目录，不接触真实 Codex 配置。

控制语义已确认：规则只允许操作 A，下一次提交 A+B，B 无匹配时按默认策略；演示默认 Prompt。组合请求整体准入通过后才开始执行，不能因 A 已获准就继承给 B。不重复索要已理解的严格缓存和 Session 生命周期。
