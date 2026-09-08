# 权限模拟场设计

五层职责和 Turn 方向来自学习者表达；首个运行切片已经实现，行为证据见 EXPERIMENTS，理解复核与后续范围见 STATUS。

## 已确认的方向

学习者确认本工程是可组合的模拟场：自行组合条件与动作，触发运行，通过 trace 体会权限、审批和受限执行链路。报告案例过于具体，不能据此限定系统结构。

场景提供输入，机制产生事件；trace 解释决策顺序，状态快照解释副作用。基础概念和既有案例理解已由 Codex 学习记录 0011 记录，不要求重新泛讲或从头复述。

## 首个切片：M0.1 请求到观测的职责设计

类型：控制面。范围是一条组合请求从输入到准入、执行、结果与 trace 的流转；先表达职责和调用顺序，不要求设计完整 M0—M3。

学习者已表达五层职责：Profile 规定文件和网络资源权限，ExecPolicy 判断命令，ApprovalPolicy 定义申请机制，Approval 处理具体答复及审批者，沙箱落实资源限制。Approval 和场景/trace 方案讲解后，用户已要求继续实现。

Agent 随后按以下三条路径进行轻量对抗审查：

- 正常：默认范围内操作如何更新状态并产生事件。
- 失败：执行被资源权限拒绝时，如何记录已完成操作与失败结果。
- 边界：禁止命令即使携带额外权限申请，也不能启动审批或执行。

完成标准：职责、事件产生位置、失败后状态与禁止事件明确；实现当前切片并给出确定性证据，再由学习者复核。运行验证已完成，尚不能替学习者声明理解复核通过。

## 五层职责审查与源码对照（2026-09-08）

五层作为职责划分可沿用，不表示每个动作必定依次经过五个独立模块。Profile 是配置输入，审批只在需要时发生。

- ExecPolicy 的 Allow 只通过命令规则，不授予无限资源权限；Forbidden 在审批前拦截。
- ApprovalPolicy 判断是否/如何进入审批，审批者由独立的 reviewer 配置决定。
- Approval 作为实验中的功能域，包括具体请求、答复和授权生效/复用语义，不能只等同于审批人或一个布尔值。
- 请求携带动作、资源请求、原因及关联身份；答复表达批准/拒绝及适用的授权范围。资源范围（能访问什么）与时效/复用范围（可用于哪些后续动作）分开。
- 编排器根据默认 Profile、具体批准和约束计算本次有效权限与执行方式，再交给沙箱落实。首版保留模拟限制并仅叠加获批权限，不永久修改默认 Profile。

当前 Codex 源码证据（本地只读，经 CodeGraph 定位）：

- `codex-rs/protocol/src/config_types.rs:183`：ApprovalsReviewer 有 User 和 AutoReview；本实验 ScriptedReviewer 模拟外部答复，不实现自动审查模型。
- `codex-rs/protocol/src/protocol.rs:4008`：ReviewDecision 区分 Approved、ApprovedForSession、ApprovedExecpolicyAmendment 等；并非所有审批请求都提供全部选项。
- `codex-rs/protocol/src/approvals.rs:336`：默认可用答复由请求上下文决定；附带 additional_permissions 的该默认分支仅提供 Approved/Abort。
- `codex-rs/core/src/tools/sandboxing.rs:70`：with_cached_approval 按工具传入的键检查 Session 批准，不能解释为整段聊天的所有动作一律放行。
- `codex-rs/protocol/src/request_permissions.rs:65`：专门的资源权限答复有 permissions 与 scope；scope 是 Turn/Session（第 12 行），Turn 不是一次工具调用。

实验 Turn/Session/PersistentRule 是教学模型，不能宣称是 Codex 所有审批接口共有的原样枚举。2026-09-08 用户明确将原契约的 Once 改为 Turn，以减少轮内重复申请；此决定覆盖外部实验文档的 Once 要求。首版采用 Turn 范围批准，不同时复制 Codex 的全部审批接口。

## Turn 生命周期与授权复用

以下方案已落实到首个同步运行切片，测试与 CLI 证据见 EXPERIMENTS：

- 场景显式定义 Session 和其内部 Turn；一个 Turn 可包含多个调用，不把每个调用或整个实验运行当作 Turn。
- TurnContext 持有本轮授权，轮结束后不再用于新调用；默认 Profile 和已产生的文件副作用保留。首版同步执行，不处理跨轮存活进程。
- 资源授权按获批读写范围与网络能力复用，同轮后续不同命令仍可使用这些资源权限。超出获批范围需要新的申请，不自动扩大授权。
- 命令审批与资源授权分别检查：资源已获批不跳过 ExecPolicy；Forbidden 始终拒绝。对 Prompt 命令的批准按 cwd 与完整 Operation 序列在本轮复用，不包括 CallId；此键表达虚拟命令的完整行为。
- 新 Turn 不复用旧 Turn 的命令批准或资源授权；Session 和 PersistentRule 留待后续切片。

