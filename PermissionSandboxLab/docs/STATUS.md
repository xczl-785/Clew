# 当前状态

更新日期：2026-09-11。

## 当前阶段与唯一下一动作

当前位于 M2：不可覆盖资源禁令与有界内部资源审批重试已实现，等待关键分支理解复核。用户已确认资源禁令、内部最多重试一次，以及第二次失败返回具体错误、权限和副作用证据。下一动作：结合 configs/internal-retry.toml 的 C1/A1/A2 记录，复核内部重试与新 Call 局部恢复的区别，再决定是否开展模拟绕过执行方式的后续切片。配置使用复核已按用户要求跳过，不恢复该门槛。配置切片此前提交于 9d75cc1，本切片随本次提交归档；用户要求提交并推送后继续，关键分支复核不因提交自动视为完成。

本次内部重试采用显式资源申请并保留受限执行，不等同于 Codex 无沙箱重试，也不从普通 Allow 推导绕过。M3 真实观察仍未开始。源码对照见 [CODEX_EXECUTION_RETRY](CODEX_EXECUTION_RETRY.md)。

已完成背景答疑：Session 缓存与持久规则不同，保存规则不保存临时授权；组合命令不能继承前段的 Allow。前面五层、Session 生命周期、C3 严格缓存、局部恢复等理解证据继续有效，不重复索要表达。持久规则源码及尚未模拟的差异见 CODEX_PERSISTENT_RULES.md。

## 2026-09-10 控制面理解记录

- 学习者 A：未申请额外权限时按默认限制尝试，越界操作会被沙箱拒绝；提出疑问：何时执行前申请，何时失败后申请，以及模型与工具内部重试分别怎样触发。
- 学习者 B：批准 /archive 后，允许访问默认 /workspace 与新增 /archive 的授权范围，仍需要资源访问权限检查，不能推导其他资源也获准。
- 学习者 C：不能撤销所有资源检查；如果某种执行方式无法保留不可覆盖的禁令，应拒绝采用该方式。Agent 补充：在执行前判断，保留受限执行可作为可行路径；若请求必须绕过而约束禁止，则拒绝请求。
- 已讲解：执行前的显式资源申请和命令 Prompt 都可能触发审批；没有申请时，当前模拟器不会自动推断并补齐资源。SandboxDenied 结束当前尝试，不是暂停原进程等待原地升级。
- 已讲解两条后续链：工具内部在最终返回前可创建同一 Call 下的新 Attempt；调用方收到结果后可创建新 Call。当前仅实现后者的确定性局部恢复，需核验产物并截取剩余操作。
- 已讲解：资源拒绝只构成失败分类证据，不自动授权升级；还要判断审批制度、工具能力、不可绕过约束和已有副作用。普通失败、策略禁止不能统一走提权重试。
- 用户表示继续并要求记录。A/B/C 表达保留为理解证据；内部重试的具体触发组合、次数与副作用处理仍需通过新场景表达，不把“继续”记录成这些规则已经设计完成。
- 实现准备核对：当前 Call 仅表达 requested Profile，审批答复仅授予资源和命令批准；尚无独立绕过申请、绕过批准或不可覆盖资源禁令。不得从普通 Approve 或最终 Allow 擅自推导绕过执行，也不把提议的三种方式误写为已经实现。

- 单步 Copy 续答：学习者认为首次 SandboxDenied 表示有效资源组合未通过，并追问高危系统目录是否需要额外风险判断。批准后工具自行创建新的 Attempt；审批拒绝则结束并返回 Agent；第二次失败需结合具体错误与文件状态分析，不假定权限批准就保证成功。
- Agent 澄清与建议：SandboxDenied 只说明该次访问被限制，不证明扩大权限适当；不可覆盖资源禁令应独立于正向 Profile 合并，命令 Forbidden 仍在审批前拦截。审批制度决定能否询问，审批者结合动作、目标、用户授权及副作用决定是否批准。当前 Profile/ScriptedReviewer 不具备自动识别高危目录的能力。
- 用户随后明确确认不可覆盖资源禁令与内部最多一次重试。2026-09-11 实现时采用：只重跑尚无已完成副作用的原命令；已完成写入、追加、复制或网络操作则停止内部重试。显式配置内部重试的调用不自动串联局部恢复，第二次失败交还调用方，避免隐含第三次尝试。

