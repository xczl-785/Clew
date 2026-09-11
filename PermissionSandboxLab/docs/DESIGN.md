# 当前运行模型

本文依据已确认的实验语义和当前源码说明实际行为，不记录下一切片。工作状态见 [STATUS](STATUS.md)，证据见 [EXPERIMENTS](EXPERIMENTS.md)。早期设计、提案与答疑保留在 [历史入口](history/README.md)，不作为当前运行说明。

结果未知：Fault::LostResult 在指定操作实际成功后隐藏完成结果，返回 ExecutionUnknown，保留已发生的状态并停止后续操作。它不触发内部权限重试或自动局部续跑；调用者需要自行核验后决定。失败操作下标在此表示结果丢失的位置，不证明该操作没有执行。观察快照与执行控制证据分离；当前模拟不含后台进程继续运行。

## 配置入口

CLI 读取 UTF-8 TOML，加载层检查字段、路径、引用和范围，将命名命令展开成已有 Scenario。默认 Profile、ExecPolicy.default 与 ApprovalPolicy 必须显式配置；未知字段不静默忽略。--init 只创建新配置，--check 只校验，不启动运行器或规则存储。配置语法见 [CONFIGURATION](CONFIGURATION.md)。固定演示位于 configs，历史测试构造函数位于 tests/support，不再从运行库导出。

配置中的故障/规则步骤从 1 开始，转换后沿用核心的 0 起始下标。配置层拒绝重复审批键和越权答复等配置错误；直接调用运行库的测试仍可构造非法答复以验证核心防御。恢复故障指向未来剩余序列，其最终适用性由运行器校验。

## 场景、运行器和观察

```mermaid
flowchart TD
    A[Scenario：条件与动作] --> B[ScenarioRunner：建立 Session 与 Turn]
    B --> C[接收 Call 并校验输入]
    C --> D[ExecPolicy 与持久操作规则]
    D --> E[检查动作批准与资源授权]
    E --> F[必要时审批及保存批准]
    F --> G[合成有效权限并创建 Attempt]
    G --> H[创建模拟进程并逐操作执行]
    H --> R{符合内部重试门槛且尚未重试?}
    R -->|是：同 Call 新审批| E
    R -->|否| I[返回结果和前后文件快照]
    I --> J[可选恢复：错误分类与产物检查]
    J -->|满足条件，最多一次| C
```

任一准入拒绝不创建新的 Attempt；内部重试审批拒绝时第一次 Attempt 的证据仍保留。恢复 Call 不再次递归派发恢复规则。trace 在事实发生处记录，既不批准也不决定重试。

| 对象 | 责任及源码 |
| --- | --- |
| Scenario / Call / Profile | [model.rs](../src/model.rs)：描述条件、动作、显式申请和故障 |
| ScenarioRunner | [runtime.rs](../src/runtime.rs)：轮次、准入、审批、逐操作执行、结果 |
| 调用方恢复 | [recovery.rs](../src/recovery.rs)：结果返回后核验，再生成新 Call |
| RuleStore | [rule_store.rs](../src/rule_store.rs)：只加载/保存持久操作规则 |
| CLI / 测试 | 都调用同一个 ScenarioRunner；不各自实现另一套权限判定 |

运行器不读取 scenario.name 来决定权限结果。输入不包含“整条请求预期成功”等结果字段。审批答复和故障是模拟外部输入，测试期望在运行后的断言中。

## 五层职责

| 职责 | 当前模型 |
| --- | --- |
| Profile | 正向读取目录、写入目录、网络开关；可写同时可读 |
| ExecPolicy | 完整 Command 规则或默认 Allow/Prompt/Forbidden；持久操作规则参与准入 |
| ApprovalPolicy | OnRequest：缺少批准时询问；Never：缺少批准时拒绝，不等于无限权限 |
| Approval | ReviewRule 模拟外部答复；分别存储命令批准和资源授权及其时效 |
| 模拟沙箱 | 按本次有效 Profile 逐操作检查读、写、网络边界 |