## 场景输入、驱动与 trace 的职责方案

场景定义实验条件与外部刺激，不定义内部决策结果。首版用 Rust 数据构造场景，避免先设计配置解析器；同一运行核心供演示入口和自动测试使用。

场景包含：初始内存文件、默认 Profile、命令规则、ApprovalPolicy、按审批内容匹配的预设答复、Session/Turn/调用步骤，以及可选的操作级故障。每个调用包含结构化命令、工作目录、额外权限请求和模拟操作。实验命令显式表示虚拟操作序列，不执行真实 shell，不允许命令元数据与另一份隐藏操作列表脱节。

ScenarioRunner 创建实验上下文，按步骤开始/结束 Turn、提交调用和读取结果，不自动重跑整个动作。显式 RecoveryRule 可以在失败返回后按结果及产物检查走局部恢复分支。它不能修改权限检查结论或预先填好 trace。未匹配的审批答复明确报告剧本缺失，不静默批准。

Orchestrator 负责连接五层职责：检查命令 → 判断审批需要和复用 → 必要时请求答复 → 计算有效权限 → 启动模拟尝试 → 执行操作 → 返回结果。策略、审批和执行模块在事实发生处生成结构化事件。

TraceCollector 只按顺序收集事实，不能批准、执行或触发重试；CLI 格式化器与测试断言读取同一份结构化记录。测试预期单独保存在断言中，不传给运行核心决定结果。

每条事件记录递增序号、SessionId/TurnId/CallId，以及存在时的 ApprovalId/AttemptId/明确标记的模拟 ProcessId；同时记录事件类型、判断依据和必要状态变化。拒绝发生在模拟进程创建前时不得伪造 ProcessId。

观测至少包括命令规则命中、是否需要审批、授权命中/未命中的原因、具体批准、有效权限、每步操作结果和最终返回。Turn 开始/结束及授权失效也产生事件。运行报告提供前后文件快照或差异、残留授权与结果；trace 展示因果，快照展示副作用。

首版入口方案为 CLI 演示与 cargo test，共用 ScenarioRunner；先提供可组合的代码场景，JSON/TOML 入口和图形界面后续按实际需求增加。

静态对照要求：同轮范围内复用无需重复审批；下一轮失效；已有资源授权时 Forbidden 仍拒绝；超出授权范围不能因为同轮而放行；切换文本展示方式不改变执行结果；执行到一半失败时 trace 与文件快照都显示已完成部分。

静态场景审查：默认允许时无需审批；执行中资源拒绝不撤销先前操作；Forbidden 加额外权限申请不能触发审批或创建进程。五层方向未发现结构性冲突；若将 Session 当全局放行，或让沙箱仅使用原始 Profile 而忽略获批权限，会违背契约，以上职责补充用于排除这两种解释。当前为设计审查，未运行测试。

## 必须保持的约束

持久规则已实现：OperationRule 为 cwd + 单个完整 Operation + decision，按操作逐项匹配，未匹配使用 ExecPolicy.default，汇总取 Forbidden > Prompt > Allow。既有完整 Command 显式规则仍有效：它代替该请求的默认策略，并与匹配到的操作规则取严格结果。操作逐项检查发生在准入阶段，不是先执行 A 再决定 B。

ApprovePersistent 只可保存本次命令中实际出现、cwd 一致的非空 Allow 操作规则；它同时批准当前完整请求的 Turn 命令键，资源另选 Turn/Session 范围。RuleStore.save 成功后才更新运行态规则与授权；失败返回 RuleSaveFailed，无 Attempt。已有规则中的 Prompt/Forbidden 可加载并参与聚合，不能被追加 Allow 覆盖。FileRuleStore 只序列化规则，不保存资源或缓存，加载损坏文件返回配置错误。其内容格式是实验格式，不是 Codex prefix_rule 语法。真实 Codex 的沙箱选择差异见 CODEX_PERSISTENT_RULES.md，尚未实现。

命令 Session 扩展已实现：两级命令缓存均保存 CommandApprovalKey（完整 Command + 排序去重后的显式 requested）；资源申请变化，包括变为空申请，均形成不同键。ScriptedReviewer 的资源列表也按排序去重后匹配。`Approve` 分别指定 resource_scope/command_scope，`grant()` 将旧答复转换为同一内部处理形式。两类批准分别存储，有效资源权限仍只由 Profile 与资源授权合成。该定义更新此前仅按 cwd/操作匹配命令、剧本受资源列表顺序影响的首版描述。

