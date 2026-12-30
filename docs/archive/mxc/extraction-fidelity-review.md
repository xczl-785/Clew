# 剥离忠实度、维护成本与渐进式修正计划

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

2026-10-29。本文前半部分保留初始盘点与方案；用户随后授权实施，结果见末节。初始盘点没有修改执行代码或运行原生验证；后续验证单独记录。既有功能验证见 [交付清单](DELIVERY.md)，它不能替代实现方式审查。

## 结论与目标

用户指出的偏差成立：当前交付是“固定 MXC 引擎 + 策略适配 + 自写进程监督层”，并不是尽量摘取 Codex 现成执行层后做薄封装。功能闭环已经交付，但减少底层自有维护的目标没有充分落实。此前对上游启动代码的搜索不完整，漏掉了可直接复用的原子 Job 属性封装。

本次修正目标是缩小必须自行理解、修复和跟踪 Windows 兼容性的代码面。复制比例、代码行数下降和测试通过都不能单独证明这个目标达成。复制后仍需跟踪上游；收益来自明确来源和少量可解释的差异，而非把新写文件换个名字。

保持现有公开接口、策略范围、业务结果、取消/超时及资源确认含义。继续独立部署、外置维护，不引入整个 Codex 工作区，也不开放 Shell、PTY、交互 stdin、审批或新权限语言。已撤销的“所有硬链接名字一律按对象禁止访问”验收要求不恢复。

## 证据基线

- 本地功能交付：AgentLab `1e36c48`；文档收尾 `2283c09`。
- 只读 Codex 参考：`D:/Program/codex`，HEAD `59cd242d5ea7464c8450b9f50a802ffdba0a7407`。下列 Codex 路径均相对该仓库，行号属于此版本。
- 固定 MXC：`6cd3d58f05d3447e67109cfb75e042803b843ca4`。没有建议顺带升级 SDK。
- 三路只读盘点分别核对启动依赖、生命周期、helper/控制协议；结论由主方合并。源码事实不等于新方案已经通过运行验证。

## 逐项对照

| 项目 | 当前实现及上游证据 | 必要性与建议 |
| --- | --- | --- |
| launcher 属性列表 | 本地 `src/launcher.rs:72` 自写属性缓冲区和释放，`:123` 设置 JOB_LIST、HANDLE_LIST。Codex `codex-rs/windows-sandbox-rs/src/proc_thread_attr.rs:18` 已有 RAII；`:67` 持有继承句柄列表，`:76` 支持创建时原子加入 Job | 原子纳管和句柄白名单需要保留，但其底层封装无需重写。最高优先级摘取这份小组件 |
| launcher 其余部分 | 本地负责四根管道、可信 helper 环境、CreateProcessW、挂起/恢复。Codex `windows-sandbox-rs/src/process.rs:108` 路径使用 CreateProcessAsUserW，带 token、desktop、日志等上下文 | helper 启动适配有必要；整搬上游 process.rs 不合适。保留窄的应用胶水，先不重构启动拓扑 |
| Job 基础操作 | 本地 `src/job.rs:31` 创建 kill-on-close Job。Codex `utils/pty/src/win/job.rs:44` 创建、`:63` 关闭 breakaway、`:245` 终止均有实现 | 基础机制并非独立化新需求；可提取对应片段，但迁移收益低于属性封装。不要整搬 preserve_descendants、后台重试等不同语义 |
| Job 回收证据 | 本地 `src/job.rs:66` 查询 ActiveProcesses，等待 Empty 或 Unconfirmed | 已检查的上游 Job 类没有等价计数确认。保留为独立、可测试的本地扩展；TerminateJobObject 返回不代替树清空 |
| 执行生命周期 | 本地 `src/execution.rs` 拥有 helper、Job 和四个 IO 工作线程；Job 空且线程结束才 reclaimed。Codex `utils/pty/src/process.rs:246` 终止会中止 IO；`core/src/unified_exec/process.rs:256` 的 terminate_confirmed 本地分支也未提供同等树计数证据 | 当前消费者确实使用结果与回收分离，不能靠替换同名接口抹掉差异。保留单一执行 owner，不引入第二套生命周期框架 |
| 输出处理 | 本地限额后继续排空。Codex `core/src/exec.rs:857` 的 append_capped 是小型纯 std 片段；`:1194` 的完整读取依赖异步 IO 与事件类型 | 小函数复用收益有限；不为几行代码引入异步体系。上游 head/tail 缓冲改变当前前缀截断行为，本轮不迁移 |
| 控制编码 | 本地 `src/protocol.rs` 新写 12 字节 MXC1 帧。Codex `windows-sandbox-rs/src/framed_io.rs:17–47` 已有有界长度前缀 JSON 读写 | 结构化事件必要，自定义二进制编码不是必需。可迁移 framing，但必须先证明维护收益超过格式迁移和本地补丁成本，列为条件切片 |
| 控制状态规则 | 本地 Observer 区分 Rejected、Started、Exited、LaunchFailedUnconfirmed，非法事件撤销可信结果。Codex `elevated/ipc_framed.rs` 有 SpawnReady/Exit/ErrorStage，但含另一套执行、输出、PTY 协议 | 保留必要本地事实规则，不把 framing 复用误称整个协议复用。无需导入 base64 输出及完整请求 DTO |
| helper 与请求传输 | 当前 helper 调用固定 BaseContainerRunner；stdin JSON 交付请求。Codex `mxc-sandbox/src/native.rs:24` 也是 spawn/wait，但 `lib.rs:152` 错误打印后 exit 1；`transport.rs` 使用环境分块 | helper 是当前隔离与父死纳管的合理选择，不是 SDK 独立化的硬要求。只用退出码会混淆业务 exit 1 与启动错误。当前 stdin 方案简单，改成环境分块无明确维护收益，保留 |
| 应用接入 | Clew 将执行对象接入 Worker、History、取消及容量占位 | 属于消费者职责，不能期待 Codex 底层直接替代。此次不扩大消费者改动 |

