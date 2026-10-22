# 2026-10-21 架构治理技术交付

生命周期：技术交付快照 / traceback-only；用户体验与理解验收仍由 [STATUS](../STATUS.md) 管理。来源：[健康报告](2026-10-21-architecture-health-analysis.md)和[渐进计划](2026-10-21-architecture-governance-plan.md)。本轮目标是治理维护负担，保持既有外部行为、只读边界、配置与持久格式。

## 实施结果与 Rust 表达

| 增量 | 实现与责任 | 提交 |
| --- | --- | --- |
| TUI | TuiState 顶层字段 63→51；InputDelivery 收拢交付和回执，ObservationNavigation 拥有时间线导航，SessionPopup 管理搜索/改名/确认/鼠标，rendering 负责布局与绘制 | `3f6e485` |
| 模型资料 | 无工程模块依赖的 model_facts 集中共同记录；catalog/capabilities/budget/metadata 单向消费，保留旧模块 re-export 与 serde 默认；debug 策略由应用模块拥有 | `d6ccb0f` |
| Agent | run_turn_steps 583→129 行；turn_context 与 model_sampling 是同一 Agent 的私有 impl 阶段，不新增独立服务或 History | `697015d` |
| 集成 | 集中修复既有 Clippy 简化项、移动测试模块至文件尾、清理无调用测试 helper 与未用导入，补充静态检查及最终记录 | 本记录所在收尾提交 |

Rust 的组合结构表达显示领域的状态归属；父 TuiState 负责焦点与跨域协调。SessionAction 把本地关闭和应用操作交给父方，弹窗不拥有文件 I/O。Agent 私有泛型取消结果只复用同一取消终态到各阶段返回类型；没有新增运行状态或取消策略。共同资料类型无反向业务依赖，预算与解析策略不放入运行时全局单例。

TUI 主文件测试模块前代码约 5,617→3,663 行；行数只是结构结果，主要收益是导航和弹窗状态转换已迁入对应所有者。模型管理其余应用协调仍保留在现有所有者；工具取消类型的归属观察不在报告优先治理建议内，本轮没有扩展重构。Selection 大值枚举和未完成 CatalogJob 返回保留值语义，局部 lint 注明理由，未为消警引入低收益分配。

## 验证与轻量复核

- TUI 定向：238 通过、4 忽略；模型定向：133 通过、1 忽略；Agent 相关定向累计82通过。这些是阶段证据，计数与完整回归重叠，不能相加。
- 最终源码完整离线验证：`cargo test --workspace -- --test-threads=1`，41 个结果组，共 **721 通过、0 失败、10 既有忽略**，包括协议 crate 和文档编译测试。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`git diff --check` 通过。
- 第一次定期轻量复核覆盖正常队列推进/会话切换、失败保留草稿、旧身份回执隔离、删除确认和资料回退；无阻塞问题。
- 第二次定期轻量复核覆盖 checkpoint 成功后才替换 History、fail-stop、压缩期间输入、取消优先、观察顺序与架构说明一致性；无阻塞问题。

初次默认并行完整回归在 SIWC 回调释放测试重绑端口时报 AddrInUse；默认登录优先使用1455，其他并行测试可在释放后占用它。未改变生产登录策略，串行通过不代表并行测试竞争已修复，重开条件归 STATUS。

write/flush/sync 中途失败的持久化故障注入、真实 Provider、实际终端与复杂摘要质量未在本轮新增验证。既有忽略项未解除；没有用离线测试代替用户体验或机制理解确认。

## 集中验收入口

在 CodebaseAgent 目录运行 `cargo run`，沿用现有本地配置。重点体验：运行中 Enter/ F7 与取消后的输入接续；会话搜索、重命名、二次删除确认和切换；F2/F3 导航、滚动和未读；模型选择、配置与原 debug 模型使用；长会话压缩后继续及恢复。无需重新验证每个内部文件拆分。

关键机制理解可集中核对：外层等待旧 future 后启动下一项；回执只证明持久记录，不证明模型已读；Agent 在 checkpoint 持久成功后应用 History；目录资料、运行状态和界面投影各自只有一个所有者。用户反馈后仅重开相关问题。
