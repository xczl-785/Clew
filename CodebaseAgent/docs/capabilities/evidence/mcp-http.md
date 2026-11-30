# 通用 MCP：HTTP 首个真实闭环

## 如何复验

从 `CodebaseAgent` 运行：

~~~sh
# 指向专用、可清理的临时目录，不使用你日常的 CBA 数据。
CBA_MCP_QA_TMPDIR=/absolute/path/to/isolated-fixtures \
  cargo test --offline --locked --test mcp_http_app_server
cargo test --offline --locked --lib mcp
~~~

黑盒从实际 `codebase-agent app-server --stdio` 启动，进程环境与 HOME/Git/项目路径隔离；只有模型 HTTP 响应与 MCP 服务是受控的 loopback 夹具。完整 Rust 会话装配、文件配置、私有 stdio 传输、批准、调用及持久日志没有被替代。

最小配置示例（只是既有用户级 JSON 里的 MCP 片段，未提供服务或模型配置）：

~~~json
{
  "mcp": {
    "servers": {
      "fixture": {
        "enabled": true,
        "transport": "streamable_http",
        "url": "http://127.0.0.1:12345/mcp",
        "enabled_tools": ["lookup"]
      }
    }
  }
}
~~~

测试独立配置还显式允许其基线网络；不会修改你的默认权限。服务配置启用仍不免每次调用人工批准。该端口是示例，不是内置服务或固定依赖；关闭/无服务时不探测。配置默认路径沿现有 LocalDataRoot，CLI 可照现有 `--config` 使用另一份；生效于新打开的运行会话。

## 实际结果

macOS arm64，离线锁定工作区检查通过。MCP 过滤的库测试 **7/7**（6 新增，另含 1 项旧 Parallel 匹配）；真实 app-server 黑盒 **5/5**。另定向复核人工单次批准（含 Auto／Full Access）、TUI 审批不显示会话授权、既有三语审批界面及旧配置兼容，均通过。

| 验收面 | 观察到的事实 |
| --- | --- |
| 发现、人工准入和持久结果 | 真实 `initialize` → `notifications/initialized` → 有游标的 `tools/list`。下一模型请求只声明允许的工具，保留受支持 JSON Schema。Auto 下仍出现实际人工 Ask；拒绝计数为零，允许后原服务名只被调用一次。后续模型请求确有同一调用的 Output；Rust JSONL 保留原 Thread / Call 对。旧历史不调用工具，新运行会话独立握手退出并发送对应 DELETE。 |
| 禁用与网络 | 停用配置或未允许基线网络不建立连接；虚构别名不发调用。 |
| 错误与无重放 | 服务业务失败、HTTP 401、真实断连与 8 秒生产调用期限均不重发；协议标识与私有诊断哨兵不出现在模型结果/历史。不能从外部设备不回复推导副作用不存在。 |
| 取消与回收 | 等真远端 HTTP 请求已经到达再取消，验证该调用未重放、连接释放；协议测试还看见取消通知和对应会话 DELETE。 |
| JSON 与 SSE 兼容范围 | 协议层使用真实本机 HTTP 夹具，覆盖 JSON 和 POST 关联的 SSE 回复、分页、有界策略及相异 Session 的隔离。没有测试过去独立 GET stream 或 SSE 恢复。 |

**当前限制：** 仅匿名 Streamable HTTP，支持 2025-03-26、2025-06-18、2025-11-25 握手与有界 schema 子集；不处理服务器反向请求、旧 SSE、跨重启恢复、自动重连或热更新目录。已知目录变更会撤下对应工具。运行时仅支持文本及受限结构化输出，不把图片 Base64 塞进对话。不会据此宣称 OAuth、STDIO、浏览器、当前 Codex 桌面 UI、Windows 平台或任意真实第三方服务已验收。详情见[能力](../mcp-client.md)和[后续计划](../../practice/cba-mcp-integration-plan.md)。
