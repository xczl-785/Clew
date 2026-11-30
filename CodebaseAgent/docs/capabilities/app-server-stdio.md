# 本机 App Server 客户端

`codebase-agent app-server --stdio` 是显式本机子进程入口，沿用 `--repo` 或 `--resume` 完整 ID 及现有模型配置；省略新入口时仍为原 TUI。stdout 仅传协议帧，错误诊断走 stderr。Rust 客户端使用 `codebase_agent::app_server_client::Client`，调用 `request()` 与 `next_event()` 的消费彼此独立，也可克隆请求 handle。启动子进程时由调用方选择可执行文件、工作区与环境，CBA 不监听端口。

- 版本 1 内部 JSON Lines 协议，先发送 `hello`，请求 ID 单连接递增。命令为 `hello/ping/start/steer/interrupt/approval/close`；不以此承诺与 Codex 的 wire 相容，也不是所有 TUI 命令的跨进程替代。多个请求可等待各自 ID，但同一时刻只允许现有会话语义的一轮。
- `start/steer` 返回接纳不等于持久写入；`input_recorded/assistant_committed/turn_completed` 等有序事件是显示事实。正序序号属于当前传输，不是持久游标；暂时内容预览序号为零，可降级。恢复摘要为首个握手的有限帧，不提供活跃重订阅或大历史分页。
- 审批是既有 Ask broker 的呈现和答复路由，不多授予权限。输送失败不放行；服务器提供单次允许、拒绝或中止，不通过这个初版入口新增或持久化授权。断开会关闭进程内执行与待审范围，不会给未完成轮伪造取消事实。
- 输入帧和请求在途有界，服务器分别限制响应、关键事件和 Ask 投递通道；客户端本地消费队列不加硬限。在完全断流或必达帧无法送出时终止连接，不静默丢必达事实或自动重连。归档实测、限制见[交付记录](../archive/2026-11-30-cba-stdio-transport-delivery.md)。

Desktop 可用 `hello_identity` 代替 `hello`：只取版本、已绑定的 canonical 项目路径及已恢复的持久 thread ID，不传恢复全文。新会话首问前 ID 为 null，持久化后以实际事件取得。普通 `hello` 仍有原恢复内容。此投影不赋予新权限。
