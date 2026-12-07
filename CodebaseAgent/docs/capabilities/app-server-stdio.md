# 本机 App Server 客户端

`codebase-agent app-server --stdio` 是显式本机子进程入口，沿用 `--repo` 或 `--resume` 完整 ID 及现有模型配置；省略新入口时仍为原 TUI。stdout 仅传协议帧，错误诊断走 stderr。Rust 客户端使用 `codebase_agent::app_server_client::Client`，调用 `request()` 与 `next_event()` 的消费彼此独立，也可克隆请求 handle。启动子进程时由调用方选择可执行文件、工作区与环境，CBA 不监听端口。

- Desktop 的匹配 sidecar 单独启用机器启动状态：只有正常 `--resume` 在输出任何 stdout 前遇到真实写锁冲突才报告占用，Electron 不解析 stderr 文案；其余启动失败不从文案推断原因。既有模型凭据提示仍来自设置的凭据状态。普通 CLI 和未启用该状态的 stdio 客户端保留原退出码、stderr 及帧协议。回归见 `tests/app_server_startup.rs` 与 `desktop/test/e2e/desktop-startup-errors-check.mjs`。
- 版本 1 内部 JSON Lines 协议，首握手用 `hello` 或 `hello_identity`，请求 ID 单连接递增。普通握手可带有限恢复摘要；`hello_identity` 只返回版本、已绑定项目路径和既有持久线程 ID，新会话首问前 ID 为空。接口包括回合控制、审批、路径候选、模型选择、权限档位和 MCP 运行态，完整命令见 [`wire::Command`](../../src/app_server_client/wire.rs)。可按 ID 等待多个请求，同一会话仍只执行一轮；协议只覆盖 CBA 本机客户端需要的入口。
- 专用 stdio 消费者可显式发送 `enable_desktop_display`，自行承接展示请求并回复。Electron 以同一命令声明 `manual_only:true`，只在主进程成功绑定该次真实手动 Start 时声明桌面展示；自动出队、补发和无来源轮次不发布，不把历史的旧工具声明当授权。该标志是私有传输约定，不是用户配置。
- `start/steer` 返回接纳不等于持久写入；`input_recorded/assistant_committed/turn_completed` 等有序事件是显示事实。正序序号属于当前传输，不是持久游标；暂时内容预览序号为零，可降级。恢复摘要为首个握手的有限帧，不提供活跃重订阅或大历史分页。
- Electron 在 stdio 接收口核对关键实时通知：回合事实、输入及回复写入、审批、桌面显示／浏览器请求。关键有序事件须带正序序号和该类型所需的字段。`turn_result` 可以没有回合作用域（包括启动失败），也可以带完整作用域，不接受只带一部分；审批可从请求号 `0` 开始。未知事件类型、附加字段及 `seq:0` 的临时预览保留；恢复摘要和响应体不受这一检查影响。已知关键帧形态错误沿用连接失败处理，不转发给界面当作完成或审批事实。拥有者仍负责判断事件是否属于当前会话或工作区，权限规则不变。定向回归见 `desktop/test/transport.test.ts`；真实 Rust/Electron 入口另有桌面、手动压缩及工作区测试。
- 匹配 sidecar 的 `workingModel.userImages=true` 表示这一具体工作模型允许用户图，缺字段不猜。`start_images` 和 `steer_images` 沿用普通发送与追加的权限、会话和输入回执，图片须经过已有规范化和大小检查，且初始与追加合计每轮不超过四张、2 MiB。`steer_images` 仅接纳明确指定的活动 Turn，并以本轮实际模型的图片能力为准；4 MiB 帧上限未变，接纳仍不等于已记录。`input_recorded.attachments` 和恢复普通消息仅含有界小引用。原生选图/字节准备与已记录图片的显式预览走隔离本机接口，不对这一 stdio 活动流添加二进制或远端监听。证据见用户图片。
- `compact` 在已取得写权的空闲会话运行独立 `TurnRequest::Compact`，与普通轮共用取消、审批、事件和失败通道。没有已装配会话时拒绝，不隐式建 Thread；运行中拒绝第二个压缩。`turn_started/turn_result` 的 `task_kind=compact` 区分此任务，`compacted=false` 表示没有可压缩内容。
- 审批是既有 Ask broker 的呈现和答复路由，不多授予权限。输送失败不放行；服务器提供单次允许、拒绝或中止，不通过这个初版入口新增或持久化授权。断开会关闭进程内执行与待审范围，不会给未完成轮伪造取消事实。
- `permission_state` 返回当前档位、策略版本和自动审核可用性。`set_permission_mode` 按所读版本更新已连接会话的 Thread 档位，人工待审时会拒绝切档。策略变更后，过期审批通过 `approval_invalidated` 撤下。新会话可带 `--permission-mode` 初值，首发前更改只作用于未建立 Thread 的会话。已有 Thread 的只读档位通过受限桌面数据入口读取。
- 输入帧和请求在途有界，服务器分别限制响应、关键事件和 Ask 投递通道；客户端本地消费队列不加硬限。在完全断流或必达帧无法送出时终止连接，不静默丢必达事实或自动重连。归档实测、限制见[交付记录](../archive/2026-11-30-cba-stdio-transport-delivery.md)。

`file_candidates` 只查询已绑定项目里的路径候选（可显式包含忽略项），不返回文件正文。桌面用此协议执行会话，用单独的受限入口读取目录、历史和设置；见[桌面能力](desktop-local.md)。