## 已实现

- ResourceDenials 独立声明禁止读取、写入和网络；规范虚拟路径按目录边界匹配，整条结构化命令在审批前检查，命中返回 ResourceForbidden。正向 Profile、临时授权和持久 Allow 不覆盖禁令；调用方产物核验同样遵守禁读。
- Call.internal_retry 显式提供下一次申请、原因及可选故障。仅首次 SandboxDenied、无已完成副作用且 OnRequest 时进入新的审批；批准后同一 Call 下重新执行原命令，最多两个 Attempt。拒绝、缺答复、第二次失败分别返回实际结果。
- CallReport.attempts 保存每次尝试的身份、DefaultRestricted/GrantedRestricted 模式、实际权限、错误、失败操作及前后文件。模式按有效权限是否超出默认范围计算，Session/Turn 授权均计入；CLI 展示这些证据。
- SessionContext 持有跨轮资源授权，TurnContext 保留轮内授权与命令批准。ApproveSessionResources 不延长命令批准；有效权限合成默认、Session 和 Turn 资源。恢复核验与新调用使用同一合成逻辑。
- 命令批准支持独立 Turn/Session 时效，匹配完整 Command 与规范化显式资源申请；持久操作规则支持保存与新 Session 重载，保存成功才更新运行态，不持久化临时资源授权。
- 新 run 不继承旧授权；文件可以通过 initial 显式传递。SessionStarted/Ended、SessionResourcesStored 与 ResourceAuthority 已进入 trace；T0 表示 Session 级事件。

- 独立 Rust crate，新增 Serde 与 TOML 解析依赖；CLI 与测试共用 ScenarioRunner。
- 场景定义初始文件、Profile、命令规则、审批制度、预设答复、显式 Turn/Call 和故障。
- 轮内资源授权与完整命令批准分开复用，轮末失效；默认 Profile 和已写文件不被清除。
- 逐操作模拟读、写、追加、复制、网络；结构化事件及 Call/Approval/Attempt/模拟 Process 身份；每次调用前后快照。
- 区分策略拒绝、审批禁用/拒绝、剧本缺失、非法授权、参数错误、创建失败、资源拒绝、普通失败。
- 场景可配置 RecoveryRule：调用结果返回后按错误类别和当前权限核验产物，只在资源拒绝且检查通过时提出局部继续请求。
- 新请求从失败操作开始，保留 cwd，带 recovery_of，重新走完整准入；每个显式调用最多一次恢复，不递归重试，不重复已完成操作。
- 文件完整性使用独立期望字节比较；不可读、缺失、内容不符或不满足缺失约束均停止。观察快照不作为模拟调用方的越权读取入口。

## 验证证据

- 2026-09-11 新增 tests/execution_retry.rs 的 10 项测试，连同原 52 项共 62 项通过；cargo fmt 与全目标 Clippy 通过。覆盖硬性禁令、同 Call 新 Attempt、审批拒绝/缺失、部分批准后的再次拒绝、第二次磁盘满、Never/普通失败、非幂等前缀停止、路径边界、配置校验与产物禁读。首条测试在旧配置解析器上因不认识 denied 失败，接入后通过。实际 CLI 证据见 [internal-retry.txt](evidence/internal-retry.txt)。
- 2026-09-09 通过 CodeGraph 重新定位 Codex 编排与 sandboxing，并静态核对首次模式选择、内部第二次尝试及相关测试。确认内部重试复用原请求和 Call 上下文，工具/审批制度有差异；未运行 Codex 测试。外部 MAINTENANCE 仍为旧进度，当前推进以本工程为准。
- 2026-09-09 提交前重新运行 `cargo test --offline`，52 个集成测试全部通过；已执行 `cargo fmt`，全目标 Clippy 通过。
- 配置切片：52 个集成测试通过，包含原 45 项、迁移后的六组 Copy 对照（1 项）及 6 项配置/CLI 测试；fmt 与全目标 Clippy 通过。原九个演示与配置输入在显式化旧审批简写后，事件、结果、文件字节一致。
- --init 创建带中文注释的配置且不覆盖已有文件；--check 仅校验；每次运行重新加载。命令规则、审批、轮次、故障、恢复和规则存储均可配置，纯测试构造移到 tests/support。