注意：Codex `utils/pty/src/win/job.rs:197` 的 spawn_contained 本身是严格路径；带普通执行回退的是其他包装路径。不能把全部上游 Job 实现概括为“无法严格纳管”。同仓库的 `proc_thread_attr.rs` 更已解决原子纳管；此前 [helper 设计记录](helper-ownership-design.md) 对候选的覆盖不足，应以本次对照补充判断。

## 推荐结构与依赖取舍

保留现有“一个 Execution 拥有一次执行”的范式：应用薄适配 → Execution → helper → 固定 MXC。Execution 使用小型上游来源组件完成 Win32 机械操作，本地仅保留 helper 接线、执行事实和回收证据。无需增加策略接口、回调注册或可替换后端框架。

1. 属性列表组件仅需 std 和已使用的 windows-sys 0.61.2。摘取时去掉不使用的 pseudoconsole、desktop policy 方法并记录裁剪，现有 Foundation/Threading features 即可；原样整文件则还需要 Console/WindowsProgramming features。保持 backing storage 生命周期，勿仅复制 UpdateProcThreadAttribute 调用。
2. Job 仅摘取所需基础操作，适配现有 OwnedHandle/windows-sys；完整上游类型带 winapi、句柄封装、preserve 状态及其他路径，不能假设整搬更省维护。如果为几行相同 Win32 调用引入更多桥接代码，保留本地薄包装并准确注明来源即可。
3. framing 最小闭包为 std、serde、serde_json 和 anyhow；前两项序列化依赖已在工程中，anyhow 需新增直接依赖或以明确小补丁适配 io::Error。只取阻塞读写，不带 named-pipe 轮询。上游 8 MiB 上限应缩到本控制消息所需范围。
4. 整个 codex-utils-pty 不依赖 codex-core，但仍带 portable-pty、Tokio 及 Windows 的 filedescriptor、winapi 等；还要修补语义差异。并非只能“全部 Codex 或全手写”，应选依赖闭包小且语义相符的源码片段。

上游 framing 把长度头读取的 UnexpectedEof 都视为正常 EOF，包括只有 1–3 字节的残头；迁移时须保留当前截断检测，尤其是 Exited 后残帧不能保留成功结论。该补丁属于明确的本地维护成本。

SDK 支持进程内 StdioMode::Pipes，理论上可移除 helper 和协议；但这会改变 SDK 故障隔离、父死覆盖窗口及资源确认方式，是架构变更，不是低风险源码替换。本轮不采用。挂起/恢复是否可在原子 Job 创建后简化，也只是待验证假设，不纳入首批计划。

## 渐进式计划

本轮完成 R0。以下是建议实施顺序，不表示已经开始修改；遵守用户“先盘点和计划”的要求。

| 切片 | 产物与预期收益 | 代价与验证/退出条件 |
| --- | --- | --- |
| R0 盘点（本轮） | 本报告明确上游候选、必要差异和推荐边界；功能完成与方式修正分别记录 | 源码对照及文档检查；不新增运行通过声明 |
| R1 迁移属性列表（首个实施切片） | 用 Codex 来源组件替换本地属性 RAII 与设置代码；减少自写 Win32 内存/句柄生命周期机制 | 无新 crate；记录固定来源、许可和裁剪。验证属性初始化/更新失败释放、继承白名单、Job 创建绑定失败不运行 helper、正常执行和父死清理。创建边界能否精确注入如实记录，不冒充穷尽竞态 |
| R2 收窄 Job 差异 | 将基础创建/终止与 ActiveProcesses 确认明确分开；仅在适配更少时摘取上游基础片段 | 不新增运行时/句柄框架。验证无 breakaway、终止失败/查询失败仍未确认、根退出而后代仍在、最终空树。若桥接比原包装更复杂，保留薄包装并结束该切片 |
| R3 控制 framing 决策与可选迁移 | 对比现有固定帧与摘取 JSON framing 的最终补丁面；确有净收益才替换编码，Observer 不变 | 需 wire 版本、helper/package 版本及安装解析协同更新，避免新旧混用。验证版本不匹配、超限、各位置截断、Exited 后残帧、重复/乱序、启动前后断连、业务 exit 1。若本地补丁和兼容成本超过收益，明确保留现有编码，不为了迁移率换格式 |
| R4 集中闭环 | 更新来源差异清单、交付与验证文档，确认黑盒边界及消费者行为不变 | 运行受影响单测/原生夹具、独立 staging、安装位置 smoke 和应用生命周期定向回归；不顺带重做所有策略网络矩阵。将实测、静态结论和未覆盖场景分别记录 |

