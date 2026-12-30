# CBA 应用宿主与 TUI 分离：非功能性渐进重构计划

本文保留桌面接入前的进程内宿主分离计划。当前职责见[桌面架构](../architecture/desktop.md)，阶段结果见[宿主分离交付](2026-11-30-cba-ui-separation-delivery.md)。原协作要求见 [WORKFLOW](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/WORKFLOW.md)，版本对照见 [CBA / Codex 静态研究](2026-11-30-cba-ui-separation.md)。

## 从交付终点倒推

分支合入时，一个可在同进程运行且不依赖终端事件、Crossterm/Ratatui、界面状态或 UI 回调的 CBA 应用宿主，拥有会话装配、线程身份、活动 Turn 的使用入口和资源生命周期。现有 Agent、权限/审批、执行监管和线程存储仍是这些事实各自的唯一权威。**现有 TUI 是唯一生产客户端**，只经宿主端口操控这些事实并渲染投影；现有 CLI 用法、脚本、退出码与文件级维护方式不变。一个测试专用的内存客户端，在不创建真实终端的前提下使用同一个宿主端口，能启动、观察、控制、关闭、用完整 ID 恢复；没有第二套运行时。

- 不做 GUI，不加 IPC、HTTP、远程连接、守护进程或后台作业；不新增公开协议、CLI 参数、可恢复的推送总线或多前端并发控制。不要为拆分而拆 crate。参考 Codex 的方向，不复制它的 wire 方法名和组件规模。
- 不变清单：[界面及 CLI](../contracts/INTERFACE_CONTRACT.md)、[Turn 控制](../contracts/TURN_CONTROL_CONTRACT.md)、[持久恢复](../contracts/PERSISTENCE_CONTRACT.md)、[权限与资源](../contracts/PERMISSION_EXECUTION_CONTRACT.md)是判定标准，包括身份校验、同轮工具与输出提交、普通/手动压缩、Steer/Queue、失败保草稿、会话和模型导航、权限来源与子方只读结果。未发现可观察差异不能以「改完目录」替代。

## 目标端口与所有权

| 层 | 独占事实与接口 |
| --- | --- |
| Domain/runtime | 现有 Agent 仍分配并持有真实 Turn/Step/Call、入列/采样与终态；线程存储唯一提交恢复事实；审批 broker 持有请求、策略和结果；执行监管继续拥有真实进程/worker。 |
| 应用宿主 | 装配/恢复 Session 与绑定，拥有唯一可控的活动 Agent/取消句柄和资源作用域。负责校验当前目标、入参、阶段，协调关闭并从上述权威生成快照与事件。不能产生第二份 DB、活动 Turn 判定或审批决定。 |
| TUI | 拥有文本/选择/草稿、滚动、键盘路由、弹窗、主题及窗口标题。把手势翻译成操作，消费类型化结果；不能绕开宿主访问 Agent、审批 broker 或存储写入来补功能。UI 局部异步工作如剪贴板仍留 UI。 |
| 现有 CLI | 参数解析和退出码属于 CLI。启动和恢复沿宿主；明确文件级 Thread 维护类入口维持独立语义，用既有 storage 从原入口执行，不借此复用生成式控制能力。 |

进程内端口首选普通 Rust 类型：`Open/Resume(threadId)`、`Start(input)`、`Steer(targetTurn,input)`、`Interrupt(targetTurn)`、`AnswerApproval(requestIdentity,decision)`、在同一活动视图上获取快照及观察、`Close`。这是职责清单，不要求这些方法名、actor、trait 或 RPC server。设置、历史和只读协作作为各自窄功能；不对 UI 暴露可随意调用的通用 shell、原生 Provider 事件、工具执行器、可变 Agent 或权限配置路径。跨层事件复用已有语义而非拷贝原始 Provider 数据与秘密；尚未公开的诊断不因拆分公开。

### 五个容易偷加功能的边界

