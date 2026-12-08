# CBA 逻辑与 UI 分离：代码对照与切片建议

本文保留 GUI 接入前的固定版本分析。现行职责见[桌面架构](../architecture/desktop.md)，阶段结果见[宿主分离交付](2026-11-30-cba-ui-separation-delivery.md)。

## 结论

先学 Codex 的**职责和调用方向**：客户端发命令、接事件、渲染；应用宿主持有线程、活动 Turn、权限审批与事实写入。第一步在现有 Rust package 内做进程内应用宿主接口，让现有 TUI 成为它的第一个消费者。不先拆 crate、引入网络服务或开发 GUI，也不重写 Agent/存储。未来若 GUI 独立进程，在同一个接口外加本机 stdio/IPC 适配；不从 UI 重开第二份运行时。

## 核实范围

- CBA：AgentLab GitHub master `b3fa107193709ef8acef09b51a032c02820866ef`，本机隔离分支 `feature/cba-ui-separation`。
- Codex：本机参考 checkout `89461ea6833832b0551ce24ee32205824d5c108d`，origin 为用户的 Codex fork。不把此版本观察泛化为任一发行版或闭源桌面端前端实现；不移植源码。
- 本轮仅核对静态源码和项目文档，不启动进程、不调用模型、不将建议当已验证行为。

## 代码证据

| 谁拥有 | CBA 现在 | Codex 对照版本 |
|---|---|---|
| 模型、工具、Turn | [Agent](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/agent/mod.rs#L793) 已拥有循环、历史观察与 Turn 输入，[Turn 入口](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/agent/mod.rs#L1224)可独立于终端执行，`RunObservation` 区分流式内容、提交与终态。 | `codex-rs/core/src/thread_manager.rs:253` 与 `core/src/codex_thread.rs:208` 持有核心线程。应用服务器 `app-server/src/request_processors/turn_processor.rs:177,258,269,501,1622` 从请求进入 core、提交原有 op，非另写 loop。 |
| 会话装配与生命周期 | [main.rs](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/main.rs#L350) 的 managed TUI 路径同时装配目录、绑定、配置、技能、Runtime、协作、恢复身份和 TerminalHost；[model_runtime.rs](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/model_runtime.rs#L2312) 已有 SessionFactory，[切线程](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/model_runtime.rs#L3309)复用应用逻辑。 | `app-server-protocol/src/protocol/common.rs:552–585,1057–1081` 将 thread/start、resume、unsubscribe 与 turn/start、steer、interrupt 分开。 |
| 渲染与活动回路 | [TUI](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/tui.rs#L544) 将 UI、配置刷新、审批与活动 Turn future 放在一个循环；[L830 之后](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/tui.rs#L830)直接构造取消、steer handle、推进 Agent、监听键盘并消费 observations。这是当前重点耦合，不是核心本身依赖 TUI。 | `tui/src/lib.rs:310–340` 明确支持 Embedded、LocalDaemon、Remote；`tui/src/app_server_session.rs:857,862,1456,1501,1528` 经同一个 client 发命令及收事件。进程内不是绕过 app-server；无需照抄 daemon／远程。 |
| 审批与持久事实 | [ApprovalBroker](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/approvals.rs#L186) 持有批准请求，对请求 ID 回应见 [L423](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/approvals.rs#L423)，[TUI 审批界面](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/tui/permission_approval.rs#L48) 当前直接观察／回应；[JsonlThreadStore](https://github.com/xczl-785/AgentLab/blob/b3fa107193709ef8acef09b51a032c02820866ef/CodebaseAgent/src/thread_store.rs#L519) 恢复持久历史，不归前端。 | `app-server-protocol/src/protocol/common.rs:1796–1825` 审批是反向 server request；`1951,1980–1996` 将 thread/turn/item 事件及 delta 分开。TUI client 是可审读的真实消费者。`cli/src/desktop_app/` 核对到桌面启动/安装入口，不能据此确认独立 GUI 的内部实现。 |

## 推荐切片和放行标准

1. **A：同进程宿主 + 首问/续问。** 从 `main.rs::run_managed_tui` 与直接驱动 Agent 的 TUI 循环提取现有装配与单活动 Turn 所有权。重用 `SessionFactory`、`ConversationCatalog`、`JsonlThreadStore`。最小端口：用完整 ID 打开/恢复、启动 Turn、订阅和读取会话快照。用一个允许写入的临时仓库和伪模型，先冻结首次运行及续问的提交、终态、相同恢复身份、错误不新建线程。事件不让 view 自造事实；观察序号如需暴露，先限定其会话内语义。
2. **B：运行中的控制与 TUI 行为平移。** 通过端口接 steer、interrupt、approval reply；使用稳定的 thread/turn/request 身份约束陈旧 or 重复应答。UI 只管理焦点、换行、滚动、草稿、窗标题等展示；配置及档案读取移到宿主但不重写现有策略。最小回归：一轮工具等待中批准/拒绝、停止与迟到结果、steer 已记录与已采样的区别、切换会话/退出不泄漏审批或工作资源。不要临时丢掉这些现有路径以宣称“解耦完成”。
3. **C：GUI 准备而非 GUI 实现。** 只有需求明确为独立进程或多个客户端，再把相同的端口做有界消息适配与隔离、本机身份和所有权检查。先用 headless 第二客户端证明断线重连/全量快照补差，才构建窗口。脱离 TUI 不等于默认后台持久运行；TUI 关闭、连接断开与服务器关闭分别定义，首轮保持现有退出语义。

取舍：第一步不是把所有 CLI 子命令并入新服务，也不统一所有事件协议。只建立跨 UI 消费的应用边界；实际 GUI 技术栈、远程、并行控制者和长期守护进程另定。阶段变更时先让现有 TUI 与 fake/headless client 对同一规范化事件及持久结果进行对照，再做实际终端体验；静态分析不替代编译与测试。