R1/R2 后做一次轻量集中复核；R3 若不执行，直接进入 R4。每片保持可回退的独立提交；失败时撤回该片实现，不以普通执行 fallback 保持演示成功。分工优先把来源/依赖审查与运行验证分开，主方负责 owner、协议及跨模块接口，避免多人同时改同一执行链。

## 验收与停止依据

- 必须自有维护的每个差异能说明对应场景；已存在低依赖、语义合适的上游机制不再无理由重写。
- 摘取组件可追溯至仓库、固定 rev、路径、许可和本地补丁；对照上游更新时无需重新猜测来源。更新 SOURCES，不增加第二份相互竞争的来源台账。
- 无 Codex 工作区/path 依赖；无为复用几行代码而新增的完整异步、PTY 或权限模型依赖链。
- 启动事实、业务结果、终止请求、实际回收仍分离；输出限额后继续排空；未确认不释放容量、不冒充未执行。
- 功能验证与维护收益同时说明：具体删除了哪些自写机制，保留哪些差异及原因；不设任意复用百分比。
- 没有适配收益的候选明确保留并停止。未来只有上游出现同等生命周期证据、实际升级困难或新的已授权需求，才重新评估整层迁移/helper 拓扑。

完成这些切片后，合理的交付描述应是“上游来源的低层组件 + 有边界的本地监督适配”，而非宣称完全照搬 Codex 或零维护黑盒。

## 2026-10-29 实施决定与结果

用户随后授权主方连续推进，并安排一个只读 subagent 复核复用收益和迁移差异。

- R1：已摘取 `proc_thread_attr.rs`，launcher 删除自写 Attributes 和 Update 循环，改用上游 new/set_handle_list/set_job。保留方法主体与固定来源逐字一致（统一换行后）；裁剪仅涉及未使用的 PTY/desktop 支持。原 CreateProcess/Resume 路径不变，没有新增 crate、features 或公开接口。
- R2：复核后保留现有 Job 薄包装。上游基础操作迁入后需替换句柄表示、删除 preserve/Mutex 并调整 flags，最终仍是相同 Win32 调用，不能减少机制维护。ActiveProcesses 确认仍为明确本地扩展，不再拆出无收益的基类或新文件。
- R3：保留固定控制编码。候选 framing 读写约 28 行，而当前有界固定帧读写约 50 行；迁移仍需 EOF、限额、错误适配和版本/安装联动，Observer 不会消失。没有足够净收益承担格式迁移。只有未来需要可变字段，或上游出现语义匹配的完整事件协议时再评估。
- R4：验证与交付证据见[本轮验证记录](validation-2026-10-29.md)。来源、裁剪和升级对照方式已补入 SOURCES，早期 helper 设计补注遗漏的上游候选。

实际收益是消除一份自行设计的属性列表底层实现，建立可直接对照上游的小组件；不是总行数必然减少，也不是整个执行监督层已经变成上游维护。自有维护责任仍包括 helper 接线、Job 计数、控制事实状态机及应用适配。

## 第二次独立复核与黑盒边界修正

用户要求重新按最初目标检查，而非沿用上次保留结论。subagent 未找到新的、类似属性列表的高收益低依赖复用遗漏，但确认两个边界残留：宿主仍构建 SDK 并公开原生转换类型；应用为弥补启动错误信息不足而重复 JSON 编码、限长和 helper 预检。用户已授权修正，现已完成：

- SDK 三个直接依赖及 TraceLogging 由 `helper-backend` 可选 feature 控制，默认关闭；helper/capabilities 二进制显式要求该 feature。原生映射移至 feature 限定的 `helper_backend`，宿主请求接口不再含 SDK 类型。应用明确 `default-features = false`，安装器分别构建两条路径。
- `StartError` 向消费者区分 InvalidRequest、HelperUnavailable、NotStarted、Unconfirmed。前三者确认未创建 helper；创建成功后的恢复异常保守报告 Unconfirmed。应用只处理公开错误分类和自己的超时选项，不再复制内部传输规则。现存线程创建 panic 的 managed Worker quarantine 行为不变。
- 实际 Windows 依赖图中，应用侧适配器闭包为 21 节点（含自身），无 MXC/TraceLogging；独立 helper 仍为 95 节点（含自身）。不是二进制链接分析，也不将节点减少等同具体耗时收益。两套库存已按实际构建路径更新。
- 准备失败分类回归先在旧实现上复现容量占位残留，再在新实现上通过；另测恢复失败保持未确认。正常原生执行、取消、父死、应用回归及真实安装路径均通过，见验证记录。

没有拆新 crate、增加另一套执行机制或搬入更多 Codex 依赖。当前依然是有限黑盒，内部监督差异保持明确维护责任，不宣称零维护。