Session 资源扩展已实现：SessionContext 在一次 run 内持有资源，内部 TurnContext 每轮重建。`effective` 统一合成默认 Profile、Session 资源和 Turn 资源，准入与恢复核验共用。ApproveTurn 维持旧语义；ApproveSessionResources 将资源存入 Session，但 Prompt 命令仍只批准本 Turn。Session 不是持久 Thread，新的 run 不恢复旧授权；文件通过 initial 单独传递。上述实现更新此前首版仅支持 Turn 的描述，具体来源与后续差异见 CODEX_AUTHORIZATION.md。

- 资源 PermissionProfile、命令 ExecPolicy、审批制度 ApprovalPolicy 与具体审批决定分别建模。
- Allow 仅通过命令规则；Never 不代表无限权限；Forbidden 在审批前拦截。
- 有效权限只合成默认范围和具体获批范围；Turn 不永久修改源 Profile。
- ToolCallId、ApprovalId、AttemptId 与 ProcessId 分别表达不同身份；Fake 进程身份明确标为模拟。
- 沙箱拒绝不回滚已完成的写入；提权重试是新尝试，不能视为原进程升级。
- 错误类别和工具调用是否返回分别记录。普通执行失败不能一律当作权限不足。
- 不自动整条重跑非幂等操作；先核验产物，再提出必要的新请求；重试必须有界。
- 授权复用与执行权限分开，缓存命中后仍落实执行边界。

## 实现映射与首版边界

- `ScenarioRunner::run` 每次创建一个独立模拟 Session，编号在报告内有效；按嵌套列表建立 TurnContext，其 resources/commands 独立拥有本轮授权。每轮结束直接丢弃上下文，文件表由整个运行持有。
- `admit` 用 Result 返回有效 Profile 或明确失败，拒绝不会进入 execute。`execute_operation` 每步检查读写/网络权限，发生错误立即返回并保留之前的内存修改。
- Command 用 cwd + Operation 列表作为完整命令键。操作包含实际路径和内容，改动任何操作或 cwd 会改变 Prompt 批准匹配；不另造 program/arguments 与隐藏操作两套输入。
- ScriptedReviewer 按 Command 与 requested Profile 的结构相等匹配首条规则，规则可重复使用；多个规则需避免相同键。Profile 列表输入的顺序影响剧本匹配（不影响实际资源包含判断）。未命中为 ReviewerMissing；不是拒绝答复，也不会默认批准。
- `AuthorizationChecked.resources_covered` 检查的是显式申请是否已被权限覆盖，不预测全部操作；空申请自然被覆盖。运行中仍可能 SandboxDenied，具体有效权限见 EffectivePermissions。
- TraceCollector 保存 Vec<Event>，无决策权；CLI 与测试共用 RunReport。每次调用的前后 Files 克隆是观察快照，不是沙箱回滚机制。
- PartialWrite 注入表示写入指定字节数后报错，不模拟完整磁盘容量；BeforeOperation 是普通执行故障。批准拒绝、缺失答复、非法授权、策略拒绝、创建失败、资源拒绝和普通失败分别输出。
- 首个切片仅执行显式调用列表；后续已增加本文件下述的调用方局部恢复规则。通用自动重试、持久存储、跨轮存活进程与真实 OS 隔离仍未实现。

## 运行后的理解复核

Attempt 表示一次具体执行尝试，不等于进程，也不表示预演。原型在准入通过后创建 Attempt，创建模拟进程失败时已有 Attempt 但无模拟 Process。审批拒绝或 Forbidden 则没有进入 Attempt。

`resources_covered` 是 admit 对每个调用实时计算的结果，不是场景输入：`effective.covers(&call.requested)`。场景只设定请求的权限；C3 未请求额外权限，所以空请求被覆盖。不能据此推断执行动作一定有权限。该字段尚未改名；之前提到的 additional_permission_approval_needed 只是解释性建议。

2026-09-08 补充 Codex 源码对照：`core/src/tools/orchestrator.rs:125` 在首个尝试前处理审批要求，Forbidden 直接返回；第 317 行起处理沙箱拒绝，第 352 行起按工具与审批模式限制内部升级重试，第 462 行创建新的 retry_attempt。OnRequest/Never 的普通无沙箱重试路径通常返回拒绝，存在受条件限制的网络审批例外。不能将其概括为所有失败均由工具自动申请。模型可提前通过显式权限请求进入审批，也可收到失败后再提出带申请的新调用；实验没有模型；当前已实现配置驱动的调用方局部恢复，尚未实现 Codex 工具内部自动重试。

