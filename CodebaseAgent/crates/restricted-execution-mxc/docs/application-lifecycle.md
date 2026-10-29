# 零阶段：未来 CodebaseAgent 消费者的生命周期兼容性

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../README.md)，当前工作只看[CBA STATUS](../../../docs/STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

调查日期：2026-10-28。只读分析，无代码修改、构建、测试执行或进程探针。本文说明未来消费者兼容性，不授权或安排当前接入，不修改 CodebaseAgent 的行为契约、生产工具或门禁。独立模块先独立开发。

## 结论

现有 Worker 监管机制有可复用的基础：共享执行域、容量与互斥准入、线程实际退出后回收、取消后迟到结果隔离均有具体源码。不能因此认定已支持外部进程生命周期：当前回收依据是 Rust 工作线程退出，未表达进程树清理未确认、应用退出清理或模块的详细执行事实。

推荐模块独立定义执行资源所有者、执行事实和终止控制；未来适配层让受管 Worker 持有模块执行对象，不能在只请求了终止之后返回并释放实际容量。无需重新设计 Harness 或引入通用插件系统。

当前没有证明剥离路线不可行的应用侧阻塞；但“终止未确认如何保留容量”及“宿主异常退出如何清理”是未来接入前必须完成设计与验证的问题。不能用现有只读线程的遗留执行规则默许外部进程继续写入。

## 证据基线与定位说明

- AgentLab HEAD：`cc6dc672e35ba5671dae21d9a5687a5c0e7868c0`；调查时 `git diff --name-only -- CodebaseAgent/src CodebaseAgent/tests CodebaseAgent/Cargo.toml` 无输出。文档存在先前未提交变更，契约依据是本次实际读取的工作树文本，不宣称与该提交完全一致。
- 先调用 CodeGraph 定位。其命中符号的摘要行号与当前片段有偏移、部分结果截断，随后定向读取缺失段。以下源码行号以实际工作树为准。
- 只将已有测试列为可复用的回归设计证据；本阶段没有运行它们，不重申历史测试通过数量。

以下相对路径均以 `CodebaseAgent/` 为根。

## 已确认的当前行为

| 主题 | 当前事实与源码证据 | 对独立模块的含义 |
| --- | --- | --- |
| 工作入口 | `src/tools/mod.rs:133` 的 `ToolJob` 是接收 `TurnCancellation`、返回 `ToolResult` 的同步 `FnOnce`；`:147` 的 `ToolExecutor` 有 `prepare_in_context`，`:137` 要求 job 自有必要快照 | 可以用同步适配 job 调用模块；模块不必依赖 Agent/History 类型 |
| Worker 与协作 Future 分开 | `src/tools/mod.rs:31` 定义 Worker/Coordination；`:172` 明确阻塞/脱离调用者的工作属于 Worker。`src/agent/tool_batch.rs:138` 分支实际选择执行路径 | 外部进程不应放入可随 Agent Future 丢弃的 Coordination 路径 |
| 准入 | `src/tools/execution.rs:243` 的 `start_in_context` 在锁内检查容量（`:255`）及 Exclusive 冲突（`:269`），拒绝返回稳定错误；占用发生于 prepare 前（`:283`） | 可复用实际容量，不必另建不受监管的线程池 |
| 监管所有权 | `src/tools/execution.rs:109` 的 `SupervisedWorker` 持有 JoinHandle、permit 与结果 sender；`:134` 的 supervisor 在 `join` 后释放 permit（`:145–152`） | 这证明线程退出后释放；没有证明子进程/后代退出。模块的 job 返回条件必须补齐 |
| 跨 Agent 共享 | `src/model_runtime.rs:1230`、`:1344` 保存/克隆执行域；`:1536` 创建 Agent 时注入同一 runtime。`src/main.rs:452` 从启动设置创建运行域 | 未来适配不能每次切换 Agent 重建独立容量域 |
| 在途工作阻止删除 | `src/model_runtime.rs:1818` 使用 `has_running_thread` 拒绝删除仍有工作的会话 | 若把资源转移到另一个清理 owner，也必须保持这一事实可观察 |
| 取消收口 | `src/agent/tool_batch.rs:74` 先收取已就绪真实结果；等待项形成 skipped，运行项形成 aborted/unconfirmed；`:228` 丢接收器并按序提交，随后结束 Turn | 保留每 Call 一个 Output；不把取消请求说成底层终止 |
| 迟到结果 | `src/tools/execution.rs:151` 先释放已退出线程的 permit，再发送结果；接收器已关仅增加 detached/诊断（`:152–172`） | 资源清理诊断可以补充，不能补写第二个模型 Output |
| 取消 token | `src/agent/mod.rs:33` 是可克隆 watch sender；`:49` 显式 cancel，无 Drop 自动取消逻辑 | 丢弃调用者 Future/Agent 不等于发出底层终止请求 |
| Ctrl+C | `src/tui.rs:168` 定义退出键；运行中 `:771` 直接返回 Exit，未调用该 Turn token 的 cancel。Esc 路由才在 `:128–133` 发送取消。`src/main.rs:647` 调用的是 collaboration.shutdown | 当前没有通用 ToolExecutionRuntime shutdown/join API，也不能把协作系统 shutdown 当成全部工具进程清理 |

`docs/contracts/BEHAVIOR_CONTRACT.md` 的 Bounded tool scheduling 要求实际容量不得因中止等待而释放；`TURN_CONTROL_CONTRACT.md:15` 起将取消明确区分为真实结果、未确认中止、未启动跳过，并仅允许遗留只读工作继续受管。持久恢复契约要求缺失 Output 按未知恢复、不自动重放。仓库访问契约仍是四个只读工具，本调查不扩大它。

## 需要填补的边界

### 1. 线程结束与进程树结束

正常实现可以保持现有监管结构：job 独占执行对象，排空输出、请求终止、等待进程树清理确认，确认后才返回。Worker panic 也不能丢失进程所有权，模块须有可靠兜底，不能依赖返回 ToolResult 才清理。

反例：模块等待终止达到本地期限，返回 `TerminationUnconfirmed`；job 随即退出，supervisor 按现有规则释放 permit，而遗留进程仍可能写入。此时新的 Exclusive 会被放行。仅新增结果枚举不能修复该问题。

如果后端不能保证有界确认，必须使执行资源/容量租约在未确认期间仍被有界监管、拒绝冲突准入。具体采用持有清理句柄或扩展资源租约属于后续技术设计；不能只把后台 thread 脱离后宣称已收口，也不能无限等待当前 Turn。独立模块应先让“结果可返回”和“资源已释放”成为可区分事实，以免提前锁死错误适配。

### 2. 应用退出与异常

当前正常 Ctrl+C 会丢弃 Turn Future，不等于取消 token。未来需要给正常退出增加运行域清理请求；这不要求伪造 TurnCancelled，仍保留 Interrupted 恢复语义。

宿主崩溃、强制终止时无法依赖 Rust Drop 或 supervisor 线程执行。必须由模块/helper/系统资源机制提供父进程死亡后的清理，并用独立父宿主夹具证明。应用源码分析不能确认 MXC 的这项能力，需与后端报告及真实探针合并。

### 3. 结果表达

现有 `ToolResult` 只有 content、is_error 和 skill_use（`src/tools/mod.rs:89`）。它可以承载明确序列化结果，但不会自动提供未启动/后端不可用/退出/超时/终止未确认/截断等结构。独立模块应拥有中立、可测试的执行事实；未来薄适配负责映射，Harness 继续拥有 Call 身份和历史。

取消后的模块清理结果只进入执行诊断；既有 aborted/unconfirmed Output 不回写成成功。非取消的超时与清理未确认必须有界反馈，同时保留实际容量，不能因需要历史收口而抹掉资源事实。

## 技术选择与需要重新对齐的控制语义

**可在现有授权内设计，不必新增审批：** 独立数据接口、执行句柄所有权、Worker 持有资源、启动前固定策略、明确拒绝不支持请求、确定性替身、helper 部署方式、正常退出发清理请求且不改历史、保留容量直到真实回收。

**若被采用才需集中讨论：** 为等待清理而改变取消 Turn 的及时返回保证；终止未确认时允许新的冲突执行；让迟到结果更改已提交 Output；退出时补造 TurnCancelled；开放模型 Shell/写工具或扩大仓库权限。这些均不是解决当前问题的默认方案。

## 未来接入的最小可审查结构（建议，未实现）

1. 独立模块输入明确执行策略与参数，输出中立执行事实，并提供执行资源生命周期控制。
2. CodebaseAgent 的薄适配持有中立请求快照，将现有 TurnCancellation 转发为模块终止请求，不把 Harness 类型塞入模块。
3. 内部集成夹具的专用 ToolExecutor 走 Worker 路径；默认按 Exclusive 验证，避免在没有业务并发证明时放大准入。
4. 生产默认 ToolRegistry 的四个只读工具保持现状。内部夹具只证明候选接线；未来声明生产实际接入时还须证明生产使用同一个适配路径，不能把 test-only 自制执行器当成生产完成。

上述是兼容性建议，不是本阶段接入承诺。尚未敲定具体类型或修改 Cargo。

## 验证矩阵

| 场景 | 确定性证据 | 必须真实验证的部分 |
| --- | --- | --- |
| 正常执行 | 持久 Call 后才 start；准确一次调用，原 CallId Output；permit 回收后再准入 | 真模块/helper 被调用，argv/cwd/env 与结果相符 |
| 不支持策略/后端缺失 | start 前拒绝；无进程、无重试、稳定结果 | 模块确实拒绝，不降级普通执行 |
| 取消与完成竞争 | 已取得结果保留；未取得只提交一次 unconfirmed；未启动项跳过 | 发出终止后进程树被回收、输出管道可结束 |
| 清理尚未确认 | 新 Turn 可创建；容量仍占用；新的 Exclusive 拒绝；迟到事件不写 History | 故意持有管道的后代及异常清理路径 |
| 切换 Agent/会话 | 同执行域统计遗留工作；旧结果不误投新 Turn | 与真实执行句柄结合后的所有权保持 |
| job panic/接收器丢失 | 不泄漏/错误释放容量，诊断不成为新 Output | 进程在宿主内部异常后仍被清理 |
| Ctrl+C/宿主被终止 | 不补造取消历史；恢复不重放 Call | 可控父宿主退出后，全部后代在规定期限内终止 |
| 历史写失败 | fail-stop，不重试业务；资源仍受管 | 如当时有真实进程，其清理与日志故障解耦 |

可复用回归入口：`tests/tool_execution_lifecycle.rs:40`（跨 Agent 持有/迟到结果/容量恢复），`tests/turn_cancellation.rs:262`（不等待运行工具），同文件约 `:418`（遗留容量），`tests/parallel_tool_scheduling.rs:566`（Exclusive 队首公平性）。已有测试用受控线程，不能替代真实进程树测试。

## 独立兄弟工程依赖方式

当前 `CodebaseAgent/Cargo.toml:7` 拥有自己的 workspace，唯一额外 member 是 `crates/responses-protocol`。建议新模块拥有自己的 manifest、锁文件和独立构建入口，未来消费者可使用相对 `path = "../RestrictedExecutionMxc"`（若库位于工程根；实际布局确定后调整）作为本地开发依赖。该路径指向自己的独立库，不指向 Codex；不需要把两个工程并为一个 workspace。

Cargo 官方文档允许本地 path 依赖，workspace 自动成员规则针对 workspace 目录内的 path 依赖；兄弟目录结构可保持独立。参考：[依赖说明](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html)、[workspace 说明](https://doc.rust-lang.org/cargo/reference/workspaces.html)。实际 manifest、feature、锁文件和构建可用性尚未验证；未来以两个工程分别执行 metadata/构建与无 Codex 路径审计证明，不能只凭目录布局验收。库依赖也不会自动替应用安装 helper，部署流程必须单独覆盖。

## 工作量判断与停止条件

应用侧有现成调度骨架，常规适配预计为中等工作量；资源未确认、panic、宿主退出和跨会话兼容是主要增量风险。没有依据要求先重写整个执行系统。

若模块能提供可信的资源结束证明与宿主死亡清理，后续接线可保持较小范围；若只能返回主进程退出或丢句柄不清理，则必须先解决独立模块生命周期，不应开始消费者接入。真实环境尚未验证，零阶段不能消除这些运行不确定性，只能提前明确验证方案和失败时的禁止行为。