1. **快照→事件**：每个新 Session 在首个 Turn 前一次性安装恢复快照，随后消费同代次有序实时事实。已恢复的消息不重新当成实时事件发送，换会话不复用旧事件流。验收同一条历史事实与之后的实时事实各出现一次。内容预览可合并，但不能丢正式回执。当前单 TUI 直连不设事实队列硬容量，不要求运行中重订阅、溢出回放或跨会话持久游标。
2. **退出≠取消≠断连**：保留契约中 Ctrl+Q 闲时才退、运行中 Ctrl+C 无选区退出且不伪造取消终态、再次打开按中断恢复。显式 Esc/Interrupt 仍走原取消链。TUI 退出应释放宿主持有者并关闭下属资源；不能在关闭时让进程后台继续，也不能只为生成一条终态改写原行为。掉观察者/测试消费者只是丢投影，不伪造 UI 退出，首版没有第二个生产连接要重连。
3. **运行中切 Thread**：保持当前拒绝切换/新建/换模型并保留草稿，不隐式终止旧 Turn、不启动另一个、也不为切换执行态预启动请求。查看现有子方只读前景不等于切根 Thread，父轮与审批路由不变；空闲后才切根并复验完整 ID 和保存工作区。
4. **审批失败关闭**：仍由 broker 和原策略决定。Ask 待答必须匹配 Thread/Session/Turn/Step/Call 与请求 ID；旧会话、重复、取消后或投影过期的回复不执行。无客户端、通道关闭、宿主关闭、请求失效、写失败均不可授予新权限，沿原拒绝或中止规则和回执区分未接纳/已完成；不把允许一次扩大到 Session 或永久。明确保留 Ask 前景优先、Auto 非模态、Full 仍受禁止动作规则及原批准。
5. **非功能改动门禁**：不要把「同进程端口」做成内部 RPC、给多控制者预留租约或把 TUI 当前拒绝行为提前换成可断连挂起。若切片发现宿主关闭无法保留行为，先给出具体反例与替代方案，不能以重构名义交付新规则。

## 逐段采用 Codex 的实际链路

以下以研究稿所锁版本 `89461ea6833832b0551ce24ee32205824d5c108d` 为准，Codex 路径相对其 `codex-rs/`。每片先沿相应路径读完整输入、回程与异常分支，再按同一职责迁移 CBA；不从文档标题猜接口。