五层是职责划分，不是五个必经独立模块。Profile 是配置输入；已有足够批准时不经过审批。

## 三种匹配不要混淆

| 检查 | 匹配对象 | 不包含什么 |
| --- | --- | --- |
| ExecPolicy 完整命令规则 | cwd + 完整 Operation 列表 | 显式资源申请 |
| Turn/Session 命令批准缓存 | 完整 Command + 排序去重后的显式 requested Profile | CallId、原因、故障注入 |
| 持久 OperationRule | cwd + 单个完整 Operation，包含路径与写入字节 | Session 资源授权、shell 参数前缀 |

资源授权按目录包含关系与网络开关覆盖判断，不按命令键匹配。Profile 的排序去重只消除列表顺序与重复项，不是任意语义等价化简。

命令规则为 Forbidden 时直接返回 PolicyDenied，普通审批与旧缓存都不能覆盖它。持久规则存在时逐操作计算：完整命令的显式规则替代默认判定，与该操作命中的规则取最严格值；两者均无时用默认策略。组合再取 Forbidden > Prompt > Allow。准入完成前不会先执行其中获准的操作。

## 审批与有效权限

准入阶段计算：

```text
已有有效资源 = 默认 Profile + Session 资源授权 + 当前 Turn 资源授权
command_covered = ExecPolicy Allow，或当前完整审批键命中 Turn/Session 缓存
resources_covered = 已有有效资源覆盖本次显式 requested
```

`command_covered` 表示动作批准覆盖，不表示命令本身改变或被禁用。`resources_covered` 不预测整条命令实际会访问哪里；空申请自然被覆盖，执行时仍可能 SandboxDenied。

需要询问时，ReviewRule 按完整命令和规范化 requested 匹配第一条答复。缺少匹配答复返回 ReviewerMissing；拒绝返回 ApprovalDenied。相同匹配键不要配置相互矛盾的答复，当前没有交互审批 UI。

| 答复 | 资源授权时效 | 当前 Prompt 命令批准时效 |
| --- | --- | --- |
| ApproveTurn | Turn | Turn |
| ApproveSessionResources | Session | Turn |
| Approve | resource_scope 指定 | command_scope 指定 |
| ApprovePersistent | resource_scope 指定 | 当前完整请求为 Turn，同时保存明确的操作规则 |

资源批准不能超出申请；部分批准允许继续，但执行只使用实际获批范围。命令批准不会补齐资源。存储成功后有效资源统一合成，再进入执行。

## 生命周期和副作用

每次 run 新建独立运行态 Session，内部 Turn 按输入列表划分。SessionContext 拥有跨轮资源、命令缓存与本次加载的规则；TurnContext 拥有轮内资源与命令缓存。换轮丢弃轮内批准，新 run 不继承任何临时授权。文件可由调用方把上次 final_files 传为下次 initial 单独保留。

Call 在准入前建立；Attempt 在准入通过后建立；创建模拟进程失败时有 Attempt、没有模拟 Process。执行资源拒绝发生在该操作修改前，之前操作仍保留。普通写入故障可能留下部分目标，不自动回滚。

S/T/C 身份只在一份报告内有效；不同 run 的 S1 不代表同一个 Session。T0 用于 Session 级事件。核心事件包括 PolicyEvaluated、CommandAuthorizationChecked、ResourceAuthority、ApprovalDecided、EffectivePermissions、操作结果和最终返回。

## 调用方局部恢复

显式设置 Call.internal_retry 的调用不自动派发 RecoveryRule，避免内部失败后隐含追加第三次尝试；其余调用继续使用本节算法。

显式配置 RecoveryRule 才评估恢复。原 Call 返回 SandboxDenied 且有失败下标时，在当前有效读取权限内核验声明的产物：Some(bytes) 要求内容完全相同，None 要求路径不存在。

