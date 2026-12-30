# MXC 剥离接入交付清单

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

2026-10-29 P0 增量：新增 `src/volume_snapshot.rs` 和 SDK 无关的 opt-in DTO；本机验证完成，源码/接口/限制见[只读卷快照](../../guides/mxc/readonly-volume-snapshot.md)。主方统一构建部署及提交前，旧 staging 包不能当作含此能力的新交付。宿主与 helper 必须一起更新；旧 helper 明确拒绝新字段。

2026-10-28。技术交付基线为 AgentLab 提交 `1e36c48`，已推送到 `origin/master`。本文提供接手入口；当前状态由 [STATUS](extraction-status-history.md) 维护，具体测试结果由[验证记录](validation-2026-10-28.md)维护。

## 已交付内容

| 内容 | 位置与说明 |
| --- | --- |
| 独立 Rust 模块 | `RestrictedExecutionMxc` 自有 manifest、lock、构建入口；不依赖 Codex 安装或源码目录 |
| 执行与 helper | `src/execution.rs`、`src/bin/mxc-helper.rs`；显式策略、双路输出、取消、超时、进程树回收 |
| 应用适配 | Clew `src/restricted_execution.rs`，经已有 Agent/Worker/History 链调用；结果与资源生命周期分别管理 |
| 部署 | 模块 `scripts/stage.ps1`；应用 `scripts/package-tui.ps1` 打包版本化 helper 与许可材料，`-Install` 调用本地安装器，`-StageDir` 仅输出私有 staging |
| 来源与许可 | [SOURCES](../../../crates/restricted-execution-mxc/docs/SOURCES.md)、[第三方声明](../../../crates/restricted-execution-mxc/THIRD_PARTY_NOTICES.md)、`licenses/`；分别记录独立 helper 与应用消费者的依赖闭包 |
| 复验入口 | [模块 README](../../../crates/restricted-execution-mxc/README.md)、[应用接入说明](../../guides/mxc/codebase-agent-integration.md)、[完整验证记录](validation-2026-10-28.md) |

执行请求由宿主确定，模块不会自行批准权限或重跑业务。普通完成在资源确认后交付；超时等未确认结果可先反馈，但保留容量与冲突占位。启动不确定或 managed Worker panic 产生的 quarantine 不冒充清理成功。

## 本机交付产物

以下路径相对于模块目录，位于 Git 忽略的 `local/` 下，属于本机验证产物，不会随源码推送：

- `local/stage-final/`：最终源码、helper/capabilities、许可材料和 SHA256 清单。文件哈希通过，二进制与实际运行过的验证包逐字节一致。
- `local/stage-integration-verified/`：执行过真实部署 smoke、并从独立源码目录完成离线 check 的验证包。
- `local/cba-install-final/`：应用与 helper 的隔离安装，验证了安装位置解析及真实 Agent 集成。未修改 PATH 或覆盖全局日常安装。

包内文档是打包时快照；当前维护文档以仓库版本为准。本次文档收尾不改变代码、二进制或既有运行证据。其他机器按 README 构建和 staging；依赖仍需 Cargo 缓存或网络，不是全依赖离线 vendor 包。

## 完成范围与后续边界

2026-10-29 补充：已完成[剥离忠实度修正](extraction-fidelity-review.md#2026-10-29-实施决定与结果)：launcher 使用摘取的 Codex 属性组件，Job 与协议经净收益判断保留，来源与升级差异可追溯。模块 13 项单测、相关原生夹具、应用定向回归和实际安装位置集成通过，详见[本轮验证记录](validation-2026-10-29.md)。没有新增依赖或扩展功能，也不宣称整个执行监督层已由上游维护。

本轮产物位于 `local/stage-reuse-verified`（实际 smoke 和独立源码 check）、`local/stage-reuse-final`（最终文档快照）及 `local/cba-install-reuse`（隔离安装），取代上文旧包作为本轮复用修正交付。未修改 PATH 或覆盖全局安装。

同日后续黑盒边界修正已完成，现行产物为 `local/stage-boundary-verified`、`local/stage-boundary-final` 和 `local/cba-install-boundary`。宿主与 helper 分别构建，前者不再依赖 SDK；启动准备失败由模块统一分类，应用不再复制编码/限长规则。公共启动错误类型已调整为 `StartError`，控制帧与 helper 安装版本保持不变。复验和依赖图证据见[验证记录末节](validation-2026-10-29.md#后续黑盒边界修正)。

本次完成 Windows 原生、显式策略的独立执行模块，以及内部受控工具夹具的应用接入。默认模型工具仍只读，未开放任意 Shell、目标仓库写工具、审批 UI 或完整 0009 产品能力。

已验证范围及明确未覆盖场景详见[验证记录的最终交付部分](validation-2026-10-28.md#最终独立验证与-clew-接入覆盖前述对应缺口)。特别是外部网络/DNS/所有入站组合、UNC/junction、精确创建与恢复间父死竞态及非 Windows 执行，没有被算作验证通过；完整 Codex 权限语言、PTY 和后台服务也不属于当前承诺。

Clew 普通 Clippy 检查完成但保留原有警告，严格 `-D warnings` 未通过；未以本任务为由清扫无关代码。技术交付不代表完整权限产品或整个教学实践已关闭。后续仅按用户新安排开启能力扩展，不留默认自动推进队列。