| 切片 | Codex 连线（按实际执行方向） | CBA 落脚点 |
| --- | --- | --- |
| R0/R1 启动与恢复 | `tui/src/lib.rs:310–340` 启动 in-process client（亦有独立 daemon/remote 模式）→ `tui/src/app_server_session.rs:862` 的 typed thread start / 本文件 thread resume 请求 → `app-server/src/message_processor.rs:1293` 的 thread 分发 → `core/src/thread_manager.rs:253` 的线程管理；客户端拿 thread 身份及快照，不构造核心线程。 | 把 [main 的 managed 装配](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/main.rs#L350) 沿现有 [SessionFactory](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/model_runtime.rs#L2312) 和 [switch_thread](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/model_runtime.rs#L3309) 移到宿主；完整 ID、绑定与存储复验仍用原实现。 |
| R2 启轮与反向事件 | `tui/src/app_server_session.rs:1456` typed TurnStart → `app-server/src/message_processor.rs:1653` → `app-server/src/request_processors/turn_processor.rs:525,980` → `core/src/codex_thread.rs:399` 提交 core op；反向 `app-server/src/bespoke_event_handling.rs:190,1346–1361` 由核心完成映射为持久语义可观察的通知 → `app-server-client/src/lib.rs:105,814` 区分 notification / request / lagged / disconnected → `tui/src/app_server_session.rs:857` 接事件，由 `tui/src/app/thread_events.rs` 按 thread 分流。 | [TUI 直驱](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/tui.rs#L830) 换为宿主驱动已有 [Agent](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/agent/mod.rs#L1224)；建立 [RunObservation](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/agent/mod.rs#L660) 到 UI 投影及 [Thread store](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/thread_store.rs#L519) 恢复快照，不把请求返回或 delta 误认作持久终态。 |
| R3 追加、取消和审批 | TUI `app_server_session.rs:1499,1528` → processor `turn_processor.rs:1045,1622–1661` → core 的 Steer / Interrupt；审批走相反方向：`bespoke_event_handling.rs:652–661,793–813` 发带身份的请求，TUI `app/thread_routing.rs:249` 接收、`app/event_dispatch.rs:360` → `app_server_session.rs:1803–1808` 按 request ID 回应，服务器 `bespoke_event_handling.rs:1972–1991,2020–2080` 解析/拒绝后提交决定，坏回复和通道失败不放行。 | 复用 [TurnInputHandle](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/agent/turn_input.rs#L76)、[ApprovalBroker](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/approvals.rs#L423) 与 [TUI 前景路由](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/tui/permission_approval.rs#L48)。UI 提交决定，宿主复验当前请求范围，不借界面调整权限。 |
| R3/R4 退出且证明接口可重用 | `tui/src/app/startup.rs:1515` 退出后调用 client shutdown → `app-server-client/src/lib.rs:821` 分发 InProcess/Remote → `app-server/src/in_process.rs:344–353,675` 的有界终止。对照的是关闭拥有者、连接及 Turn 控制彼此分离，不把 Codex 其他模式的生存期移植到 CBA。 | 保留 CBA 的 Ctrl+C/Ctrl+Q 恢复契约；关闭宿主、放弃观察与显式取消独立测试。第二个消费者只在测试中对该进程内端口发命令、收事件，不开后端服务，不复制 TUI 的输入/渲染。 |

## 切片、出口与回退

开始真改前核对 Git 分支/初始 SHA、所有 tracked/staged/untracked；遇到新修改先识别和保护，不擅自清理、覆盖、stash 用户内容。首轮基线使用临时 repo、虚拟模型、隔离的本地数据根、原始 CLI/TUI 入口；记录每条命令、版本、失败日志及复现，勿启动真实服务、调用真实模型或安装进日常路径。脏基线故障先在未改版本复现并冻结证据；同一失败不得伪装成通过，切片引入失败必须处理或停。证据按项目规则归档，整个计划连续但不跨当前授权。

| 切片 | 动作、最小验证与进入下一片条件 |
| --- | --- |
| R0 基线与负例 | 先固定「新建空白→首问→续问→关闭→从别的 cwd 用完整 ID 恢复」，采集 CLI 输出/退出码、历史关键记录、审批和活跃退出事件。加伪模型等待点，禁止未经验证的新建/写入。运行指定测试靶标以获得噪声底线。 |
| R1 迁移装配 | 提取应用层建/开/恢复、模型与配置装配、资源作用域；TUI 同一入口从新应用层获取必要类型。CLI 两种 resume 形态同指保存工作区；错 ID/非法路径/缺失元数据不创建新事实且错误行为不变。旧 TUI 仍是此时唯一 Turn 驱动者，不同时启动新的执行者。 |
| R2 单所有者及只读投影 | 把活动 Turn future、输入准入调度与迹线投影交宿主，TUI 调 port 获得初始快照和无损顺序事件。首问、工具输出、续问、自动与手动压缩用原持久提交链；验证新会话初始快照与首个实时 Turn 交接不重不漏。迁移按一个调用者一次替换，不并行影子采样或双写。 |
| R3 控制面平移 | 迁移 Steer/Interrupt/审批应答与停机。借固定身份和资源收尾证据覆盖批准/拒绝、迟到/双击、前景 Esc、关闭中输入、Ctrl+C 后恢复、运行中拒绝切 Thread 和子视图只读。实际执行从未新增权限或通道；把绕行 Agent 和 broker 的 TUI 引用消掉。 |
| R4 收口与第二消费者 | 实现测试 fixture，不交付新可执行程序。headless 和现有 TUI harness 从等价隔离输入、各自独立 State root 采集事件和持久事实，经归一化 ID/时间对比顺序和归属。证明依赖从 UI 指向应用，应用不拉 UI 功能；遍历公开 CLI 契约与默认启动。再做平台交互验收。有需新增后台/IPC 的需求单独决策、开后续计划。 |

每片以独立提交保留可回滚点；R2/R3 中若不能安全部分切换，相关窄链路一次替换后回归，不挂双运行器、双读写通道或长寿命 feature flag。回滚代码不逆写已产生的持久历史；本次不得改存储格式或强制迁移，前后 fixture 交叉恢复应保持可读。静态检查/测试不能替代真实 TUI 可用性，平台未跑明确记录。

### 后续阶段：App Server 客户端与传输

原计划将 Codex 两段传输的对照安排在 UI 分离之后、桌面接入之前，以无界面测试客户端验证。后续实施及原验收条件见 [本机 stdio 交付](2026-11-30-cba-stdio-transport-delivery.md#原传输任务触发与验收)。

### 验收入口建议

在 `CodebaseAgent/`：`cargo fmt --all -- --check`，先跑 `cargo test --locked --test cli_views --test conversation_catalog`，再选现有 Turn/World State/恢复与 TUI 定向用例、每片新增 deterministic 测试。最后 `cargo test --locked --workspace`；特权或平台专属的既有未运行测试明确列出。不调用构建并安装脚本覆盖现用 CLI；最终实机体验通过独立可执行文件及数据根完成。