全部核验通过后，从失败操作开始截取剩余列表，提交带 recovery_of 的新 Call，重新经过完整准入。每个显式 Call 最多生成一次恢复调用。缺失、不可读、内容不符、普通错误或再次失败均停止该恢复分支；其余显式安排的 Call 仍会运行。

ArtifactCheck.expected 是调用方的独立完整性要求，不是预先指定核验结果。没有声明的产物不视为已检查。该算法依赖模拟器明确的操作边界，不是任意 shell 的安全恢复算法。

## 持久规则

ApprovePersistent 只能保存本次命令中确实出现、cwd 相同的非空 Allow 操作规则。先验证，再 RuleStore.save；成功后更新内存规则和批准，失败返回 RuleSaveFailed，无 Attempt。加载的 Prompt/Forbidden 规则仍可参与严格判定。

普通 run 使用临时 MemoryRuleStore；跨 run 持久复用需显式传入存储。FileRuleStore 只序列化规则，格式为版本头加十六进制字段；不是 Codex `.rules` 语法。文件不存在按空规则处理，损坏内容明确报错。保存采用同目录临时文件写完后替换，按单写入者使用，不提供并发更新锁。

CLI 根据 rule_store 使用本工程 `.lab/` 下的指定 .rules 文件；缺省使用内存存储，允许配置本次初始操作规则。磁盘存储与非空初始规则互斥，避免来源歧义。存储宿主 I/O 与内存命令操作分开。

## 范围和 Codex 差异

支持 Read、Write、Append、Copy、Network 的结构化组合。虚拟路径是区分大小写的规范绝对路径，无符号链接、ACL 或 Windows 路径语义。独立 denied 可禁止正向范围内的子目录，具体规则见下节；不代表复刻 Codex 的全部权限表达。Network 只返回模拟文本。

已支持 TOML 场景输入与专用持久规则格式；没有任意 shell/程序执行、动态分析命令并自动申请、跨轮进程或真实安全隔离。

实验中的 Allow 不改变模拟资源边界；当前 Codex 某些显式规则会影响执行方式，详见 [持久规则对照](CODEX_PERSISTENT_RULES.md)。本实验有调用方局部恢复及下述受限内部重试。完整 Codex 协议、环境隔离与源码测试覆盖并未复制。

## 不可覆盖资源禁令与内部重试

Scenario.denied 独立于正向 Profile，声明禁止读目录、写目录和网络。读取禁令不自动禁止写入，写入禁令不自动禁止读取；需同时禁止时同时填写。Copy 检查源读取和目标写入。命令策略 Forbidden 优先返回；否则在审批前扫描整条结构化命令，命中禁令返回 ResourceForbidden，无任何执行副作用。禁令不是识别高危目录的分类器，路径仍是规范虚拟路径。

普通和追加权限执行都保留禁令；授权可以覆盖较宽的正向范围，但不能消除其中的禁止区域。调用方恢复的产物读取同样检查禁令；报告快照仅供实验观察，不是模拟调用方读取权限。

Call.internal_retry 缺省禁用。显式配置代表允许工具按给定范围发起一次内部资源审批，不代表已批准。首次结果为 SandboxDenied 且失败前只有 Read 操作完成、审批制度为 OnRequest 时，清除旧 Attempt/Process/Approval 身份，记录 InternalRetryRequested，以同一 Call 重新准入并要求审批。缺答复、拒绝或非法批准均不产生第二个 Attempt。

批准后合成实际权限，重新执行完整原命令；第二次故障可独立注入。最多两个 Attempt，无论第二次错误类别为何均不递归。首次已完成 Write/Append/Copy/Network 时不自动重跑，即使写入相同字节，也不能靠前后快照相等判断无副作用。

CallReport.attempts 保留每次错误、失败位置、权限与前后状态；ResultReturned 在整次 Call 结束时只记录一次。执行模式 DefaultRestricted 表示有效权限未超出默认范围，GrantedRestricted 表示有效权限因授权增加。两者均落实资源检查；没有实现模拟无沙箱模式。
