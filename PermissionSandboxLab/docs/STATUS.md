# 当前状态

更新日期：2026-09-08。

## 当前阶段与唯一下一动作

首个 Turn 可运行切片已实现并验证，学习者已运行并在 Attempt、显式申请检查和真实申请路径讲解后反馈“了解了”，要求提交并继续。当前进入下一条控制面切片：失败返回后的产物核验与局部恢复设计。先沿用已学的“不整条重跑、核验产物后只重试必要操作”原则，明确恢复判断由谁负责、检查失败怎样结束，再实现当前切片；不批量扩展 Session/PersistentRule 或真实沙箱。

用户已表达五层职责、指定 Turn 代替 Once，并认可场景输入/trace 方案后要求继续；不要重复索要这些设计表达。测试通过不代表学习者理解复核已完成。

理解复核证据：学习者正确判断 Forbidden 不产生 Attempt/模拟 Process；后续疑问已讲解并得到“了解了”的反馈。已完成运行与答疑，不再次要求同一个 Forbidden 判断题，也不宣称其已独立复述全部未测主题。

## 已实现

- 独立 Rust crate，无第三方依赖；CLI 与测试共用 ScenarioRunner。
- 场景定义初始文件、Profile、命令规则、审批制度、预设答复、显式 Turn/Call 和故障。
- 轮内资源授权与完整命令批准分开复用，轮末失效；默认 Profile 和已写文件不被清除。
- 逐操作模拟读、写、追加、复制、网络；结构化事件及 Call/Approval/Attempt/模拟 Process 身份；每次调用前后快照。
- 区分策略拒绝、审批禁用/拒绝、剧本缺失、非法授权、参数错误、创建失败、资源拒绝、普通失败。
- 仅执行场景明确给出的调用，无自动整条重跑或条件恢复机制。

## 验证证据

- `cargo test --offline`：15 个集成测试通过。
- `cargo clippy --offline --all-targets -- -D warnings`：通过；已执行 cargo fmt。
- 两个 CLI 场景实际运行，证据在 [EXPERIMENTS.md](EXPERIMENTS.md) 及其 evidence 链接。
- 真实沙箱观察：未开始。当前证据全部是模拟事件与内存文件。

## 实现阅读入口

从 README 的运行命令开始；组合输入见 src/scenarios.rs，数据与权限见 src/model.rs，驱动/准入/执行见 src/runtime.rs。设计映射与简化边界见 DESIGN.md，测试证据见 EXPERIMENTS.md。

## 后续范围与已知限制

- 核验产物后仅重试必要操作、显式有界恢复、Session/PersistentRule 留待后续切片。
- 无真实 shell、配置文件解析、图形界面、跨轮存活进程、操作系统路径语义或安全隔离。
- 虚拟命令是操作序列，不是 Codex shell 命令的原样协议；脚本答复按结构相等匹配。
- Codex 的正常、审批、沙箱拒绝三条完整源码/测试对照仍待完成，不能用实验通过替代。

## 来源与接手约束

共用推进流程见 [工作区 WORKFLOW.md](../../WORKFLOW.md)。已核对 CodebaseAgent 收束状态、Codex 学习 MAINTENANCE 与学习记录 0011。外部账本仍写工程未创建，本轮未修改外部仓库；当前工程事实以本文件为准。

已通过 CodeGraph 在 D:\Program\codex 定位 UnifiedExecError、ReviewDecision、ApprovalsReviewer、with_cached_approval、RequestPermissionsResponse；详细位置和差异在 DESIGN.md。源码静态阅读不等于执行 Codex 测试。Turn/Session/PersistentRule 是实验范围模型，不冒充所有 Codex 工具的统一协议。
