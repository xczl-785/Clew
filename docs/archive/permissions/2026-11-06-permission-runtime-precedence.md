# Codex同进程审批与权限选择的判定规则

历史说明：固定版本调查/候选记录，不是CBA当前规则或实施授权。CBA后续已交付的差异与取舍见[历史包](README.md)及[收口记录](../closed/2026-11-06-permission-approval-ui.md)；现行语义由[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)拥有。

本页回答新建、切换、冷恢复时，临时选择、配置默认和Thread自有设置如何竞争。依据本地Codex干净提交`013972416711fafcc05fee618d42d22d1a4e3c7c`的源码与已有测试，未编译、未运行测试、未调用模型。下述行为是该版本Codex事实，不直接成为CBA实现要求；CBA已确认的行为见[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，同进程临时默认已转入[现行权限来源](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)。

## 结论

Codex没有一条适用于所有入口的“临时 > 会话 > 全局”规则。新建只继承主动选择；已加载Thread切换保留目标自身设置；本地冷恢复可以被主动选择覆盖。切换还会根据目标设置的来源，重新判断哪些值可作为后续新建的默认，因此临时选择也不是固定到进程退出都不变的一份全局开关。

“档位”在UI中是一个选择，但源码分别处理审批策略、审查者、权限profile。以下表格是在配置正常读取、没有组织约束冲突时的主路径；字段可以分别覆盖，并不总是整个档位一起替换。源码还含配置读取失败的内存回退，不能将正常路径当成所有故障状态的统一优先级公式。

## 来源比值本身更重要

| 状态来源 | 含义 | 能否带入新Thread |
| --- | --- | --- |
| 有效配置 | 用户配置、项目配置及启动覆盖等解析后的基线；不是只读一个config.toml字段 | 没有有效主动选择时采用 |
| Explicit／主动profile选择 | 启动显式参数，或当前进程明确选用并被服务端接受的权限 | 可以，仍需满足目标约束 |
| Restored／Preserve | 为继续已有Thread而恢复出来的设置 | 不因恢复本身带入新Thread |
| Thread保存设置 | 服务端持久状态；冷恢复时可被显式请求覆盖 | 用于目标Thread，不自动等于主动的新建默认 |

类型证据：[app.rs](../../../../../codex/codex-rs/tui/src/app.rs) L699–773。启动参数只在确实显式指定时记入运行态来源，普通配置值不会自动被标成主动选择，见[startup.rs](../../../../../codex/codex-rs/tui/src/app/startup.rs) L129–164及[resume_permissions.rs](../../../../../codex/codex-rs/tui/src/resume_permissions.rs) L18–47。

## 按入口判定

| 入口 | 实际规则 | 主要证据 |
| --- | --- | --- |
| `/permissions` | 更新当前Thread，服务端确认后接纳真实设置并记为主动选择；不顺带写全局配置 | [config_persistence.rs](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L268–363、438–457；[thread_routing.rs](../../../../../codex/codex-rs/tui/src/app/thread_routing.rs) L1137–1164 |
| 新建Thread | 重新读取目标环境配置，再叠加Explicit；Restored／Preserve不用于新建 | [new_session.rs](../../../../../codex/codex-rs/tui/src/app/new_session.rs) L63–109；[agents_overview.rs](../../../../../codex/codex-rs/tui/src/app/agents_overview.rs) L940–1093 |
| 切到已加载Thread | 只附着并保留目标现有设置，不把来源Thread的临时选择强加给目标 | [agents_overview.rs](../../../../../codex/codex-rs/tui/src/app/agents_overview.rs) L543–647；[app_server_session.rs](../../../../../codex/codex-rs/tui/src/app_server_session.rs) L2202–2207 |
| 本地冷恢复未加载Thread | 有显式运行选择／启动参数的字段，以显式值覆盖；没有显式值的字段由服务端恢复Thread保存设置；配置承担基线／缺省 | [config_persistence.rs](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L76–100；[session_lifecycle.rs](../../../../../codex/codex-rs/tui/src/app/session_lifecycle.rs) L1355–1375；[app_server_session.rs](../../../../../codex/codex-rs/tui/src/app_server_session.rs) L2194–2267 |
| 新进程无权限启动覆盖 | 新Thread读有效配置；已有Thread恢复保存设置，不把普通配置值当显式覆盖 | [resume_permissions.rs](../../../../../codex/codex-rs/tui/src/resume_permissions.rs)；[thread_processor.rs](../../../../../codex/codex-rs/app-server/src/request_processors/thread_processor.rs) L4460–4480 |
| 断线重连 | 只补回与当前Thread自己缓存相匹配的运行选择；不把其他对话后来改变的app级状态误投回来 | [reconnect.rs](../../../../../codex/codex-rs/tui/src/app/reconnect.rs) L136–174 |

服务端恢复并不是“配置文件永远覆盖Thread”。恢复请求会省略未显式指定的审批／权限字段；服务端在字段没有请求覆盖时才填入最后保存的设置。直接对应测试是[thread_resume.rs](../../../../../codex/codex-rs/app-server/tests/suite/v2/thread_resume.rs) L1111–1140：省略approval_policy恢复保存值，显式传值则覆盖保存值。

## 切换后临时来源会改变

切到已加载Thread时，导航路径先过滤此前的运行覆盖，再按目标Thread重建状态。仅因恢复而取得的不同设置记为Restored／Preserve，不用于下一次新建。见[agents_overview.rs](../../../../../codex/codex-rs/tui/src/app/agents_overview.rs) L752–840。

但如果目标Thread的当前profile曾在本TUI中主动选用，客户端有按Thread保存的`selected_permission_profiles`记录；重新附着该Thread时会再次接纳为主动选择。见[session_lifecycle.rs](../../../../../codex/codex-rs/tui/src/app/session_lifecycle.rs) L752–767。因此也不能笼统说“每次切Thread都会清空临时默认”。

已有测试给出了两个直接对照：

- [agents_overview_tests.rs](../../../../../codex/codex-rs/tui/src/app/agents_overview_tests.rs) L1760：显式选择只覆盖未加载目标，已加载目标保留自身设置；约束冲突时拒绝恢复。
- [background_task_defaults_tests.rs](../../../../../codex/codex-rs/tui/src/app/tests/background_task_defaults_tests.rs) L630：主动选择连续带入两个新Thread；L686–863：恢复出的profile不自动继承，但主动选过的profile在切走、切回后仍可用于后续新建。

## 具体场景

以下Ask／Full只是便于理解的预设简称，假定无CLI权限覆盖、无组织约束、同一有效配置默认Ask。

1. A主动选Full，随后直接新建B：B可以继承Full，磁盘全局默认仍为Ask。
2. 从A切到已经加载、保存Ask、且本TUI未主动选过档位的C：C使用自己的Ask；仅恢复C不构成新的主动选择，随后新建按有效配置默认，而不是继续把A的Full强加过来。
3. 若C当前profile在本TUI曾主动选过，切回C时可恢复这份主动选择来源，后续新建可以沿用C的选择。
4. A有主动Full，目标C是已卸载、需要本地冷恢复的Thread：这条恢复入口允许主动Full覆盖C保存设置。它与“切到已加载C”不同，不能合并表述。
5. 退出进程后无权限参数重启：仅内存选择不再存在；已有Thread仍可恢复自己保存的模式，新Thread按有效配置。显式启动参数则另行参与覆盖。

以上场景从源码与既有测试静态推导，未在本轮交互运行Codex。

## 额外边界与对CBA的意义

远程app-server恢复会省略本地权限覆盖，显式要求覆盖的路径可以直接拒绝；不把本地冷恢复规则泛化到远程。只读查看其他写入者占用的对话还会保留原主动选择，不把只读快照视为切换默认的授权。命名profile需目标定义、工作区根及网络设置相容；要求不满足时明确失败，不静默升降档。见[config_persistence.rs](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L1140–1172及[agents_overview.rs](../../../../../codex/codex-rs/tui/src/app/agents_overview.rs) L752、987–1016。

CBA在本次调查后已明确自己的实现范围：通过`/permissions`主动选档成功更新独立进程临时默认，只用于新建；切换／恢复已有Thread不更新或应用该临时默认，退出进程清空，不写全局配置。已有Thread仍始终使用自己的模式，不复制Codex的冷恢复覆盖行为。CBA现行语义见[权限来源与范围](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)，本页的Codex源码调查不作为CBA现状说明。
