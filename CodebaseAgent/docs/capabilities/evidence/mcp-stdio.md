# 通用 MCP：受管 STDIO 与共享管理证据

承接 [W1 匿名 HTTP](mcp-http.md)；稳定契约与入口归 [MCP 能力](../mcp-client.md)。

## 实际入口与结果

同一台 macOS ARM64，以真实 `codebase-agent` CLI、原生 TUI 的 PTY、`codebase-agent app-server --stdio`、受 Seatbelt 约束的原生合成服务、另一个本机回环模型夹具测试。没有读取或迁移用户设置、使用真实模型或连接第三方。

| 路径 | 观察到的事实 |
| --- | --- |
| 配置读写 / 独立检查 | CLI 保存、读、选工具、启停、删除不启动服务。对停用服务明确输入 `check`：真实 initialize、initialized、tools/list，无 tools/call；保存字节未变化；检查后实际父进程及同组子进程退出。 |
| 真实默认禁网会话 | 模型看到筛选后的真实 STDIO 定义，不看到其他工具；Auto 下仍两次真实单次询问，拒绝调用数为 0、允许后为 1。实际合成子进程探针的回环 TCP 被拒、只读目录写入被拒、未选父环境变量没继承。结果绑定原调用并交给模型，写入真实 Call/Output。 |
| 生命周期与拒绝路径 | 用户中断后原进程组消失；仍开着原 CBA 会话时不重启或复用已撤销目录。相对程序、shell 入口、越界 cwd、危险环境名拒绝；尝试检查工作区可写二进制也没有启动。错误不暴露合成 argv、协议原始诊断和 stderr canary。 |
| CLI 取消与本地化 | 已启动的合成诊断分别接收 SIGINT 和 SIGTERM；真结果 `cancelled / processGroupReclaimed`，两次实测父/子 PID 均消失，未多发 RPC，也无配置写入。真实入口 en/简中/繁中帮助、状态与错误有文案，机器 JSON 保持一致。 |
| 日常 TUI 入口 | 原生 CBA TUI 输入 `/mcp`：保存的服务确实显示为启用，但当前未创建会话单独显示；不存在「已连接」假状态。前后配置文件字节相同，本机监听端口没有连入，Esc 关闭面板后 Ctrl+Q 正常退出。 |

## 可复跑

在独立开发仓的 `CodebaseAgent` 目录，`Q` 指向专用、确认可删除的测试目录；所有下方数据都是合成的。不要将用户配置传入夹具。

```sh
mkdir -p "$Q/runs" "$Q/build-temp"
CBA_MCP_STDIO_QA_TMPDIR="$Q/runs" CBA_MCP_QA_TMPDIR="$Q/runs" \
  TMPDIR="$Q/build-temp" CARGO_NET_OFFLINE=true \
  cargo test --offline --locked --test mcp_stdio_app_server --test mcp_http_app_server -- --nocapture
python3 -B tests/fixtures/mcp/tui_panel.py "$PWD/target/debug/codebase-agent" "$Q"
```

- 原生黑盒 9 项，包含 W2 STDIO 4 项和 W1 匿名 HTTP 5 项；测试内混合检查同步配置、真调用/推断与不发送路径。
- `cargo test --offline --locked --lib --bin codebase-agent mcp`：23 项通过，覆盖配置并发、过期权限、协议边界及真实/保存状态在三语言 TUI 的区分。
- `cargo test --offline --locked -p restricted-execution-seatbelt`：30 项通过，包括普通子进程 capture、策略编译、管道与回收相关原范围。未用这组测试取代真正 MCP 进程测试。

首轮范围：macOS 原生受管进程及同组后代的正常收尾和受控中断。HTTP 关闭指本地连接已退休，服务端 DELETE 为尽力。当时尚无 Windows/Linux 后端，也未覆盖第三方真实服务、桌面 JSX、OAuth、资源或图片。

## Windows MXC

- Windows x64 原生回归 4 项通过，使用随应用布局暂存的真实 MXC helper 和单独编译的合成 STDIO 服务。覆盖显式诊断握手、默认禁网、程序目录写入受限、逐次人工审批和历史落盘、取消后不重放、真实父子 PID 回收、缺失 helper 时拒绝启动及错误脱敏。
- Windows 首轮使用 Agent Board 的原有 `node.exe` 和编译入口在隔离目录通过 `mcp check` 完成握手，发现 5 个工具并确认 Job 回收。当时五个工具均因 `project` 的 JSON Schema `pattern` 标记为不可选。该检查未执行工具或创建看板数据。
- 本机复跑先构建 MXC helper，再将 `MXC_TEST_HELPER` 设为该 exe 的绝对路径，执行 `cargo test --locked --offline --test mcp_stdio_app_server -- --ignored --test-threads=1`。普通 `cargo test` 不要求本机具备 MXC 能力。

## Agent Board 参数校验

- 新旧验证器在 Draft 7、2019-09、2020-12 的既有参数用例上结果一致。新增回归覆盖 ECMAScript 字符类、无隐式锚定、非法正则与编译预算。HTTP 集成回归覆盖模型请求携带原始 `pattern`、非法参数在审批前失败、合法参数批准后单次调用。
- Windows 用隔离看板、真实 MXC 和本地模拟 Chat Completions 端点实测。5 个工具通过发现并启用。只读 `get_board` 省略 `project` 与提交合法值时分别经一次真实审批和 MCP 调用，结果回到后续模型请求。非法值的审批数和 MCP 调用数均为零。模型请求携带原始 `pattern`，看板文件字节保持一致。生产模型服务接受情况待实际使用确认。