以下为前序切片证据，原 trace 未改写：

- `cargo test --offline`：45 个集成测试通过（15 个基础 + 11 个恢复 + 6 个资源 Session + 6 个命令 Session + 7 个持久规则）。Session 首条测试在仍按 Turn 存储时因 T2 返回 SandboxDenied 而失败，实现跨轮存储后通过；事件顺序断言同步增加 Session 与权限来源事件。
- `cargo clippy --offline --all-targets -- -D warnings`：通过；已执行 cargo fmt。
- 前次文档治理重新运行全部 45 个集成测试和 Clippy，均通过；自定义 Copy 示例六组断言通过，覆盖成功、资源拒绝、批准、缺少答复、Never 和 Forbidden。六组示例不计入 45 个集成测试。
- 九个 CLI 场景实际运行，证据在 [EXPERIMENTS.md](EXPERIMENTS.md) 及其 evidence 链接；旧 trace 随新事件同步更新。新 Session 的失效通过保留 final_files、复用同一 Runner 实例的自动测试验证。
- 真实沙箱观察：未开始。当前证据全部是模拟事件与内存文件。

## 实现阅读入口

从 README 的运行命令开始；组合输入见 configs 与 docs/CONFIGURATION.md，配置转换见 src/config.rs，数据与权限见 src/model.rs，驱动/准入/执行见 src/runtime.rs，调用方恢复判断见 src/recovery.rs。设计映射与简化边界见 DESIGN.md，测试证据见 EXPERIMENTS.md。

## 后续范围与已知限制

- 学习者方向：先整理 Codex 相关实际实现，再逐项纳入实践，明确包含自动重试；现已恢复推进。当前调用方局部恢复不等于已复刻 Codex 工具内部重试；不要将首版简化当作永久非目标。
- 已实现保留沙箱的资源审批内部重试；模拟绕过沙箱、规则驱动模式切换、环境修复仍留待后续。硬性禁令来自显式配置，不自动识别真实系统目录，不解析 Windows 路径。
- trace 可读性待补充：ArtifactChecked 当前只展示路径和比较状态，没有展示期望与实际内容。bad-artifact 的实际源文件仍是 complete，差异来自独立期望值，不能描述为该场景写入过程失败。
- 无真实 shell、图形界面、跨轮存活进程、操作系统路径语义或安全隔离；已有 TOML 场景与专用持久规则文件解析。
- 虚拟命令是操作序列，不是 Codex shell 命令的原样协议；脚本答复按结构相等匹配。
- 当前资源拒绝发生在该操作修改前，因此可按结构化下标从失败步骤继续；普通执行失败可能留下部分目标，不走此分支。真实 shell 的任意命令不能直接套用这个恢复算法。
- Codex 的正常、审批、沙箱拒绝三条完整源码/测试对照仍待完成，不能用实验通过替代。

## 来源与接手约束

共用推进流程见 [工作区 WORKFLOW.md](../../WORKFLOW.md)。已核对 CodebaseAgent 收束状态、Codex 学习 MAINTENANCE 与学习记录 0011。外部账本仍写工程未创建，本轮未修改外部仓库；当前工程事实以本文件为准。

已通过 CodeGraph 在 D:\Program\codex 定位 UnifiedExecError、ReviewDecision、ApprovalsReviewer、with_cached_approval、RequestPermissionsResponse；详细位置和差异在 DESIGN.md。源码静态阅读不等于执行 Codex 测试。Turn/Session/PersistentRule 是实验范围模型，不冒充所有 Codex 工具的统一协议。
