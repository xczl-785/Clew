# 当前状态

更新日期：2026-09-09。

## 当前阶段与唯一下一动作

当前位于 M2 的辅助切片：配置驱动与观测。用户已明确要求可通过编辑配置替换命令、Profile、ExecPolicy 等输入，并将纯测试内容移出运行入口；本切片已实现，等待使用复核。下一动作：编辑 config.local.toml，运行 `cargo run --offline`，观察移除写权限、禁止策略和审批配置变化的结果。字段说明见 [CONFIGURATION](CONFIGURATION.md)。

原执行方式选择、工具内部重试与 M3 真实观察继续暂停。本次不改变核心授权、恢复或持久规则语义，不将辅助功能验证视为学习者对后续控制面的验收。命令 Session 缓存与持久规则此前已提交于 a4f98b6，文档整理提交于 2c9e72e；配置切片随本次提交归档，使用复核仍待完成。

已完成背景答疑：Session 缓存与持久规则不同，保存规则不保存临时授权；组合命令不能继承前段的 Allow。前面五层、Session 生命周期、C3 严格缓存、局部恢复等理解证据继续有效，不重复索要表达。持久规则源码及尚未模拟的差异见 CODEX_PERSISTENT_RULES.md。

## 已实现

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

- 学习者新增方向：希望先整理 Codex 相关实际实现，再逐项纳入实践，让实验覆盖更完善；明确包含自动重试。此方向在暂停期间保留，当前调用方局部恢复不等于已复刻 Codex 工具内部重试；不要将首版简化当作永久非目标。
- 环境修复、执行方式选择与内部重试留待后续切片；资源/命令批准 Session 存储、持久操作规则均已实现。
- trace 可读性待补充：ArtifactChecked 当前只展示路径和比较状态，没有展示期望与实际内容。bad-artifact 的实际源文件仍是 complete，差异来自独立期望值，不能描述为该场景写入过程失败。
- 无真实 shell、图形界面、跨轮存活进程、操作系统路径语义或安全隔离；已有 TOML 场景与专用持久规则文件解析。
- 虚拟命令是操作序列，不是 Codex shell 命令的原样协议；脚本答复按结构相等匹配。
- 当前资源拒绝发生在该操作修改前，因此可按结构化下标从失败步骤继续；普通执行失败可能留下部分目标，不走此分支。真实 shell 的任意命令不能直接套用这个恢复算法。
- Codex 的正常、审批、沙箱拒绝三条完整源码/测试对照仍待完成，不能用实验通过替代。

## 来源与接手约束

共用推进流程见 [工作区 WORKFLOW.md](../../WORKFLOW.md)。已核对 CodebaseAgent 收束状态、Codex 学习 MAINTENANCE 与学习记录 0011。外部账本仍写工程未创建，本轮未修改外部仓库；当前工程事实以本文件为准。

已通过 CodeGraph 在 D:\Program\codex 定位 UnifiedExecError、ReviewDecision、ApprovalsReviewer、with_cached_approval、RequestPermissionsResponse；详细位置和差异在 DESIGN.md。源码静态阅读不等于执行 Codex 测试。Turn/Session/PersistentRule 是实验范围模型，不冒充所有 Codex 工具的统一协议。