1. Profile、ExecPolicy、ApprovalPolicy、ApprovalRequest/Decision 各自决定什么？
2. ExecutionMode 与 GrantScope 有什么区别？Turn 的作用范围如何限定？
3. 策略拒绝、审批拒绝、创建失败、沙箱拒绝、普通执行失败与成功，分别可能具有哪些身份和副作用？
4. 组合操作部分完成后失败，恢复前需要什么证据？新请求包含哪些操作与权限？报告案例只是其中一个验收实例。

先通过 Turn 演示解释轮内复用、轮外失效和文件保留，再进入下一切片；无需重新复述已经表达过的全部五层。

## 当前切片：失败返回后的局部恢复

学习者已表达：结合失败原因、失败步骤进行程度、文件是否存在/可读以及内容或哈希完整性判断恢复；权限不足可申请权限，外部环境故障则应处理环境，提权无效。已据此实现有界局部恢复，运行证据见 EXPERIMENTS；前两个场景的比较结果与停止原因已完成答疑，学习者反馈理解并要求提交，具体复核范围见 STATUS。

场景保持通用：一个调用的前部操作已完成，后部操作被资源权限拒绝；调用方收到失败和产物证据。恢复应由调用方根据结果与产物作决定，再提交经过正常准入的新请求，不由 executor 或 trace 私自重跑。

审查补充：产物检查说明状态，不单独证明错误原因；先根据结构化执行错误分类。无法读取的产物不是已通过校验，实验观察者能看到完整快照也不授予模拟调用方读取权限。

已采用的审查对照：资源不足且源产物完整；源产物存在但内容不完整；普通磁盘故障不能靠提权解决；恢复再次被拒绝不得无限循环。测试同时检查新 Call/Attempt、仅必要操作执行、此前非幂等操作次数不增加、恢复依据进入 trace。

### 实现与局部恢复边界

- Scenario.recovery 的 RecoveryRule 与原 Command 精确匹配，包含至少一项 ArtifactCheck、额外权限请求、原因及新调用的故障注入；重复命令的恢复规则和非法路径属于场景配置错误。
- execute 直接返回失败操作下标，记录于 CallReport.failed_operation；恢复控制器读取结果，不从 trace 反推控制状态。执行器不自行选择恢复策略。
- 当前 SandboxDenied 在逐操作权限检查时返回，被拒绝的操作还没修改状态，之前操作可能已生效。调用方只在此明确条件下从失败下标截取剩余操作生成新 Call。普通执行失败可能留下部分目标，不使用此算法。
- recovery::evaluate 先检查错误分类，再以本轮有效权限核验产物；用独立提供的预期字节作完整比较，无需哈希依赖。可显式检查目标缺失或已知内容以限制覆盖；没有声明目标检查时，不声称已经核验目标。
- ArtifactCheck 区分 Matched、Missing、ContentMismatch、UnexpectedFile、Unreadable；检查失败不会申请权限或执行后续动作。普通失败返回 NotResourceDenial，由后续环境修复切片处理，不自动修复环境。
- 成功生成的新 Call 带 recovery_of，重新经过 ExecPolicy、ApprovalPolicy、审批与有效权限计算。每个显式调用最多一个后续调用；规则不递归用于生成的调用。恢复失败记录 limit_reached 并结束该分支，已安排的其他显式调用不受此影响。
- 条件观察和新请求在同一个同步 Turn 内完成，不包含 TOCTOU、并发修改或真实脚本任意副作用的安全保证。此实现不是 Codex 内部自动重试的复刻；后者仍按已记录扩展方向单独核对。

## 后续扩展方向：整理 Codex 实现并逐项实践

学习者补充希望将实验做得更完善：先整理 Codex 与权限、审批、沙箱和恢复有关的实际实现，再将适合的行为逐项纳入实验，不将长期范围限定为少数关键机制。自动重试是明确提出的扩展项。

本次仅记录方向，不代表立即扩展代码，也不表示已确定自动重试的具体策略。开展相关切片时，先用当前源码和测试核对触发条件、审批约束、Call/Attempt 关系、重试上限与副作用处理，再设计可组合的实验对照。区分工具内部重试与结果返回调用方后的新请求，不能把一种路径当作所有工具的通用行为。

扩展目标不改变既有边界：Fake 不冒充真实隔离，不默认重跑有副作用的整条请求，不自行实现操作系统安全沙箱。当前切片及接续动作以 STATUS.md 为准，不因记录扩展方向而直接实现全部后续机制。
