# 当前状态

更新日期：2026-09-08。

## 当前阶段与唯一下一动作

失败返回后的产物核验与局部恢复切片已实现并验证，学习者已明确恢复判断逻辑，并在前两个场景答疑后反馈“了解清楚了”、要求提交。下一动作：整理 Codex 授权复用的源码与测试对照，明确资源授权和命令批准各自的作用域、匹配条件、存储位置及失效时机，再形成 Session 切片设计。PersistentRule 和工具内部自动重试随后分别推进，不一次实现全部机制。

本轮复核：学习者已表达结合错误类别、操作进行程度和产物存在性/可读性/完整性决定恢复，权限问题可申请权限，环境故障不能靠提权解决。已解释 Matched 与 ContentMismatch 的具体比较条件，以及 ArtifactCheckFailed 是停止恢复的概括原因。第三个 recovery-disk-full 场景尚未由学习者亲自运行，已有 Agent 运行及自动测试证据；不宣称学习者已运行全部场景，也不重复索要已表达的判断逻辑。

用户已表达五层职责、指定 Turn 代替 Once，并认可场景输入/trace 方案后要求继续；不要重复索要这些设计表达。测试通过不代表学习者理解复核已完成。

理解复核证据：学习者正确判断 Forbidden 不产生 Attempt/模拟 Process；后续疑问已讲解并得到“了解了”的反馈。已完成运行与答疑，不再次要求同一个 Forbidden 判断题，也不宣称其已独立复述全部未测主题。

## 已实现

- 独立 Rust crate，无第三方依赖；CLI 与测试共用 ScenarioRunner。
- 场景定义初始文件、Profile、命令规则、审批制度、预设答复、显式 Turn/Call 和故障。
- 轮内资源授权与完整命令批准分开复用，轮末失效；默认 Profile 和已写文件不被清除。
- 逐操作模拟读、写、追加、复制、网络；结构化事件及 Call/Approval/Attempt/模拟 Process 身份；每次调用前后快照。
- 区分策略拒绝、审批禁用/拒绝、剧本缺失、非法授权、参数错误、创建失败、资源拒绝、普通失败。
- 场景可配置 RecoveryRule：调用结果返回后按错误类别和当前权限核验产物，只在资源拒绝且检查通过时提出局部继续请求。
- 新请求从失败操作开始，保留 cwd，带 recovery_of，重新走完整准入；每个显式调用最多一次恢复，不递归重试，不重复已完成操作。
- 文件完整性使用独立期望字节比较；不可读、缺失、内容不符或不满足缺失约束均停止。观察快照不作为模拟调用方的越权读取入口。

## 验证证据

- `cargo test --offline`：26 个集成测试通过（15 个原测试 + 11 个恢复测试）。首条恢复测试先确认旧实现只产生一个 Call 而失败，再实现并通过。
- `cargo clippy --offline --all-targets -- -D warnings`：通过；已执行 cargo fmt。
- 五个 CLI 场景实际运行，证据在 [EXPERIMENTS.md](EXPERIMENTS.md) 及其 evidence 链接；旧 trace 随新的关联字段同步更新。
- 真实沙箱观察：未开始。当前证据全部是模拟事件与内存文件。

## 实现阅读入口

从 README 的运行命令开始；组合输入见 src/scenarios.rs，数据与权限见 src/model.rs，驱动/准入/执行见 src/runtime.rs，调用方恢复判断见 src/recovery.rs。设计映射与简化边界见 DESIGN.md，测试证据见 EXPERIMENTS.md。

## 后续范围与已知限制

- 学习者新增方向：希望先整理 Codex 相关实际实现，再逐项纳入实践，让实验覆盖更完善；明确包含自动重试。此方向仍有效，当前调用方局部恢复不等于已复刻 Codex 工具内部重试。详细意图见 DESIGN.md 的后续扩展方向；不要将首版简化当作永久非目标。
- 环境修复、通用有界重试、Session/PersistentRule 留待后续切片。
- trace 可读性待补充：ArtifactChecked 当前只展示路径和比较状态，没有展示期望与实际内容。bad-artifact 的实际源文件仍是 complete，差异来自独立期望值，不能描述为该场景写入过程失败。
- 无真实 shell、配置文件解析、图形界面、跨轮存活进程、操作系统路径语义或安全隔离。
- 虚拟命令是操作序列，不是 Codex shell 命令的原样协议；脚本答复按结构相等匹配。
- 当前资源拒绝发生在该操作修改前，因此可按结构化下标从失败步骤继续；普通执行失败可能留下部分目标，不走此分支。真实 shell 的任意命令不能直接套用这个恢复算法。
- Codex 的正常、审批、沙箱拒绝三条完整源码/测试对照仍待完成，不能用实验通过替代。

## 来源与接手约束

共用推进流程见 [工作区 WORKFLOW.md](../../WORKFLOW.md)。已核对 CodebaseAgent 收束状态、Codex 学习 MAINTENANCE 与学习记录 0011。外部账本仍写工程未创建，本轮未修改外部仓库；当前工程事实以本文件为准。

已通过 CodeGraph 在 D:\Program\codex 定位 UnifiedExecError、ReviewDecision、ApprovalsReviewer、with_cached_approval、RequestPermissionsResponse；详细位置和差异在 DESIGN.md。源码静态阅读不等于执行 Codex 测试。Turn/Session/PersistentRule 是实验范围模型，不冒充所有 Codex 工具的统一协议。
