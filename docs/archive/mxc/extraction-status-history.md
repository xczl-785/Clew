# 独立剥离阶段状态快照（历史）

本页保留迁移为 Clew 内置 crate 之前的状态和验证事实，不再更新当前进度。下文“当前”“下一步”和 `local/` 路径均指原独立工程语境；原本机 target/local/lock 已收纳到 Clew 忽略目录 `local/mxc-preintegration-artifacts/`，不把历史路径改写成新的验证事实。当前状态只看 [Clew STATUS](../../STATUS.md)，当前构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)。

2026-10-29 P0 只读卷快照已实现并完成本机原生验证，提交 `16971b4`；新包 `local/stage-volume-p0`，已随 Clew 日常入口安装并通过安装后命令复验。[接口与证据](../../guides/mxc/readonly-volume-snapshot.md)记录显式 opt-in、兼容与错误语义。旧显式请求默认不变；实测纠正“新根直属目录必定拒读”的推断，当前宿主可读而不可写。UNC/断开盘仍未验证。Clew P1–P3 交付见[应用记录](https://github.com/xczl-785/Clew/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-permission-execution-delivery.md)。

交付基线：`1e36c48`，已推送；交付内容、产物位置及接手入口见[交付清单](DELIVERY.md)。

2026-10-29 已完成用户授权的[剥离忠实度修正](extraction-fidelity-review.md)。R1 将 launcher 属性管理替换为 Codex 来源组件；R2/R3 经独立复核保留 Job 薄包装和固定控制编码，迁移没有净维护收益；R4 部署与应用定向回归通过，见[本轮验证记录](validation-2026-10-29.md)。未改变接口、协议版本或依赖，未扩展功能。当前无自动继续的重构队列；本地监督差异和重新评估条件已记录。

同日第二次独立复核发现的两个黑盒边界残留已按用户授权修正：默认宿主构建不含 MXC SDK，helper 显式启用 `helper-backend`；模块 `StartError` 区分创建前失败与创建后未确认，应用已移除重复传输预检。此次改变启动错误 API 与构建 feature，但不改变控制帧或策略范围；应用锁文件移除不用的 SDK 闭包，helper 锁及固定 SDK 不变。当前交付为 `local/stage-boundary-final`，实测包 `local/stage-boundary-verified`，隔离安装 `local/cba-install-boundary`；详细证据见验证记录末节。无待自动推进的功能或重构。

2026-10-28。用户现已授权完成 MXC 剥离与 Clew 接入，连续推进及必要提交推送。模块继续外置维护；通过内部工具夹具接入，不开放模型 Shell 或目标仓库写入。

此前“所有硬链接名字必须按对象拒绝”的验收要求由 Agent 额外增加，现按用户决定移除。沿用 Codex/MXC 对显式策略条目的别名冲突收紧规则。错误阻塞撤回，历史运行观察保留。

| 阶段 | 已有证据 | 剩余工作 |
| --- | --- | --- |
| P0 调查 | 来源、依赖、环境、消费者生命周期已调查 | 无需重开整套方案 |
| P1 独立构建 | 固定依赖、独立 workspace/lock、双依赖库存、fmt/check/tests/clippy 通过 | 已完成 |
| P2 最小闭环 | 真实 PSEC 启动/退出，启动事实与业务结果分离 | 已完成 |
| P3 生命周期 | 取消、超时、输出截断、后代清理；mock 与真实 MXC 父宿主硬退出通过 | 选定范围完成；精确创建/恢复间竞态未注入 |
| P4 策略 | argv/env、只读/拒绝/越界、副作用、显式别名、路径拼写、IPv4/IPv6 和本机网卡通信已验证 | 选定夹具完成；外部网络、DNS、UNC/junction 未全面覆盖 |
| P5 交付 | 最终代码 staging、独立目录离线 check、完整哈希与包内 helper 实际运行通过 | 已完成 |
| P6 应用接入 | 真实 Agent→Worker→MXC→History；超时/未确认保持容量、取消迟到隔离、安装位置解析及回归通过 | 技术接入完成，默认模型工具不变 |

本次独立剥离与内部受控应用接入的技术交付已完成，当时的证据见[验证记录](validation-2026-10-28.md)。现行构建与接入见[内置模块指南](../../guides/mxc/codebase-agent-integration.md)。glob、符号路径、卷根授权及隐式平台授权明确不支持，来源差异已列入 SOURCES，不能宣称完整 Codex 权限语言等价。旧 stage-p5 不作为最终验收产物；本轮验证包为 `local/stage-integration-verified`，最终文档包为 `local/stage-final`，应用隔离安装为 `local/cba-install-final`。

后续只在需要新增策略表达、外部网络部署或公开工具时开启对应切片；不自动进入完整审批产品和编码能力。清理未确认会保留占位，启动不确定或 managed panic 造成的 quarantine 需结束该进程执行域后解除。技术交付不替代学习者对结果与资源生命周期的理解复核，也不宣称整个 0009 实践关闭。
